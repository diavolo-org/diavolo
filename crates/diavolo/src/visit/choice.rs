use super::impl_visit;
use super::optional_message::OptionalMessage;
use crate::boa_ctx::{EvaluatedChoiceItem, EvaluatedTexts};
use dialogue::ItemKey;
use std::collections::HashSet;

use crate::clock::Timestamp;
use crate::saved::{
    Broken, SavedChoice, SavedChoiceItem, SavedSelected, SavedText, SavedTexts, Times,
};

impl_visit!(ChoiceVisit, Choice);

#[derive(Debug)]
pub(crate) struct ChoiceVisit {
    visited_at: Timestamp,
    items: Vec<EvaluatedChoiceItem>,
    selected: Option<Selected>,
    message: OptionalMessage,
}

impl ChoiceVisit {
    /// A visit at `now`, with the choice's message if it has one. `initial_fast_forward` only
    /// matters for the message.
    pub(crate) fn new(
        initial_fast_forward: bool,
        items: Vec<EvaluatedChoiceItem>,
        message: Option<EvaluatedTexts>,
        now: Timestamp,
    ) -> Self {
        Self {
            visited_at: now,
            items,
            selected: None,
            message: OptionalMessage::new(initial_fast_forward, message, now),
        }
    }

    /// The items shown, evaluated when the line was visited.
    pub(crate) fn items(&self) -> &[EvaluatedChoiceItem] {
        &self.items
    }

    /// The choice selected, if one has been. Change it only through [`Self::select`].
    pub(crate) fn selected(&self) -> Option<&Selected> {
        self.selected.as_ref()
    }

    /// The choice's message, which it may not have.
    pub(crate) fn message(&self) -> &OptionalMessage {
        &self.message
    }

    /// The choice's message, to complete, skip or fast forward it.
    pub(crate) fn message_mut(&mut self) -> &mut OptionalMessage {
        &mut self.message
    }

    /// Records `choice_key` as selected. Fails, keeping the first, if a choice already was.
    pub(crate) fn select(
        &mut self,
        choice_key: &ItemKey,
        now: Timestamp,
    ) -> Result<(), ChoiceError> {
        if self.selected.is_some() {
            return Err(ChoiceError::AlreadySelected);
        }
        self.selected = Some(Selected {
            selected_at: now,
            choice_key: choice_key.clone(),
        });
        Ok(())
    }

    pub(crate) fn save(&self) -> SavedChoice {
        let items = self.items.iter().map(|item| SavedChoiceItem {
            key: item.key.clone(),
            texts: SavedTexts::<SavedText>::save(&item.texts),
            enabled: item.enabled,
            calls: item.calls,
        });
        SavedChoice {
            visited_at: self.visited_at.since_start(),
            message: self.message.save(),
            items: items.collect(),
            selected: self.selected.as_ref().map(|selected| SavedSelected {
                key: selected.choice_key.clone(),
                at: selected.selected_at.since_start(),
            }),
        }
    }

    pub(crate) fn restore(saved: &SavedChoice, times: Times) -> Result<Self, Broken> {
        // What evaluating the items checks.
        let keys: HashSet<&ItemKey> = saved.items.iter().map(|item| &item.key).collect();
        let selected_exists = (saved.selected.iter()).all(|selected| keys.contains(&selected.key));
        if keys.len() < saved.items.len()
            || !saved.items.iter().any(|item| item.enabled)
            || !selected_exists
        {
            return Err(Broken("the items of a choice in it do not fit"));
        }
        let items = saved.items.iter().map(|item| {
            Ok(EvaluatedChoiceItem {
                key: item.key.clone(),
                texts: item.texts.restore()?,
                enabled: item.enabled,
                calls: item.calls,
            })
        });
        let selected = saved.selected.as_ref().map(|selected| {
            Ok(Selected {
                selected_at: times.timestamp(selected.at)?,
                choice_key: selected.key.clone(),
            })
        });
        Ok(Self {
            visited_at: times.timestamp(saved.visited_at)?,
            items: items.collect::<Result<_, _>>()?,
            selected: selected.transpose()?,
            message: OptionalMessage::restore(saved.message.as_ref(), times)?,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Selected {
    pub selected_at: Timestamp,
    pub choice_key: ItemKey,
}

/// Why selecting a choice failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChoiceError {
    /// A choice has already been selected, so another cannot be.
    AlreadySelected,
}

impl std::fmt::Display for ChoiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadySelected => f.write_str("Choice already selected"),
        }
    }
}

impl std::error::Error for ChoiceError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Clock;
    use crate::visit::Visit;
    use std::time::Duration;

    fn timestamp_at(secs: u64) -> Timestamp {
        let mut clock = Clock::default();
        clock.advance(Duration::from_secs(secs));
        clock.now()
    }

    fn key(name: &str) -> ItemKey {
        name.parse().unwrap()
    }

    #[test]
    fn select_fails_and_keeps_the_first_choice() {
        let mut state = ChoiceVisit::new(false, Vec::new(), None, timestamp_at(1));
        assert_eq!(state.visited_at(), timestamp_at(1));
        assert_eq!(state.select(&key("a"), timestamp_at(2)), Ok(()));
        assert_eq!(
            state.select(&key("b"), timestamp_at(3)),
            Err(ChoiceError::AlreadySelected)
        );

        let selected = state.selected().unwrap();
        assert_eq!(selected.choice_key, key("a"));
        assert_eq!(selected.selected_at, timestamp_at(2));
    }

    #[test]
    fn the_message_is_kept_if_given() {
        let state = ChoiceVisit::new(false, Vec::new(), None, timestamp_at(1));
        assert!(state.message().shown().is_none());

        let message = EvaluatedTexts::Universal(String::new().into());
        let state = ChoiceVisit::new(true, Vec::new(), Some(message), timestamp_at(1));
        let message = state.message().shown().unwrap();
        assert!(message.initial_fast_forward);
        assert_eq!(message.shown_at(), timestamp_at(1));
    }
}
