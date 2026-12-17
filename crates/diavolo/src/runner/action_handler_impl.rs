use super::super::line_state::{ChoiceState, ConfirmState, MessageState, SelectionState};
use super::super::view::View;
use super::Runner;

use dialogue::{ItemKey, LineType};

impl Runner {
    pub(super) fn handle_advance(self: &mut Self) -> Result<(), Box<dyn std::error::Error>> {
        tracing::debug!("Advance requested");

        let mut data = self.store.data.borrow_mut();
        // The choice that a timeout picked, which has to be recorded as the selection.
        let mut timed_out_choice = None;
        match View::new(&self.store.engine, &data, &self.dialogue.nodes()) {
            View::Terminated(code) => {
                return Err(format!(
                    "Dialogue has already terminated with exit code {}, cannot advance",
                    code
                )
                .into());
            }
            View::Message(message) => {
                message
                    .is_completed()
                    .then_some(())
                    .ok_or("Message is not in completed state, cannot advance")?;
            }
            View::Confirm(confirm) => {
                confirm
                    .is_confirmed()
                    .then_some(())
                    .ok_or("Confirm is not confirmed yet, cannot advance")?;
            }
            View::Choice(choice) => {
                let selected = choice
                    .selected()
                    .ok_or("Choice is not selected yet, cannot advance")?;
                if !choice.is_selected_manually() {
                    timed_out_choice = Some(selected.clone());
                }
            }
            View::Selection(selection) => {
                selection
                    .is_committed()
                    .then_some(())
                    .ok_or("Selection is not committed yet, cannot advance")?;
            }
            _ => todo!("Unimplemented line type"),
        }

        // Without this, `prev.selected` / `lines.<id>.selected` would be undefined after a
        // timeout, even though the view shows the default as selected.
        if let Some(choice_key) = timed_out_choice {
            tracing::debug!("Choice timed out, selecting {:?}", choice_key);
            let now = data.clock.now();
            data.visiting_state_mut_or_panic::<ChoiceState>()
                .select(&choice_key, now)?;
        }
        drop(data);

        Ok(self.advance()?)
    }

    pub(super) fn handle_toggle_fast_forward(
        self: &mut Self,
    ) -> Result<(), Box<dyn std::error::Error>> {
        tracing::debug!("Toggle fast forward requested");
        let mut data = self.store.data.borrow_mut();
        let now = data.clock.now();
        let state_machine = &mut data.state_machine;

        if !state_machine.is_fast_forward() {
            tracing::debug!("Enter fast forward");
            state_machine.fast_forward.replace(now);
        } else {
            tracing::debug!("Release fast forward");
            Self::try_commit_fast_forward(
                &self.store.engine,
                &mut data,
                &self.dialogue.nodes(),
                false,
            )?;
        }

        Ok(())
    }

    pub(super) fn handle_skip(self: &mut Self) -> Result<(), Box<dyn std::error::Error>> {
        tracing::debug!("Skip requested");
        let mut data = self.store.data.borrow_mut();
        let now = data.clock.now();
        let view = View::new(&self.store.engine, &mut data, &self.dialogue.nodes());

        match view {
            View::Message(_) => {
                data.visiting_state_mut_or_panic::<MessageState>().skip(now);
                Ok(())
            }
            View::Confirm(_) => {
                data.visiting_state_mut_or_panic::<ConfirmState>()
                    .message_state
                    .skip(now);
                Ok(())
            }
            View::Choice(_) => data
                .visiting_state_mut_or_panic::<ChoiceState>()
                .message_mut()
                .try_skip(now)
                .map_err(Into::into),
            View::Selection(_) => data
                .visiting_state_mut_or_panic::<SelectionState>()
                .message_mut()
                .try_skip(now)
                .map_err(Into::into),
            _ => Err("Current view has no message to skip".into()),
        }
    }

    pub(super) fn handle_confirm(
        self: &mut Self,
        approved: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        tracing::debug!("Confirm response: {:?}", approved);
        let mut data = self.store.data.borrow_mut();
        let view = View::new(&self.store.engine, &mut data, &self.dialogue.nodes());

        match view {
            View::Confirm(confirm) => {
                if !confirm.is_available() {
                    return Err("Confirm already responded or message is not completed yet".into());
                }

                data.visiting_state_mut_or_panic::<ConfirmState>()
                    .confirmed
                    .replace(approved);
                drop(data);

                self.handle_advance()
            }
            _ => Err("Current view state is not confirm".into()),
        }
    }

    pub(super) fn handle_select(
        self: &mut Self,
        choice_key: &ItemKey,
    ) -> Result<(), Box<dyn std::error::Error>> {
        tracing::debug!("Choice selected: {:?}", choice_key);
        let mut data = self.store.data.borrow_mut();
        let view = View::new(&self.store.engine, &mut data, &self.dialogue.nodes());

        match view {
            View::Choice(choice) => {
                choice
                    .is_available()
                    .then_some(())
                    .ok_or("Choice message is not in completed state, cannot select")?;

                if choice.is_selected() {
                    return Err("Choice already selected".into());
                } else if choice.is_expired() {
                    return Err("Choice selection period has expired".into());
                }

                let now = data.clock.now();
                data.visiting_state_mut_or_panic::<ChoiceState>()
                    .select(choice_key, now)?;
                drop(data);

                self.handle_advance()
            }
            _ => Err("Current view state is not choice".into()),
        }
    }

    pub(super) fn handle_set_selected(
        self: &mut Self,
        key: &ItemKey,
        selected: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        tracing::debug!("Selection item {:?} set to {}", key, selected);
        let mut data = self.store.data.borrow_mut();
        let view = View::new(&self.store.engine, &data, &self.dialogue.nodes());

        match view {
            View::Selection(selection) => {
                selection
                    .is_available()
                    .then_some(())
                    .ok_or("Selection message is not in completed state, cannot select")?;

                data.visiting_state_mut_or_panic::<SelectionState>()
                    .set_selected(key, selected)?;
                Ok(())
            }
            _ => Err("Current view state is not selection".into()),
        }
    }

    pub(super) fn handle_set_quantity(
        self: &mut Self,
        key: &ItemKey,
        quantity: i64,
    ) -> Result<(), Box<dyn std::error::Error>> {
        tracing::debug!("Selection item {:?} set to quantity {}", key, quantity);
        let mut data = self.store.data.borrow_mut();
        let view = View::new(&self.store.engine, &data, &self.dialogue.nodes());

        match view {
            View::Selection(selection) => {
                selection
                    .is_available()
                    .then_some(())
                    .ok_or("Selection message is not in completed state, cannot select")?;

                data.visiting_state_mut_or_panic::<SelectionState>()
                    .set_quantity(key, quantity)?;
                Ok(())
            }
            _ => Err("Current view state is not selection".into()),
        }
    }

    pub(super) fn handle_commit(self: &mut Self) -> Result<(), Box<dyn std::error::Error>> {
        tracing::debug!("Selection commit requested");
        let mut data = self.store.data.borrow_mut();
        let view = View::new(&self.store.engine, &data, &self.dialogue.nodes());

        match view {
            View::Selection(selection) => {
                selection
                    .is_available()
                    .then_some(())
                    .ok_or("Selection message is not in completed state, cannot commit")?;

                let now = data.clock.now();
                data.visiting_state_mut_or_panic::<SelectionState>()
                    .commit(now)?;
                let valid = match data.state_machine.current_line_type(&self.dialogue.nodes()) {
                    Some(LineType::Selection(selection)) => selection.valid().cloned(),
                    _ => None,
                };
                drop(data);

                // Committed for now, so that `self.selected` and `self.quantities` are what
                // `valid` decides on; undone if it refuses, or fails.
                if let Some(valid) = valid {
                    let accepted = self.boa_ctx.eval_expression(&valid).map_err(Into::into).and_then(
                        |value| {
                            value.as_boolean().ok_or_else(|| {
                                format!(
                                    "selection valid must evaluate to a boolean, but '{valid}' evaluated to {} ({})",
                                    value.display(),
                                    value.type_of()
                                )
                                .into()
                            })
                        },
                    );
                    if !matches!(accepted, Ok(true)) {
                        self.store
                            .data
                            .borrow_mut()
                            .visiting_state_mut_or_panic::<SelectionState>()
                            .undo_commit(matches!(accepted, Ok(false)));
                    }
                    match accepted {
                        Ok(true) => {}
                        // Refused: the selection stays open and says so. Not an error: the
                        // host shows it, and the player changes the quantities.
                        Ok(false) => {
                            tracing::debug!("Selection commit refused by valid: {valid}");
                            return Ok(());
                        }
                        Err(error) => return Err(error),
                    }
                }

                self.handle_advance()
            }
            _ => Err("Current view state is not selection".into()),
        }
    }
}
