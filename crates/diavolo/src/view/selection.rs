use crate::line_state::TotalRange;
use dialogue::{ChoiceKey, QuantityRange};

use super::message::MessageView;

use std::borrow::Cow;

/// A selection line as shown: its items, which of them are selected, and its message.
#[derive(Debug, PartialEq, Clone)]
pub struct SelectionView<'a> {
    items: Vec<SelectionItem<'a>>,
    min: usize,
    max: usize,
    total: TotalRange,
    committed: bool,
    rejected: bool,
    message_view: Option<MessageView<'a>>,
}

/// One item of a [`SelectionView`]: its quantity, 0 when it is not selected, and the range
/// it may take (0 to 1 for a selection without `options.quantity`).
#[derive(Debug, PartialEq, Clone)]
pub struct SelectionItem<'a> {
    key: Cow<'a, ChoiceKey>,
    text: Cow<'a, str>,
    quantity: i64,
    range: QuantityRange,
}

impl<'a> SelectionItem<'a> {
    pub fn new(
        key: Cow<'a, ChoiceKey>,
        text: Cow<'a, str>,
        quantity: i64,
        range: QuantityRange,
    ) -> Self {
        Self {
            key,
            text,
            quantity,
            range,
        }
    }

    pub fn key(&self) -> &ChoiceKey {
        &self.key
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the item is selected now: its quantity is not 0.
    pub fn is_selected(&self) -> bool {
        self.quantity != 0
    }

    /// The item's quantity now.
    pub fn quantity(&self) -> i64 {
        self.quantity
    }

    /// The least quantity the item may have.
    pub fn min_quantity(&self) -> i64 {
        self.range.min
    }

    /// The most quantity the item may have.
    pub fn max_quantity(&self) -> i64 {
        self.range.max
    }

    fn into_owned(self) -> SelectionItem<'static> {
        SelectionItem {
            key: Cow::Owned(self.key.into_owned()),
            text: Cow::Owned(self.text.into_owned()),
            quantity: self.quantity,
            range: self.range,
        }
    }
}

impl<'a> SelectionView<'a> {
    pub fn new(
        items: Vec<SelectionItem<'a>>,
        min: usize,
        max: usize,
        total: TotalRange,
        committed: bool,
        rejected: bool,
        message_view: Option<MessageView<'a>>,
    ) -> Self {
        Self {
            items,
            min,
            max,
            total,
            committed,
            rejected,
            message_view,
        }
    }

    pub fn into_owned(self) -> SelectionView<'static> {
        SelectionView {
            items: self
                .items
                .into_iter()
                .map(SelectionItem::into_owned)
                .collect(),
            min: self.min,
            max: self.max,
            total: self.total,
            committed: self.committed,
            rejected: self.rejected,
            message_view: self.message_view.map(MessageView::into_owned),
        }
    }
}

impl SelectionView<'_> {
    /// Every item, in the order they are written, whether or not they can be selected yet.
    pub fn items(&self) -> &[SelectionItem<'_>] {
        &self.items
    }

    /// The items, once they can be selected: `None` while the message is still shown.
    pub fn items_available(&self) -> Option<&[SelectionItem<'_>]> {
        self.is_available().then_some(self.items.as_slice())
    }

    /// The keys selected now, in the order of the items.
    pub fn selected_keys(&self) -> impl Iterator<Item = &ChoiceKey> {
        self.items
            .iter()
            .filter(|item| item.is_selected())
            .map(|item| item.key())
    }

    pub fn selected_count(&self) -> usize {
        self.items.iter().filter(|item| item.is_selected()).count()
    }

    /// The item `key`, if it is one.
    pub fn item(&self, key: &ChoiceKey) -> Option<&SelectionItem<'_>> {
        self.items.iter().find(|item| *item.key == *key)
    }

    /// Whether the item `key` can be given `quantity` now: the items are available and not
    /// committed, `quantity` is in its range, selecting it would not go beyond `max`, and the
    /// total would not move further outside its range.
    pub fn can_set_quantity(&self, key: &ChoiceKey, quantity: i64) -> bool {
        let Some(item) = self.item(key) else {
            return false;
        };
        if quantity == item.quantity {
            return self.is_available() && !self.committed;
        }
        let selects_another = item.quantity == 0;
        let total = self.total();
        let next = total.saturating_sub(item.quantity).saturating_add(quantity);
        self.is_available()
            && !self.committed
            && item.range.contains(quantity)
            && !(selects_another && self.selected_count() >= self.max)
            && self.total.allows_move(total, next)
    }

    /// The sum of the quantities now, negative ones included.
    pub fn total(&self) -> i64 {
        self.items
            .iter()
            .fold(0, |sum: i64, item| sum.saturating_add(item.quantity))
    }

    /// The range the total must be in to commit, from `options.quantity.total`.
    pub fn total_range(&self) -> TotalRange {
        self.total
    }

    /// Whether `options.valid` refused the last commit, and no quantity has changed since:
    /// the host may tell the player why (e.g. not enough money).
    pub fn is_rejected(&self) -> bool {
        self.rejected
    }

    /// Whether the quantity of `key` can go up by one now.
    pub fn can_increase(&self, key: &ChoiceKey) -> bool {
        self.item(key)
            .is_some_and(|item| self.can_set_quantity(key, item.quantity.saturating_add(1)))
    }

    /// Whether the quantity of `key` can go down by one now.
    pub fn can_decrease(&self, key: &ChoiceKey) -> bool {
        self.item(key)
            .is_some_and(|item| self.can_set_quantity(key, item.quantity.saturating_sub(1)))
    }

    /// How many items must be selected to commit.
    pub fn min(&self) -> usize {
        self.min
    }

    /// How many items may be selected at once.
    pub fn max(&self) -> usize {
        self.max
    }

    /// Whether the items can be selected: there is no message, or it has completed.
    pub fn is_available(&self) -> bool {
        match &self.message_view {
            None => true,
            Some(message_view) => message_view.is_completed(),
        }
    }

    pub fn is_committed(&self) -> bool {
        self.committed
    }

    /// Whether one more item can be selected now.
    pub fn can_select_more(&self) -> bool {
        self.is_available() && !self.committed && self.selected_count() < self.max
    }

    /// Whether the items selected now can be committed, as far as `min` and the total tell:
    /// `options.valid` is only known when the commit is tried.
    pub fn can_commit(&self) -> bool {
        self.is_available()
            && !self.committed
            && self.selected_count() >= self.min
            && self.total.contains(self.total())
    }

    pub fn message_view(&self) -> &Option<MessageView<'_>> {
        &self.message_view
    }

    pub fn has_message(&self) -> bool {
        self.message_view.is_some()
    }
}
