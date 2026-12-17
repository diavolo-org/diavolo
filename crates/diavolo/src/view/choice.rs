use dialogue::ItemKey;

use super::message::MessageView;

use std::borrow::Cow;
use std::time::Duration;

/// A choice line as shown: its items, the one selected, its timeout and its message.
#[derive(Debug, PartialEq, Clone)]
pub struct ChoiceView<'a> {
    items: Vec<ChoiceItem<'a>>,
    /// The item selected when the time is up: `options.default`, or else the first item.
    timeout_key: Cow<'a, ItemKey>,
    /// The time left before the timeout, as of when the view was made. `None` without one.
    remaining: Option<Duration>,
    /// The item selected by an action, not by the timeout.
    selected: Option<Cow<'a, ItemKey>>,
    message_view: Option<MessageView<'a>>,
}

/// One item of a [`ChoiceView`]: its key and its text in the dialogue's language.
#[derive(Debug, PartialEq, Clone)]
pub struct ChoiceItem<'a> {
    key: Cow<'a, ItemKey>,
    text: Cow<'a, str>,
}

impl<'a> ChoiceItem<'a> {
    pub(crate) fn new(key: Cow<'a, ItemKey>, text: Cow<'a, str>) -> Self {
        Self { key, text }
    }

    pub fn key(&self) -> &ItemKey {
        &self.key
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn into_owned(self) -> ChoiceItem<'static> {
        ChoiceItem {
            key: Cow::Owned(self.key.into_owned()),
            text: Cow::Owned(self.text.into_owned()),
        }
    }
}

impl<'a> ChoiceView<'a> {
    /// A choice showing `items`, at least one. `default` is `options.default`, which is one
    /// of them; the timeout selects the first item without it. `remaining` is the time left
    /// before the timeout, `None` without one.
    pub(crate) fn new(
        items: Vec<ChoiceItem<'a>>,
        default: Option<Cow<'a, ItemKey>>,
        remaining: Option<Duration>,
        selected: Option<Cow<'a, ItemKey>>,
        message_view: Option<MessageView<'a>>,
    ) -> Self {
        let timeout_key = default.unwrap_or_else(|| {
            items
                .first()
                .map(|item| item.key.clone())
                .expect("a choice has at least one item, as its items are checked when evaluated")
        });
        Self {
            items,
            timeout_key,
            remaining,
            selected,
            message_view,
        }
    }

    pub fn into_owned(self) -> ChoiceView<'static> {
        ChoiceView {
            items: self.items.into_iter().map(ChoiceItem::into_owned).collect(),
            timeout_key: Cow::Owned(self.timeout_key.into_owned()),
            remaining: self.remaining,
            selected: self.selected.map(|key| Cow::Owned(key.into_owned())),
            message_view: self.message_view.map(MessageView::into_owned),
        }
    }
}

impl ChoiceView<'_> {
    /// Every item, in the order they are written, whether or not they can be selected yet.
    pub fn items(&self) -> &[ChoiceItem<'_>] {
        &self.items
    }

    /// The items, once they can be selected: `None` while the message is still shown.
    pub fn items_available(&self) -> Option<&[ChoiceItem<'_>]> {
        self.is_available().then_some(self.items.as_slice())
    }

    /// The item `key`, if it is one.
    pub fn item(&self, key: &ItemKey) -> Option<&ChoiceItem<'_>> {
        self.items.iter().find(|item| *item.key == *key)
    }

    /// Whether the items can be selected: the message, if any, has completed.
    pub fn is_available(&self) -> bool {
        self.message_view
            .as_ref()
            .is_none_or(MessageView::is_completed)
    }

    /// Whether an item is selected, by an action or by the timeout.
    pub fn is_selected(&self) -> bool {
        self.selected().is_some()
    }

    /// Whether an item was selected by an action, not by the timeout.
    pub fn is_selected_manually(&self) -> bool {
        self.selected.is_some()
    }

    /// The item selected: the one an action selected, or once the time is up without one,
    /// `options.default` (the first item without it). `None` while neither has happened.
    pub fn selected(&self) -> Option<&ItemKey> {
        self.selected_manually()
            .or_else(|| self.is_expired().then_some(self.timeout_key.as_ref()))
    }

    /// The item an action selected, not counting the one the timeout selects.
    pub fn selected_manually(&self) -> Option<&ItemKey> {
        self.selected.as_deref()
    }

    pub fn message_view(&self) -> Option<&MessageView<'_>> {
        self.message_view.as_ref()
    }

    pub fn has_message(&self) -> bool {
        self.message_view.is_some()
    }

    pub fn has_timeout(&self) -> bool {
        self.remaining.is_some()
    }

    /// Whether the time is up. Never while the message is still shown, as the timeout counts
    /// from when it completed.
    pub fn is_expired(&self) -> bool {
        self.remaining_time().is_zero()
    }

    /// The time left before the timeout, in the dialogue's time as of when the view was made
    /// (it only changes on the next view update). The whole timeout while the message is
    /// still shown, and `Duration::MAX` without a timeout.
    pub fn remaining_time(&self) -> Duration {
        self.remaining.unwrap_or(Duration::MAX)
    }
}
