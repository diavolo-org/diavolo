//! The player's actions, and the host's completions of events: each checks that it applies to
//! what is shown now, rejecting it with nothing changed if not, then changes the current line's
//! visit and runs on if it moves on.

use super::Runner;
use super::error::{ActionError, Rejection, RunError};
use crate::call_stack::Caller;
use crate::data::{Data, Evaluating};
use crate::events::EventId;
use crate::input_rules::InputRefusal;
use crate::view::View;
use crate::visit::{ChoiceVisit, ConfirmVisit, EventVisit, InputVisit, SelectionVisit};

use dialogue::{ItemKey, JsExpression, LineType};
use std::cell::RefMut;

/// What an action handler ends with: carried out, rejected, or failed.
type Handled = Result<(), ActionError>;

impl Runner {
    pub(super) fn handle_advance(&mut self) -> Handled {
        {
            let mut data = self.store.data.borrow_mut();
            match View::new(&self.store.engine, &data, &self.files) {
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
                    // Recorded now, as the view only works it out: without this,
                    // `prev.selected` would be undefined after a timeout. It was selected
                    // when the time was up, however long the player took to advance.
                    if !choice.is_selected_manually() {
                        let expired_at = choice
                            .expires_at()
                            .expect("a choice selected by its timeout has expired");
                        tracing::debug!("Choice timed out, selecting {selected:?}");
                        data.latest_visit_mut_or_panic::<ChoiceVisit>()
                            .select(selected, expired_at)
                            .expect("a choice that timed out has not been selected manually");
                    }
                }
                View::Selection(selection) => {
                    if !selection.is_committed() {
                        return Err(Rejection::NotCommitted.into());
                    }
                }
                View::Input(_) => return Err(Rejection::NotSubmitted.into()),
                View::Await { .. } => return Err(Rejection::Awaiting.into()),
                View::Wait => return Err(Rejection::Waiting.into()),
            }
        }

        Ok(self.advance()?)
    }

    pub(super) fn handle_toggle_fast_forward(&mut self) -> Handled {
        let mut data = self.store.data.borrow_mut();
        if let View::Terminated(code) = View::new(&self.store.engine, &data, &self.files) {
            return Err(Rejection::Terminated(code).into());
        }
        if data.playback.is_fast_forward() {
            tracing::debug!("Release fast forward");
            Self::commit_fast_forward(&self.store.engine, &mut data, &self.files, false);
        } else {
            tracing::debug!("Enter fast forward");
            let now = data.clock.now();
            data.playback.enter_fast_forward(now);
        }
        Ok(())
    }

    /// Shows the whole text of the current line's message at once, whichever line shows it.
    pub(super) fn handle_skip(&mut self) -> Handled {
        let mut data = self.store.data.borrow_mut();
        let now = data.clock.now();
        let message = data
            .current_message_mut(&self.files)
            .ok_or(Rejection::NoMessage)?;
        if !message.skip(now) {
            return Err(Rejection::AlreadyCompleted.into());
        }
        Ok(())
    }

    pub(super) fn handle_confirm(&mut self, approved: bool) -> Handled {
        {
            let mut data = self.store.data.borrow_mut();
            let View::Confirm(confirm) = View::new(&self.store.engine, &data, &self.files) else {
                return Err(Rejection::NoConfirm.into());
            };
            if confirm.is_answered() {
                return Err(Rejection::AlreadyAnswered.into());
            }
            if !confirm.is_available() {
                return Err(Rejection::Typing.into());
            }
            data.latest_visit_mut_or_panic::<ConfirmVisit>()
                .confirmed
                .replace(approved);
        }

        // Answered, so the line moves on.
        Ok(self.advance()?)
    }

    pub(super) fn handle_select(&mut self, choice_key: &ItemKey) -> Handled {
        {
            let mut data = self.store.data.borrow_mut();
            let View::Choice(choice) = View::new(&self.store.engine, &data, &self.files) else {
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
            match choice.item(choice_key) {
                None => return Err(Rejection::UnknownChoice(choice_key.clone()).into()),
                Some(item) if !item.is_enabled() => {
                    return Err(Rejection::DisabledChoice(choice_key.clone()).into());
                }
                Some(_) => {}
            }

            let now = data.clock.now();
            data.latest_visit_mut_or_panic::<ChoiceVisit>()
                .select(choice_key, now)
                .map_err(|_| Rejection::AlreadySelected)?;
        }

        // Selected, so the line moves on, or opens the item's node over itself.
        self.open_selected(choice_key)?;
        Ok(self.advance()?)
    }

    /// Calls the node that the item `key` of the current choice, now selected, calls, if any.
    fn open_selected(&mut self, key: &ItemKey) -> Result<(), RunError> {
        let (choice, caller, visit_index) = {
            let data = self.store.data.borrow();
            let Some(LineType::Choice(choice)) = data.current_line_type(&self.files) else {
                unreachable!("an item was selected, so the line is a choice");
            };
            let cursor = data.call_stack.cursor();
            let visit_index = (data.visit_log)
                .latest_choice_index(cursor, data.call_stack.current_frame_id())
                .expect("the choice shown has been visited");
            (choice, cursor.node.clone(), visit_index)
        };
        let calls = {
            let data = self.store.data.borrow();
            let cursor = data.call_stack.cursor();
            (data.visit_log.choice_visit(cursor, visit_index))
                .and_then(|visit| visit.items().iter().find(|item| item.key == *key))
                .is_some_and(|item| item.calls)
        };
        let Some(call) = choice.call(key).filter(|_| calls) else {
            return Ok(());
        };

        self.store.data.borrow_mut().evaluating = Evaluating::Answered;
        let called = Self::eval_call(&mut self.boa_ctx, &self.files, &caller, call);
        self.store.data.borrow_mut().evaluating = Evaluating::Line;
        let (_, node, params) = called?;

        let mut data = self.store.data.borrow_mut();
        // The choice's message is the current line's only until the node is entered.
        Self::commit_fast_forward(&self.store.engine, &mut data, &self.files, true);
        data.call(Caller::Choice, node, params, visit_index, &self.files)
    }

    /// Closes the node open over the latest choice, with those it called, and goes back to the
    /// choice.
    pub(super) fn handle_cancel(&mut self) -> Handled {
        {
            let mut data = self.store.data.borrow_mut();
            match View::new(&self.store.engine, &data, &self.files) {
                View::Terminated(code) => return Err(Rejection::Terminated(code).into()),
                // The host is doing what the event asked: it would complete it with nobody
                // waiting for it.
                View::Await { .. } => return Err(Rejection::Awaiting.into()),
                _ => {}
            }
            if data.call_stack.choice_sites().next().is_none() {
                return Err(Rejection::NothingToCancel.into());
            }
            Self::commit_fast_forward(&self.store.engine, &mut data, &self.files, true);
            data.call_stack.pop_to_choice();
        }
        Ok(self.run(true)?)
    }

    pub(super) fn handle_set_selected(&mut self, key: &ItemKey, selected: bool) -> Handled {
        self.available_selection()?
            .latest_visit_mut_or_panic::<SelectionVisit>()
            .set_selected(key, selected)?;
        Ok(())
    }

    pub(super) fn handle_set_quantity(&mut self, key: &ItemKey, quantity: i64) -> Handled {
        self.available_selection()?
            .latest_visit_mut_or_panic::<SelectionVisit>()
            .set_quantity(key, quantity)?;
        Ok(())
    }

    /// Commits the selection, and moves on, unless its `valid` refuses or fails.
    ///
    /// The commit is made before `valid` runs, so that `self.selected` and `self.quantities`
    /// are what it decides on, and undone if it does not accept.
    pub(super) fn handle_commit(&mut self) -> Handled {
        let valid = {
            let mut data = self.available_selection()?;
            let now = data.clock.now();
            data.latest_visit_mut_or_panic::<SelectionVisit>()
                .commit(now)?;
            match data.current_line_type(&self.files) {
                Some(LineType::Selection(selection)) => selection.valid().cloned(),
                _ => None,
            }
        };

        if let Some(valid) = valid {
            let verdict = self.eval_valid(&valid, "selection");
            if !matches!(verdict, Ok(true)) {
                let refused = verdict.is_ok();
                self.store
                    .data
                    .borrow_mut()
                    .latest_visit_mut_or_panic::<SelectionVisit>()
                    .undo_commit(refused);
            }
            match verdict {
                Ok(true) => {}
                // Not a rejection: the selection stays open and says so, and the player
                // changes the quantities.
                Ok(false) => {
                    tracing::debug!("Selection commit refused by valid: {valid}");
                    return Ok(());
                }
                Err(error) => return Err(error.into()),
            }
        }

        // Committed, so the line moves on.
        Ok(self.advance()?)
    }

    /// Takes `text` as the answer, and moves on, unless the line's options refuse it.
    ///
    /// As a selection is committed, the answer is recorded before `valid` runs, for it to read
    /// as `self.value`, and undone if it does not accept.
    pub(super) fn handle_submit(&mut self, text: &str) -> Handled {
        let valid = {
            let mut data = self.store.data.borrow_mut();
            let View::Input(input) = View::new(&self.store.engine, &data, &self.files) else {
                return Err(Rejection::NoInput.into());
            };
            if !input.is_available() {
                return Err(Rejection::Typing.into());
            }
            let checked = input.check(text);
            let visit = data.latest_visit_mut_or_panic::<InputVisit>();
            match checked {
                Ok(answer) => visit.take(answer),
                Err(refusal) => {
                    tracing::debug!("Answer refused: {refusal}");
                    visit.refuse(Some(refusal));
                    return Ok(());
                }
            }
            match data.current_line_type(&self.files) {
                Some(LineType::Input(input)) => {
                    input.options.as_ref().and_then(|o| o.valid.clone())
                }
                _ => None,
            }
        };

        if let Some(valid) = valid {
            let verdict = self.eval_valid(&valid, "input");
            if !matches!(verdict, Ok(true)) {
                let refusal = verdict.is_ok().then_some(InputRefusal::Valid);
                self.store
                    .data
                    .borrow_mut()
                    .latest_visit_mut_or_panic::<InputVisit>()
                    .refuse(refusal);
            }
            match verdict {
                Ok(true) => {}
                Ok(false) => {
                    tracing::debug!("Answer refused by valid: {valid}");
                    return Ok(());
                }
                Err(error) => return Err(error.into()),
            }
        }

        // Answered, so the line moves on.
        Ok(self.advance()?)
    }

    /// Records that the host has completed the event `id`, and moves on if it was awaited.
    pub(super) fn handle_complete(
        &mut self,
        id: EventId,
        result: Option<&serde_json::Value>,
    ) -> Handled {
        let awaited = {
            let mut data = self.store.data.borrow_mut();
            if data.call_stack.is_empty() {
                return Err(Rejection::Terminated(data.exit_code.unwrap_or_default()).into());
            }
            let event = data.events.pending(id).ok_or(Rejection::UnknownEvent)?;
            let result = event.check_result(result)?;
            let (cursor, visit_index) = (event.cursor.clone(), event.visit_index);
            let awaited = event.awaited;

            data.events.remove(id);
            let now = data.clock.now();
            data.visit_log
                .visits_mut::<EventVisit>(&cursor)
                .and_then(|visits| visits.get_mut(visit_index))
                .expect("a pending event was sent by a visit of an emit or an await line")
                .complete(result, now);
            awaited
        };

        if awaited {
            // The dialogue has waited at the line that sent it, so it moves on from there.
            self.advance()?;
        }
        Ok(())
    }

    /// Evaluates the `valid` of `line`, a selection or an input, which must give a boolean.
    fn eval_valid(&mut self, valid: &JsExpression, line: &str) -> Result<bool, RunError> {
        self.store.data.borrow_mut().evaluating = Evaluating::Answered;
        let result = self.boa_ctx.eval_boolean(valid);
        self.store.data.borrow_mut().evaluating = Evaluating::Line;
        result?.map_err(|value| {
            RunError::InvalidValue(format!(
                "{line} valid must evaluate to a boolean, but '{valid}' evaluated to {} ({})",
                value.display(),
                value.type_of()
            ))
        })
    }

    /// The data, borrowed, while a selection is shown whose message has been shown in full.
    fn available_selection(&self) -> Result<RefMut<'_, Data>, Rejection> {
        let data = self.store.data.borrow_mut();
        match View::new(&self.store.engine, &data, &self.files) {
            View::Selection(selection) if selection.is_available() => Ok(data),
            View::Selection(_) => Err(Rejection::Typing),
            _ => Err(Rejection::NoSelection),
        }
    }
}
