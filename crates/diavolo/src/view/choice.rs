use dialogue::ItemKey;

use super::message::MessageView;

use crate::clock::Timestamp;
use crate::marked_text::MarkedText;

use std::time::Duration;

/// A choice line as shown: its items, the one selected, its timeout and its message.
#[derive(Debug, PartialEq, Clone)]
pub struct ChoiceView {
    items: Vec<ChoiceItem>,
    /// The item selected when the time is up: `options.default`, or else the first
    /// that is enabled.
    timeout_key: ItemKey,
    /// The time left before the timeout, as of when the view was made. `None` without one.
    remaining: Option<Duration>,
    /// When the time is up: `None` without a timeout, or while the message is typing.
    expires_at: Option<Timestamp>,
    /// The item selected by an action, not by the timeout.
    selected: Option<ItemKey>,
    message_view: Option<MessageView>,
}

/// One item of a [`ChoiceView`]: its key, its text in the dialogue's language, and whether it can
/// be selected.
#[derive(Debug, PartialEq, Clone)]
pub struct ChoiceItem {
    key: ItemKey,
    text: MarkedText,
    enabled: bool,
}

impl ChoiceItem {
    pub(crate) fn new(key: ItemKey, text: MarkedText, enabled: bool) -> Self {
        Self { key, text, enabled }
    }

    pub fn key(&self) -> &ItemKey {
        &self.key
    }

    pub fn text(&self) -> &str {
        self.text.text()
    }

    /// The item's text with what its tags say about its parts.
    pub fn marked_text(&self) -> &MarkedText {
        &self.text
    }

    /// Whether it can be selected. One that cannot is there to be shown as such, e.g. grayed out:
    /// selecting it is rejected.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
}

impl ChoiceView {
    /// A choice showing `items`, at least one of them enabled. `default` is `options.default`,
    /// which is such a one; the timeout selects the first of them without it. `remaining` is the
    /// time left before the timeout, `None` without one, and `expires_at` when it is up, once
    /// known.
    pub(crate) fn new(
        items: Vec<ChoiceItem>,
        default: Option<ItemKey>,
        remaining: Option<Duration>,
        expires_at: Option<Timestamp>,
        selected: Option<ItemKey>,
        message_view: Option<MessageView>,
    ) -> Self {
        let timeout_key = default.unwrap_or_else(|| {
            items
                .iter()
                .find(|item| item.enabled)
                .map(|item| item.key.clone())
                .expect("a choice has an enabled item, as its items are checked when evaluated")
        });
        Self {
            items,
            timeout_key,
            remaining,
            expires_at,
            selected,
            message_view,
        }
    }

    /// Every item shown, in the order they are written, whether or not they can be selected
    /// ([`ChoiceItem::is_enabled`]), now or at all. Those whose `if` is `false` are left out.
    pub fn items(&self) -> &[ChoiceItem] {
        &self.items
    }

    /// The items, once they can be selected: `None` while the message is still shown.
    pub fn items_available(&self) -> Option<&[ChoiceItem]> {
        self.is_available().then_some(self.items.as_slice())
    }

    /// The item `key`, if it is one.
    pub fn item(&self, key: &ItemKey) -> Option<&ChoiceItem> {
        self.items.iter().find(|item| item.key == *key)
    }

    /// Whether the items can be shown: the message, if any, has completed.
    pub fn is_available(&self) -> bool {
        self.message_view
            .as_ref()
            .is_none_or(MessageView::is_completed)
    }

    /// Whether an item can be selected now: the items are available, and none is selected,
    /// by an action or by the timeout. Once the time is up the default is selected, and the
    /// choice only waits for `Advance`.
    pub fn can_select(&self) -> bool {
        self.is_available() && !self.is_selected()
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
    /// `options.default` (the first enabled item without it). `None` while neither has happened.
    pub fn selected(&self) -> Option<&ItemKey> {
        self.selected_manually()
            .or_else(|| self.is_expired().then_some(&self.timeout_key))
    }

    /// The item an action selected, not counting the one the timeout selects.
    pub fn selected_manually(&self) -> Option<&ItemKey> {
        self.selected.as_ref()
    }

    pub fn message_view(&self) -> Option<&MessageView> {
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

    /// When the time is up, in the dialogue's time: `None` without a timeout, or while the
    /// message is still shown, as the timeout counts from when it completed.
    pub fn expires_at(&self) -> Option<Timestamp> {
        self.expires_at
    }
}
