use super::impl_visit;
use super::optional_message::OptionalMessage;
use crate::boa_ctx::{EvaluatedChoiceTexts, EvaluatedTexts};
use crate::clock::Timestamp;
use crate::saved::{
    Broken, SavedCommitted, SavedQuantity, SavedSelection, SavedSelectionItem, SavedText,
    SavedTexts, Times,
};
use dialogue::{ItemKey, QuantityRange};
use std::collections::HashSet;

impl_visit!(SelectionVisit, Selection);

/// One visit to a selection line: the quantity of each item now, and what was committed.
///
/// An item whose quantity is not 0 is selected. Without `options.quantity` every item's range
/// is 0 to 1, so it is just selected or not.
#[derive(Debug)]
pub(crate) struct SelectionVisit {
    visited_at: Timestamp,
    texts: EvaluatedChoiceTexts,
    /// The quantity of each item, in the order of `texts`.
    quantities: Vec<i64>,
    /// The range of each item, in the order of `texts`.
    ranges: Vec<QuantityRange>,
    /// How many items must be selected to commit.
    min: usize,
    /// How many items may be selected at once.
    max: usize,
    /// The range of the sum of the quantities.
    total: TotalRange,
    committed: Option<Committed>,
    /// Whether the last commit was refused by `options.valid`, with nothing changed since.
    rejected: bool,
    message: OptionalMessage,
}

/// What a selection's visit was given when it was made, beside its texts.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SelectionBounds {
    /// The quantity each item starts with that is not 0.
    pub initial: Vec<(ItemKey, i64)>,
    /// The range of each item, in the order of the items.
    pub ranges: Vec<QuantityRange>,
    pub min: usize,
    pub max: usize,
    pub total: TotalRange,
}

/// The range of the sum of a selection's quantities, from `options.quantity.total`: either end
/// may be open. Unlike an item's range it need not include 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TotalRange {
    pub min: Option<i64>,
    pub max: Option<i64>,
}

impl TotalRange {
    /// No bound at either end: any total.
    pub const UNBOUNDED: Self = Self {
        min: None,
        max: None,
    };

    pub fn contains(&self, total: i64) -> bool {
        self.offset(total) == 0
    }

    /// Whether a quantity may change so that the total goes from `from` to `to`: `to` is within
    /// the range, or outside it on the same side as `from` and no further out. Jumping over the
    /// range to the other side gets no closer to committing.
    pub(crate) fn allows_move(&self, from: i64, to: i64) -> bool {
        let (from, to) = (self.offset(from), self.offset(to));
        to == 0 || (from.signum() == to.signum() && to.unsigned_abs() <= from.unsigned_abs())
    }

    /// How far `total` is outside the range: negative below it, positive above, 0 within.
    fn offset(&self, total: i64) -> i64 {
        match (self.min, self.max) {
            (Some(min), _) if total < min => total.saturating_sub(min),
            (_, Some(max)) if total > max => total.saturating_sub(max),
            _ => 0,
        }
    }
}

impl std::fmt::Display for TotalRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.min, self.max) {
            (Some(min), Some(max)) => write!(f, "{min} to {max}"),
            (Some(min), None) => write!(f, "at least {min}"),
            (None, Some(max)) => write!(f, "at most {max}"),
            (None, None) => f.write_str("any"),
        }
    }
}

/// How many items a selection may have selected and what its quantities may sum to: the rules
/// a change or a commit is checked against, by the state when it is made and by the view to
/// tell whether it can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SelectionLimits {
    /// How many items must be selected to commit.
    pub min: usize,
    /// How many items may be selected at once.
    pub max: usize,
    /// The range of the sum of the quantities.
    pub total: TotalRange,
}

impl SelectionLimits {
    /// Whether the item `key`, in `range` and at `current`, may be given `quantity`, with
    /// `selected_count` items selected and the quantities summing to `total`.
    ///
    /// `quantity` must be in `range`. Setting the quantity it has then succeeds. Otherwise
    /// selecting one more item must not go beyond `max`, and the total must not move further
    /// outside its range: one outside it (e.g. from initial quantities) may move toward it.
    pub(crate) fn check_set_quantity(
        &self,
        key: &ItemKey,
        range: QuantityRange,
        current: i64,
        quantity: i64,
        selected_count: usize,
        total: i64,
    ) -> Result<(), SelectionError> {
        if !range.contains(quantity) {
            return Err(SelectionError::OutOfRange {
                key: key.clone(),
                quantity,
                range,
            });
        }
        if current == quantity {
            return Ok(());
        }
        if current == 0 && selected_count >= self.max {
            return Err(SelectionError::MaxReached { max: self.max });
        }
        let next = total.saturating_sub(current).saturating_add(quantity);
        if !self.total.allows_move(total, next) {
            return Err(SelectionError::TotalOutOfRange {
                total: next,
                range: self.total,
            });
        }
        Ok(())
    }

    /// Whether `selected_count` items, with quantities summing to `total`, may be committed:
    /// at least `min` are selected and the total is within its range.
    pub(crate) fn check_commit(
        &self,
        selected_count: usize,
        total: i64,
    ) -> Result<(), SelectionError> {
        if selected_count < self.min {
            return Err(SelectionError::TooFew {
                count: selected_count,
                min: self.min,
            });
        }
        if !self.total.contains(total) {
            return Err(SelectionError::TotalOutOfRange {
                total,
                range: self.total,
            });
        }
        Ok(())
    }
}

impl SelectionVisit {
    /// A visit at `now`, with the quantities of `bounds.initial` and the selection's message if
    /// it has one. `initial_fast_forward` only matters for the message.
    ///
    /// An initial quantity outside its item's range is brought within it: a range evaluated from
    /// an expression may be narrower than `initial` was written for. The dialogue was validated,
    /// so every initial key is an item: one that is not is ignored.
    pub(crate) fn new(
        initial_fast_forward: bool,
        texts: EvaluatedChoiceTexts,
        message: Option<EvaluatedTexts>,
        bounds: SelectionBounds,
        now: Timestamp,
    ) -> Self {
        debug_assert_eq!(
            texts.iter().count(),
            bounds.ranges.len(),
            "a range for each item"
        );
        let quantities: Vec<i64> = texts
            .iter()
            .zip(&bounds.ranges)
            .map(|((key, _), range)| {
                bounds
                    .initial
                    .iter()
                    .find_map(|(initial, n)| (initial == key).then_some(*n))
                    .map_or(0, |n| n.clamp(range.min, range.max))
            })
            .collect();
        Self {
            visited_at: now,
            texts,
            quantities,
            ranges: bounds.ranges,
            min: bounds.min,
            max: bounds.max,
            total: bounds.total,
            committed: None,
            rejected: false,
            message: OptionalMessage::new(initial_fast_forward, message, now),
        }
    }

    /// The items' texts, evaluated when the line was visited.
    pub(crate) fn texts(&self) -> &EvaluatedChoiceTexts {
        &self.texts
    }

    /// The rules a change or a commit is checked against.
    pub(crate) fn limits(&self) -> SelectionLimits {
        SelectionLimits {
            min: self.min,
            max: self.max,
            total: self.total,
        }
    }

    /// The sum of the quantities now, negative ones included.
    pub(crate) fn total(&self) -> i64 {
        Self::sum(&self.quantities)
    }

    /// Whether `options.valid` refused the last commit, and nothing has changed since.
    pub(crate) fn is_rejected(&self) -> bool {
        self.rejected
    }

    /// The selection's message, which it may not have.
    pub(crate) fn message(&self) -> &OptionalMessage {
        &self.message
    }

    /// The selection's message, to complete, skip or fast forward it.
    pub(crate) fn message_mut(&mut self) -> &mut OptionalMessage {
        &mut self.message
    }

    /// The quantity of the item `key` now: 0 if it is not selected, or not an item.
    pub(crate) fn quantity(&self, key: &ItemKey) -> i64 {
        self.position(key).map_or(0, |index| self.quantities[index])
    }

    /// The range of the item `key`, if it is one.
    pub(crate) fn range(&self, key: &ItemKey) -> Option<QuantityRange> {
        self.position(key).map(|index| self.ranges[index])
    }

    /// Whether the item `key` is selected now: its quantity is not 0.
    pub(crate) fn is_selected(&self, key: &ItemKey) -> bool {
        self.quantity(key) != 0
    }

    /// The keys selected now, with their quantities, in the order of the items.
    pub(crate) fn selected(&self) -> impl Iterator<Item = (&ItemKey, i64)> {
        self.texts
            .iter()
            .zip(&self.quantities)
            .filter(|(_, n)| **n != 0)
            .map(|((key, _), n)| (key, *n))
    }

    /// How many items are selected now.
    pub(crate) fn selected_count(&self) -> usize {
        self.quantities.iter().filter(|n| **n != 0).count()
    }

    /// What was committed, once it has been. Change it only through [`Self::commit`].
    pub(crate) fn committed(&self) -> Option<&Committed> {
        self.committed.as_ref()
    }

    /// Sets the quantity of the item `key`; 0 unselects it. Setting the quantity it has
    /// changes nothing and succeeds, so a host that sends it twice does not count it twice.
    pub(crate) fn set_quantity(
        &mut self,
        key: &ItemKey,
        quantity: i64,
    ) -> Result<(), SelectionError> {
        if self.committed.is_some() {
            return Err(SelectionError::AlreadyCommitted);
        }
        let index = self
            .position(key)
            .ok_or_else(|| SelectionError::UnknownKey(key.clone()))?;
        let current = self.quantities[index];
        self.limits().check_set_quantity(
            key,
            self.ranges[index],
            current,
            quantity,
            self.selected_count(),
            self.total(),
        )?;
        if current == quantity {
            return Ok(());
        }
        self.quantities[index] = quantity;
        self.rejected = false;
        Ok(())
    }

    /// Selects (quantity 1) or unselects (quantity 0) the item `key`. Selecting an item that
    /// already has a quantity keeps it, so doing it again changes nothing and succeeds.
    pub(crate) fn set_selected(
        &mut self,
        key: &ItemKey,
        selected: bool,
    ) -> Result<(), SelectionError> {
        if selected && self.is_selected(key) && self.committed.is_none() {
            return Ok(());
        }
        self.set_quantity(key, i64::from(selected))
    }

    /// Commits the quantities now, which ends the selection.
    pub(crate) fn commit(&mut self, now: Timestamp) -> Result<(), SelectionError> {
        if self.committed.is_some() {
            return Err(SelectionError::AlreadyCommitted);
        }
        self.limits()
            .check_commit(self.selected_count(), self.total())?;
        self.rejected = false;
        self.committed = Some(Committed {
            committed_at: now,
            items: self.selected().map(|(key, n)| (key.clone(), n)).collect(),
        });
        Ok(())
    }

    /// Undoes the commit just made, because `options.valid` refused it (`refused`) or failed:
    /// the selection stays open with the same quantities. If refused, [`Self::is_rejected`]
    /// says so until one changes.
    pub(crate) fn undo_commit(&mut self, refused: bool) {
        debug_assert!(self.committed.is_some(), "a commit to undo");
        self.committed = None;
        self.rejected = refused;
    }

    pub(crate) fn save(&self) -> SavedSelection {
        let items = self.texts.iter().zip(&self.quantities).zip(&self.ranges);
        SavedSelection {
            visited_at: self.visited_at.since_start(),
            message: self.message.save(),
            items: items
                .map(|(((key, texts), quantity), range)| SavedSelectionItem {
                    key: key.clone(),
                    texts: SavedTexts::<SavedText>::save(texts),
                    quantity: *quantity,
                    min: range.min,
                    max: range.max,
                })
                .collect(),
            min: self.min,
            max: self.max,
            min_total: self.total.min,
            max_total: self.total.max,
            committed: self.committed.as_ref().map(|committed| SavedCommitted {
                items: (committed.items.iter())
                    .map(|(key, quantity)| SavedQuantity {
                        key: key.clone(),
                        quantity: *quantity,
                    })
                    .collect(),
                at: committed.committed_at.since_start(),
            }),
            rejected: self.rejected,
        }
    }

    pub(crate) fn restore(saved: &SavedSelection, times: Times) -> Result<Self, Broken> {
        // What evaluating the items checks.
        let keys: HashSet<&ItemKey> = saved.items.iter().map(|item| &item.key).collect();
        let in_range = |item: &SavedSelectionItem| (item.min..=item.max).contains(&item.quantity);
        if keys.len() < saved.items.len() || !saved.items.iter().all(in_range) {
            return Err(Broken("the items of a selection in it do not fit"));
        }
        let texts = (saved.items.iter())
            .map(|item| Ok((item.key.clone(), item.texts.restore()?)))
            .collect::<Result<_, _>>()?;
        let committed = saved.committed.as_ref().map(|committed| {
            Ok(Committed {
                committed_at: times.timestamp(committed.at)?,
                items: (committed.items.iter())
                    .map(|item| (item.key.clone(), item.quantity))
                    .collect(),
            })
        });
        Ok(Self {
            visited_at: times.timestamp(saved.visited_at)?,
            texts: EvaluatedChoiceTexts::new(texts),
            quantities: saved.items.iter().map(|item| item.quantity).collect(),
            ranges: (saved.items.iter())
                .map(|item| QuantityRange {
                    min: item.min,
                    max: item.max,
                })
                .collect(),
            min: saved.min,
            max: saved.max,
            total: TotalRange {
                min: saved.min_total,
                max: saved.max_total,
            },
            committed: committed.transpose()?,
            rejected: saved.rejected,
            message: OptionalMessage::restore(saved.message.as_ref(), times)?,
        })
    }

    fn sum(quantities: &[i64]) -> i64 {
        quantities.iter().fold(0, |sum, n| sum.saturating_add(*n))
    }

    fn position(&self, key: &ItemKey) -> Option<usize> {
        self.texts.iter().position(|(item, _)| item == key)
    }
}

/// What a selection committed, and when.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Committed {
    pub committed_at: Timestamp,
    /// The items selected, with their quantities (never 0), in the order of the items.
    pub items: Vec<(ItemKey, i64)>,
}

impl Committed {
    /// The keys selected, in the order of the items.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &ItemKey> {
        self.items.iter().map(|(key, _)| key)
    }
}

/// Why an action on a selection failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionError {
    /// The key is not one of the items.
    UnknownKey(ItemKey),
    /// The quantity is outside the item's range.
    OutOfRange {
        key: ItemKey,
        quantity: i64,
        range: QuantityRange,
    },
    /// As many items as `max` are selected already.
    MaxReached { max: usize },
    /// Fewer items than `min` are selected, so they cannot be committed.
    TooFew { count: usize, min: usize },
    /// The sum of the quantities would be, or is, outside `options.quantity.total`: setting a
    /// quantity fails if it moves the sum further out, and committing fails unless it is within.
    TotalOutOfRange { total: i64, range: TotalRange },
    /// The selection has been committed, so it cannot change.
    AlreadyCommitted,
}

impl std::fmt::Display for SelectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownKey(key) => write!(f, "'{key}' is not one of the selection's items"),
            Self::OutOfRange {
                key,
                quantity,
                range,
            } => write!(
                f,
                "Quantity {quantity} of '{key}' is outside its range of {range}"
            ),
            Self::MaxReached { max } => write!(f, "{max} items are selected already, the most"),
            Self::TooFew { count, min } => {
                write!(f, "{count} items are selected, but at least {min} must be")
            }
            Self::TotalOutOfRange { total, range } => write!(
                f,
                "The quantities sum to {total}, outside the total's range of {range}"
            ),
            Self::AlreadyCommitted => f.write_str("Selection already committed"),
        }
    }
}

impl std::error::Error for SelectionError {}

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

    fn keys(names: &[&str]) -> Vec<ItemKey> {
        names.iter().map(|name| key(name)).collect()
    }

    /// A selection of the items a, b and c, each in `range`.
    fn state_in(
        range: QuantityRange,
        initial: &[(&str, i64)],
        min: usize,
        max: usize,
    ) -> SelectionVisit {
        let texts = ["a", "b", "c"]
            .iter()
            .map(|name| (key(name), EvaluatedTexts::Universal((*name).into())))
            .collect();
        let bounds = SelectionBounds {
            initial: initial.iter().map(|(name, n)| (key(name), *n)).collect(),
            ranges: vec![range; 3],
            min,
            max,
            total: TotalRange::UNBOUNDED,
        };
        let texts = EvaluatedChoiceTexts::new(texts);
        SelectionVisit::new(false, texts, None, bounds, timestamp_at(1))
    }

    /// A selection of the items a, b and c, each selected or not.
    fn state(initial: &[&str], min: usize, max: usize) -> SelectionVisit {
        let initial: Vec<_> = initial.iter().map(|name| (*name, 1)).collect();
        state_in(QuantityRange::SELECTED_OR_NOT, &initial, min, max)
    }

    fn selected(state: &SelectionVisit) -> Vec<&str> {
        state.selected().map(|(key, _)| key.as_str()).collect()
    }

    #[test]
    fn starts_with_the_initial_keys_selected() {
        let state = state(&["c", "a"], 0, 3);
        assert_eq!(state.visited_at(), timestamp_at(1));
        // In the order of the items, not of `initial`.
        assert_eq!(selected(&state), ["a", "c"]);
        assert!(state.is_selected(&key("a")));
        assert!(!state.is_selected(&key("b")));
        assert_eq!(state.selected_count(), 2);
        assert!(state.committed().is_none());
    }

    #[test]
    fn items_are_selected_and_unselected() {
        let mut state = state(&[], 0, 3);
        assert_eq!(state.set_selected(&key("b"), true), Ok(()));
        assert_eq!(state.set_selected(&key("a"), true), Ok(()));
        assert_eq!(selected(&state), ["a", "b"]);

        // Setting it again changes nothing.
        assert_eq!(state.set_selected(&key("b"), true), Ok(()));
        assert_eq!(state.set_selected(&key("b"), false), Ok(()));
        assert_eq!(state.set_selected(&key("b"), false), Ok(()));
        assert_eq!(selected(&state), ["a"]);

        assert_eq!(
            state.set_selected(&key("d"), true),
            Err(SelectionError::UnknownKey(key("d")))
        );
        // Without `quantity`, 2 is out of range.
        assert_eq!(
            state.set_quantity(&key("a"), 2),
            Err(SelectionError::OutOfRange {
                key: key("a"),
                quantity: 2,
                range: QuantityRange::SELECTED_OR_NOT,
            })
        );
    }

    #[test]
    fn no_more_than_max_are_selected() {
        let mut state = state(&["a"], 0, 2);
        assert_eq!(state.set_selected(&key("b"), true), Ok(()));
        assert_eq!(
            state.set_selected(&key("c"), true),
            Err(SelectionError::MaxReached { max: 2 })
        );
        // Unselecting one makes room again.
        assert_eq!(state.set_selected(&key("a"), false), Ok(()));
        assert_eq!(state.set_selected(&key("c"), true), Ok(()));
        assert_eq!(selected(&state), ["b", "c"]);
    }

    #[test]
    fn initial_quantities_are_brought_within_the_range() {
        let range = QuantityRange { min: -2, max: 3 };
        let state = state_in(range, &[("a", -5), ("b", 9), ("c", 1)], 0, 3);
        assert_eq!(state.quantity(&key("a")), -2);
        assert_eq!(state.quantity(&key("b")), 3);
        assert_eq!(state.quantity(&key("c")), 1);
    }

    #[test]
    fn quantities_stay_in_range_and_count_once_each() {
        let range = QuantityRange { min: -20, max: 20 };
        let mut state = state_in(range, &[("b", -3)], 0, 2);
        assert_eq!(state.quantity(&key("b")), -3);
        assert_eq!(state.range(&key("b")), Some(range));

        assert_eq!(state.set_quantity(&key("a"), 20), Ok(()));
        assert_eq!(
            state.set_quantity(&key("a"), 21),
            Err(SelectionError::OutOfRange {
                key: key("a"),
                quantity: 21,
                range,
            })
        );
        // Changing a selected item's quantity does not count it again against `max`.
        assert_eq!(state.set_quantity(&key("b"), -20), Ok(()));
        assert_eq!(
            state.set_quantity(&key("c"), 1),
            Err(SelectionError::MaxReached { max: 2 })
        );
        // Selecting an item with a quantity keeps it.
        assert_eq!(state.set_selected(&key("a"), true), Ok(()));
        assert_eq!(state.quantity(&key("a")), 20);
        // Quantity 0 unselects it.
        assert_eq!(state.set_quantity(&key("a"), 0), Ok(()));
        assert!(!state.is_selected(&key("a")));
        assert_eq!(state.set_quantity(&key("c"), 5), Ok(()));

        assert_eq!(state.commit(timestamp_at(2)), Ok(()));
        let committed = state.committed().unwrap();
        assert_eq!(committed.items, vec![(key("b"), -20), (key("c"), 5)]);
        assert_eq!(
            committed.keys().cloned().collect::<Vec<_>>(),
            keys(&["b", "c"])
        );
    }

    #[test]
    fn the_total_never_moves_further_out_and_must_be_within_to_commit() {
        let range = QuantityRange { min: -9, max: 9 };
        let mut state = state_in(range, &[("a", 8)], 0, 3);
        state.total = TotalRange {
            min: Some(1),
            max: Some(5),
        };
        assert_eq!(state.total(), 8);
        // Outside from the start: committing fails, moving toward the range does not.
        let range = state.limits().total;
        let out = |total| SelectionError::TotalOutOfRange { total, range };
        assert_eq!(state.commit(timestamp_at(2)), Err(out(8)));
        assert_eq!(state.set_quantity(&key("b"), 1), Err(out(9)));
        assert_eq!(state.set_quantity(&key("b"), -2), Ok(()));
        assert_eq!(state.set_quantity(&key("b"), -1), Err(out(7)));
        assert_eq!(state.total(), 6);
        // Selling may be offset by buying, as long as the sum stays within.
        assert_eq!(state.set_quantity(&key("c"), -1), Ok(()));
        assert_eq!(state.set_quantity(&key("c"), -6), Err(out(0)));
        assert_eq!(state.total(), 5);
        // Nor jump over it to the other side.
        assert_eq!(state.set_quantity(&key("a"), 0), Err(out(-3)));
        assert_eq!(state.commit(timestamp_at(3)), Ok(()));
    }

    #[test]
    fn a_rejected_commit_reopens_until_something_changes() {
        let mut state = state(&["a"], 0, 3);
        assert_eq!(state.commit(timestamp_at(2)), Ok(()));
        state.undo_commit(true);
        assert!(state.committed().is_none());
        assert!(state.is_rejected());
        // Setting what it has already changes nothing.
        assert_eq!(state.set_selected(&key("a"), true), Ok(()));
        assert!(state.is_rejected());
        assert_eq!(state.set_selected(&key("b"), true), Ok(()));
        assert!(!state.is_rejected());
        assert_eq!(selected(&state), ["a", "b"]);
    }

    #[test]
    fn selecting_fails_where_1_is_out_of_range() {
        let mut state = state_in(QuantityRange { min: -5, max: 0 }, &[], 0, 3);
        assert!(matches!(
            state.set_selected(&key("a"), true),
            Err(SelectionError::OutOfRange { quantity: 1, .. })
        ));
        assert_eq!(state.set_quantity(&key("a"), -5), Ok(()));
        assert_eq!(state.set_selected(&key("a"), true), Ok(()));
        assert_eq!(state.quantity(&key("a")), -5);
    }

    #[test]
    fn commit_needs_min_and_happens_once() {
        let mut state = state(&[], 1, 3);
        assert_eq!(
            state.commit(timestamp_at(2)),
            Err(SelectionError::TooFew { count: 0, min: 1 })
        );

        state.set_selected(&key("c"), true).unwrap();
        state.set_selected(&key("a"), true).unwrap();
        assert_eq!(state.commit(timestamp_at(3)), Ok(()));
        let committed = state.committed().unwrap();
        assert_eq!(committed.items, vec![(key("a"), 1), (key("c"), 1)]);
        assert_eq!(committed.committed_at, timestamp_at(3));

        assert_eq!(
            state.commit(timestamp_at(4)),
            Err(SelectionError::AlreadyCommitted)
        );
        assert_eq!(
            state.set_selected(&key("b"), true),
            Err(SelectionError::AlreadyCommitted)
        );
        // Even one already selected: the selection cannot change.
        assert_eq!(
            state.set_selected(&key("a"), true),
            Err(SelectionError::AlreadyCommitted)
        );
        assert_eq!(state.committed().unwrap().keys().count(), 2);
    }

    #[test]
    fn nothing_selected_commits_with_min_0() {
        let mut state = state(&[], 0, 3);
        assert_eq!(state.commit(timestamp_at(2)), Ok(()));
        assert!(state.committed().unwrap().items.is_empty());
    }
}
