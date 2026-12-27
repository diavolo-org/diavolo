mod choice_list;
mod confirm_list;
mod selection_list;

pub use choice_list::{ChoiceItem, ChoiceList};
pub use confirm_list::ConfirmList;
pub use selection_list::{SelectionItem, SelectionList};

use diavolo::dialogue::ItemKey;
use diavolo::{MarkedText, Selectable};

#[derive(Debug, Clone, PartialEq)]
pub struct SelectableList {
    pub r#type: ListType,
    pub state: ListState,
}

impl SelectableList {
    /// A list with the cursor on its first enabled item, or on none if it has none (a selection
    /// whose items an expression gave, and it gave none).
    pub fn new(r#type: ListType) -> Self {
        let mut list = Self {
            r#type,
            state: ListState::default(),
        };
        list.state.select(list.enabled_from(0));
        list
    }

    /// Number of items, those that cannot be selected included.
    pub fn len(&self) -> usize {
        match &self.r#type {
            ListType::Confirm(_) => 2,
            ListType::Choice(choice_list) => choice_list.items.len(),
            ListType::Selection(selection_list) => selection_list.items.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Display texts of the items, in order.
    pub fn texts(&self) -> Vec<&str> {
        let texts = self.marked_texts();
        texts.into_iter().map(MarkedText::text).collect()
    }

    /// Display texts of the items, in order, with what their tags say about their parts.
    pub fn marked_texts(&self) -> Vec<&MarkedText> {
        match &self.r#type {
            ListType::Confirm(confirm_list) => vec![&confirm_list.yes, &confirm_list.no],
            ListType::Choice(choice_list) => choice_list
                .items
                .iter()
                .map(ChoiceItem::marked_text)
                .collect(),
            ListType::Selection(selection_list) => selection_list
                .items
                .iter()
                .map(SelectionItem::marked_text)
                .collect(),
        }
    }

    /// Whether the item at `index` can be selected: `false` for an item of a choice that is shown
    /// but not enabled, e.g. to gray it out, and where there is no item. The cursor passes over
    /// such items.
    pub fn is_enabled(&self, index: usize) -> bool {
        match &self.r#type {
            ListType::Choice(choice_list) => {
                (choice_list.items.get(index)).is_some_and(ChoiceItem::is_enabled)
            }
            ListType::Confirm(_) | ListType::Selection(_) => index < self.len(),
        }
    }

    /// The first enabled item at `index` or after it.
    fn enabled_from(&self, index: usize) -> Option<usize> {
        (index..self.len()).find(|&index| self.is_enabled(index))
    }

    /// Moves the cursor to the item `key` of a choice, if it is there and enabled.
    pub(crate) fn move_to_key(&mut self, key: &ItemKey) {
        if let ListType::Choice(choice_list) = &self.r#type
            && let Some(index) = choice_list.items.iter().position(|item| item.key == *key)
            && self.is_enabled(index)
        {
            self.state.select(Some(index));
        }
    }

    /// The last enabled item before `index`.
    fn enabled_before(&self, index: usize) -> Option<usize> {
        (0..index.min(self.len())).rfind(|&index| self.is_enabled(index))
    }

    /// Whether `other` is the same list, so that the cursor can stay where it is: the same
    /// confirm or choice, or a selection of the same items, whatever their quantities.
    pub(crate) fn is_same_list(&self, other: &Self) -> bool {
        match (&self.r#type, &other.r#type) {
            (ListType::Selection(a), ListType::Selection(b)) => a.has_same_items(b),
            (a, b) => a == b,
        }
    }

    pub fn selected(&self) -> Option<usize> {
        self.state.selected()
    }

    /// Moves the selection down to the next enabled item, staying where it is after the last.
    pub fn select_next(&mut self) {
        let from = self.selected().map_or(0, |index| index.saturating_add(1));
        if let Some(next) = self.enabled_from(from) {
            self.state.select(Some(next));
        }
    }

    /// Moves the selection up to the previous enabled item, staying where it is before the first.
    pub fn select_previous(&mut self) {
        let before = self.selected().unwrap_or(usize::MAX);
        if let Some(previous) = self.enabled_before(before) {
            self.state.select(Some(previous));
        }
    }

    /// Moves the selection to `index`. Returns `false`, changing nothing, if there is no
    /// item at `index`, or it is not enabled.
    pub fn select(&mut self, index: usize) -> bool {
        let enabled = self.is_enabled(index);
        if enabled {
            self.state.select(Some(index));
        }
        enabled
    }
}

impl From<Selectable<'_>> for SelectableList {
    fn from(value: Selectable<'_>) -> Self {
        match value {
            Selectable::Confirm(confirm) => {
                let confirm_list = confirm
                    .map(|responses| ConfirmList {
                        yes: responses.yes_marked_text().clone(),
                        no: responses.no_marked_text().clone(),
                    })
                    .unwrap_or_default();
                Self::new(ListType::Confirm(confirm_list))
            }
            Selectable::Choice(items) => Self::new(ListType::Choice(items.iter().collect())),
            Selectable::Selection(items) => Self::new(ListType::Selection(items.iter().collect())),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ListType {
    Confirm(ConfirmList),
    Choice(ChoiceList),
    /// A selection's items: [`Input::Confirm`](crate::Input::Confirm) toggles the one under the
    /// cursor, [`Input::Increase`](crate::Input::Increase) and
    /// [`Input::Decrease`](crate::Input::Decrease) change its quantity, and
    /// [`Input::Commit`](crate::Input::Commit) commits.
    Selection(SelectionList),
}

/// This struct is partially ported from [`ratatui::widgets::ListState`](https://docs.rs/ratatui/0.29.0/src/ratatui/widgets/list/state.rs.html#47-50)
#[derive(Debug, Default, Clone, Eq, PartialEq, Hash)]
pub struct ListState {
    pub(crate) offset: usize,
    pub(crate) selected: Option<usize>,
}

impl ListState {
    pub const fn with_selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    pub const fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        if index.is_none() {
            self.offset = 0;
        }
    }

    pub fn select_next(&mut self) {
        let next = self.selected.map_or(0, |i| i.saturating_add(1));
        self.select(Some(next));
    }

    pub fn select_previous(&mut self) {
        let previous = self.selected.map_or(usize::MAX, |i| i.saturating_sub(1));
        self.select(Some(previous));
    }
}
