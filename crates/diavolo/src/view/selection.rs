use crate::marked_text::MarkedText;
use crate::visit::TotalRange;
use crate::visit::selection::SelectionLimits;
use dialogue::{ItemKey, QuantityRange};

use super::message::MessageView;

/// A selection line as shown: its items, which of them are selected, and its message.
#[derive(Debug, PartialEq, Clone)]
pub struct SelectionView {
    items: Vec<SelectionItem>,
    limits: SelectionLimits,
    status: SelectionStatus,
    message_view: Option<MessageView>,
}

/// Where a selection stands: open to change, its last commit refused, or committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectionStatus {
    Open,
    /// `options.valid` refused the last commit, and no quantity has changed since.
    Rejected,
    Committed,
}

/// One item of a [`SelectionView`]: its quantity, 0 when it is not selected, and the range
/// it may take (0 to 1 for a selection without `options.quantity`).
#[derive(Debug, PartialEq, Clone)]
pub struct SelectionItem {
    key: ItemKey,
    text: MarkedText,
    quantity: i64,
    range: QuantityRange,
}

impl SelectionItem {
    pub(crate) fn new(key: ItemKey, text: MarkedText, quantity: i64, range: QuantityRange) -> Self {
        Self {
            key,
            text,
            quantity,
            range,
        }
    }

    pub fn key(&self) -> &ItemKey {
        &self.key
    }

    /// The item's text, in the dialogue's language.
    pub fn text(&self) -> &str {
        self.text.text()
    }

    /// The item's text with what its tags say about its parts.
    pub fn marked_text(&self) -> &MarkedText {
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

    /// The range the item's quantity may take.
    pub fn range(&self) -> QuantityRange {
        self.range
    }
}

impl SelectionView {
    pub(crate) fn new(
        items: Vec<SelectionItem>,
        limits: SelectionLimits,
        status: SelectionStatus,
        message_view: Option<MessageView>,
    ) -> Self {
        Self {
            items,
            limits,
            status,
            message_view,
        }
    }

    /// Every item, in the order they are written, whether or not they can be selected yet.
    pub fn items(&self) -> &[SelectionItem] {
        &self.items
    }

    /// The items, once they can be selected: `None` while the message is still shown.
    pub fn items_available(&self) -> Option<&[SelectionItem]> {
        self.is_available().then_some(self.items.as_slice())
    }

    /// The item `key`, if it is one.
    pub fn item(&self, key: &ItemKey) -> Option<&SelectionItem> {
        self.items.iter().find(|item| item.key == *key)
    }

    /// The keys selected now, in the order of the items.
    pub fn selected_keys(&self) -> impl Iterator<Item = &ItemKey> {
        self.items
            .iter()
            .filter(|item| item.is_selected())
            .map(|item| item.key())
    }

    /// How many items are selected now.
    pub fn selected_count(&self) -> usize {
        self.items.iter().filter(|item| item.is_selected()).count()
    }

    /// The sum of the quantities now, negative ones included.
    pub fn total(&self) -> i64 {
        self.items
            .iter()
            .fold(0, |sum: i64, item| sum.saturating_add(item.quantity))
    }

    /// How many items must be selected to commit.
    pub fn min(&self) -> usize {
        self.limits.min
    }

    /// How many items may be selected at once.
    pub fn max(&self) -> usize {
        self.limits.max
    }

    /// The range the total must be in to commit, from `options.quantity.total`.
    pub fn total_range(&self) -> TotalRange {
        self.limits.total
    }

    /// Whether the items can be selected: there is no message, or it has completed.
    pub fn is_available(&self) -> bool {
        self.message_view
            .as_ref()
            .is_none_or(MessageView::is_completed)
    }

    /// Whether the quantities can be changed or committed now: the items are available and
    /// not committed.
    pub fn can_edit(&self) -> bool {
        self.is_available() && !self.is_committed()
    }

    /// Whether the selection has been committed. It then moves on, so a view seldom shows it.
    pub fn is_committed(&self) -> bool {
        self.status == SelectionStatus::Committed
    }

    /// Whether `options.valid` refused the last commit, and no quantity has changed since:
    /// the host may tell the player why (e.g. not enough money).
    pub fn is_rejected(&self) -> bool {
        self.status == SelectionStatus::Rejected
    }

    /// Whether the item `key` can be given `quantity` now: the selection can be edited,
    /// `quantity` is in its range, selecting it would not go beyond `max`, and the total would
    /// not move further outside its range. The same check as when the quantity is set.
    pub fn can_set_quantity(&self, key: &ItemKey, quantity: i64) -> bool {
        self.item(key)
            .is_some_and(|item| self.can_set_item_quantity(item, quantity))
    }

    /// Whether the quantity of `key` can go up by one now.
    pub fn can_increase(&self, key: &ItemKey) -> bool {
        self.item(key).is_some_and(|item| {
            item.quantity
                .checked_add(1)
                .is_some_and(|quantity| self.can_set_item_quantity(item, quantity))
        })
    }

    /// Whether the quantity of `key` can go down by one now.
    pub fn can_decrease(&self, key: &ItemKey) -> bool {
        self.item(key).is_some_and(|item| {
            item.quantity
                .checked_sub(1)
                .is_some_and(|quantity| self.can_set_item_quantity(item, quantity))
        })
    }

    /// Whether one more item can be selected now.
    pub fn can_select_more(&self) -> bool {
        self.can_edit() && self.selected_count() < self.limits.max
    }

    /// Whether the items selected now can be committed, as far as `min` and the total tell:
    /// `options.valid` is only known when the commit is tried. The same check as when the
    /// commit is made.
    pub fn can_commit(&self) -> bool {
        self.can_edit()
            && self
                .limits
                .check_commit(self.selected_count(), self.total())
                .is_ok()
    }

    /// The selection's message, if it has one.
    pub fn message_view(&self) -> Option<&MessageView> {
        self.message_view.as_ref()
    }

    /// Whether the selection has a message (`options.message`).
    pub fn has_message(&self) -> bool {
        self.message_view.is_some()
    }

    fn can_set_item_quantity(&self, item: &SelectionItem, quantity: i64) -> bool {
        self.can_edit()
            && self
                .limits
                .check_set_quantity(
                    &item.key,
                    item.range,
                    item.quantity,
                    quantity,
                    self.selected_count(),
                    self.total(),
                )
                .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(items: &[(&str, i64, QuantityRange)], status: SelectionStatus) -> SelectionView {
        let items = items
            .iter()
            .map(|(key, quantity, range)| {
                SelectionItem::new(key.parse().unwrap(), (*key).into(), *quantity, *range)
            })
            .collect();
        let limits = SelectionLimits {
            min: 0,
            max: usize::MAX,
            total: TotalRange::UNBOUNDED,
        };
        SelectionView::new(items, limits, status, None)
    }

    fn key(key: &str) -> ItemKey {
        key.parse().unwrap()
    }

    #[test]
    fn a_quantity_at_the_end_of_i64_cannot_go_further() {
        let range = QuantityRange {
            min: i64::MIN,
            max: i64::MAX,
        };
        let view = view(
            &[("top", i64::MAX, range), ("bottom", i64::MIN, range)],
            SelectionStatus::Open,
        );
        assert!(!view.can_increase(&key("top")));
        assert!(view.can_decrease(&key("top")));
        assert!(!view.can_decrease(&key("bottom")));
        assert!(view.can_increase(&key("bottom")));
    }

    #[test]
    fn nothing_can_change_once_committed() {
        let view = view(
            &[("a", 1, QuantityRange::SELECTED_OR_NOT)],
            SelectionStatus::Committed,
        );
        assert!(!view.can_edit());
        assert!(!view.can_set_quantity(&key("a"), 1));
        assert!(!view.can_decrease(&key("a")));
        assert!(!view.can_commit());
        assert!(view.is_committed() && !view.is_rejected());
    }

    #[test]
    fn a_quantity_out_of_its_range_cannot_be_set_even_if_unchanged() {
        let view = view(
            &[("a", 0, QuantityRange::SELECTED_OR_NOT)],
            SelectionStatus::Open,
        );
        assert!(view.can_set_quantity(&key("a"), 0));
        assert!(!view.can_set_quantity(&key("a"), 2));
        assert!(!view.can_set_quantity(&key("missing"), 0));
    }
}
