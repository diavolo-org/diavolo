use super::super::view::View;
use super::super::visit::{ChoiceVisit, ConfirmVisit, MessageVisit, SelectionVisit};
use super::Runner;
use super::error::{ActionError, Rejection, RunError};

use dialogue::{ItemKey, LineType};

/// What an action handler ends with: carried out, rejected, or failed.
type Handled = Result<(), ActionError>;

impl Runner {
    pub(super) fn handle_advance(&mut self) -> Handled {
        tracing::debug!("Advance requested");

        let mut data = self.store.data.borrow_mut();
        // The choice that a timeout picked, which has to be recorded as the selection.
        let mut timed_out_choice = None;
        match View::new(&self.store.engine, &data, self.dialogue.nodes()) {
            View::None => return Err(Rejection::NothingShown.into()),
            View::Terminated(code) => return Err(Rejection::Terminated(code).into()),
            View::Message(message) => {
                if !message.is_completed() {
                    return Err(Rejection::Typing.into());
                }
            }
            View::Confirm(confirm) => {
                if !confirm.is_answered() {
                    return Err(Rejection::NotAnswered.into());
                }
            }
            View::Choice(choice) => {
                let selected = choice.selected().ok_or(Rejection::NotSelected)?;
                if !choice.is_selected_manually() {
                    timed_out_choice = Some(selected.clone());
                }
            }
            View::Selection(selection) => {
                if !selection.is_committed() {
                    return Err(Rejection::NotCommitted.into());
                }
            }
        }

        // Without this, `prev.selected` / `lines.<id>.selected` would be undefined after a
        // timeout, even though the view shows the default as selected.
        if let Some(choice_key) = timed_out_choice {
            tracing::debug!("Choice timed out, selecting {:?}", choice_key);
            let now = data.clock.now();
            data.latest_visit_mut_or_panic::<ChoiceVisit>()
                .select(&choice_key, now)
                .expect("a choice that timed out has not been selected manually");
        }
        drop(data);

        Ok(self.advance()?)
    }

    pub(super) fn handle_toggle_fast_forward(&mut self) -> Handled {
        tracing::debug!("Toggle fast forward requested");
        let mut data = self.store.data.borrow_mut();
        let now = data.clock.now();
        if !data.playback.is_fast_forward() {
            tracing::debug!("Enter fast forward");
            data.playback.enter_fast_forward(now);
        } else {
            tracing::debug!("Release fast forward");
            Self::commit_fast_forward(&self.store.engine, &mut data, self.dialogue.nodes(), false);
        }

        Ok(())
    }

    pub(super) fn handle_skip(&mut self) -> Handled {
        use super::super::visit::optional_message::MessageError;

        tracing::debug!("Skip requested");
        let mut data = self.store.data.borrow_mut();
        let now = data.clock.now();
        let view = View::new(&self.store.engine, &data, self.dialogue.nodes());

        let skipped = match view {
            View::Message(_) => {
                data.latest_visit_mut_or_panic::<MessageVisit>()
                    .message_mut()
                    .skip(now);
                Ok(())
            }
            View::Confirm(_) => {
                data.latest_visit_mut_or_panic::<ConfirmVisit>()
                    .message
                    .skip(now);
                Ok(())
            }
            View::Choice(_) => data
                .latest_visit_mut_or_panic::<ChoiceVisit>()
                .message_mut()
                .try_skip(now),
            View::Selection(_) => data
                .latest_visit_mut_or_panic::<SelectionVisit>()
                .message_mut()
                .try_skip(now),
            View::None | View::Terminated(_) => Err(MessageError::NoMessage),
        };
        skipped.map_err(|error| {
            match error {
                MessageError::NoMessage => Rejection::NoMessage,
                MessageError::AlreadyCompleted => Rejection::AlreadyCompleted,
            }
            .into()
        })
    }

    pub(super) fn handle_confirm(&mut self, approved: bool) -> Handled {
        tracing::debug!("Confirm response: {:?}", approved);
        let mut data = self.store.data.borrow_mut();
        let view = View::new(&self.store.engine, &data, self.dialogue.nodes());

        let View::Confirm(confirm) = view else {
            return Err(Rejection::NoConfirm.into());
        };
        if confirm.is_answered() {
            return Err(Rejection::AlreadyAnswered.into());
        }
        if !confirm.can_answer() {
            return Err(Rejection::Typing.into());
        }

        data.latest_visit_mut_or_panic::<ConfirmVisit>()
            .confirmed
            .replace(approved);
        drop(data);

        self.handle_advance()
    }

    pub(super) fn handle_select(&mut self, choice_key: &ItemKey) -> Handled {
        tracing::debug!("Choice selected: {:?}", choice_key);
        let mut data = self.store.data.borrow_mut();
        let view = View::new(&self.store.engine, &data, self.dialogue.nodes());

        let View::Choice(choice) = view else {
            return Err(Rejection::NoChoice.into());
        };
        if !choice.is_available() {
            return Err(Rejection::Typing.into());
        }
        if choice.is_selected() {
            return Err(Rejection::AlreadySelected.into());
        }
        if choice.is_expired() {
            return Err(Rejection::Expired.into());
        }
        if choice.item(choice_key).is_none() {
            return Err(Rejection::UnknownChoice(choice_key.clone()).into());
        }

        let now = data.clock.now();
        data.latest_visit_mut_or_panic::<ChoiceVisit>()
            .select(choice_key, now)
            .map_err(|_| Rejection::AlreadySelected)?;
        drop(data);

        self.handle_advance()
    }

    pub(super) fn handle_set_selected(&mut self, key: &ItemKey, selected: bool) -> Handled {
        tracing::debug!("Selection item {:?} set to {}", key, selected);
        self.available_selection()?
            .latest_visit_mut_or_panic::<SelectionVisit>()
            .set_selected(key, selected)?;
        Ok(())
    }

    pub(super) fn handle_set_quantity(&mut self, key: &ItemKey, quantity: i64) -> Handled {
        tracing::debug!("Selection item {:?} set to quantity {}", key, quantity);
        self.available_selection()?
            .latest_visit_mut_or_panic::<SelectionVisit>()
            .set_quantity(key, quantity)?;
        Ok(())
    }

    pub(super) fn handle_commit(&mut self) -> Handled {
        tracing::debug!("Selection commit requested");
        let mut data = self.available_selection()?;
        let now = data.clock.now();
        data.latest_visit_mut_or_panic::<SelectionVisit>()
            .commit(now)?;
        let valid = match data.current_line_type(self.dialogue.nodes()) {
            Some(LineType::Selection(selection)) => selection.valid().cloned(),
            _ => None,
        };
        drop(data);

        // Committed for now, so that `self.selected` and `self.quantities` are what `valid`
        // decides on; undone if it refuses, or fails.
        if let Some(valid) = valid {
            let accepted = self
                .boa_ctx
                .eval_expression(&valid)
                .map_err(RunError::from)
                .and_then(|value| {
                    value.as_boolean().ok_or_else(|| {
                        RunError::InvalidValue(format!(
                            "selection valid must evaluate to a boolean, but '{valid}' evaluated to {} ({})",
                            value.display(),
                            value.type_of()
                        ))
                    })
                });
            if !matches!(accepted, Ok(true)) {
                self.store
                    .data
                    .borrow_mut()
                    .latest_visit_mut_or_panic::<SelectionVisit>()
                    .undo_commit(matches!(accepted, Ok(false)));
            }
            // Refused: the selection stays open and says so. Not a rejection: the host shows
            // it, and the player changes the quantities.
            if !accepted? {
                tracing::debug!("Selection commit refused by valid: {valid}");
                return Ok(());
            }
        }

        self.handle_advance()
    }

    /// The data, borrowed, while a selection is shown whose message has been shown in full.
    fn available_selection(
        &self,
    ) -> Result<std::cell::RefMut<'_, super::super::data::Data>, Rejection> {
        let data = self.store.data.borrow_mut();
        match View::new(&self.store.engine, &data, self.dialogue.nodes()) {
            View::Selection(selection) if selection.is_available() => Ok(data),
            View::Selection(_) => Err(Rejection::Typing),
            _ => Err(Rejection::NoSelection),
        }
    }
}
