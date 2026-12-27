use diavolo::MarkedText;
use diavolo::SelectionItem as ViewItem;
use diavolo::dialogue::ItemKey;

/// The items of a selection, as presented: each with its quantity now and its range.
///
/// Rebuilt whenever a quantity changes; the cursor, kept by the [`SelectableList`], stays on
/// the same item.
///
/// [`SelectableList`]: super::SelectableList
#[derive(Debug, Clone, PartialEq)]
pub struct SelectionList {
    pub items: Vec<SelectionItem>,
}

impl SelectionList {
    pub fn item(&self, idx: usize) -> Option<&SelectionItem> {
        self.items.get(idx)
    }

    /// Whether `other` lists the same items, whatever their quantities.
    pub(crate) fn has_same_items(&self, other: &Self) -> bool {
        self.items.len() == other.items.len()
            && self
                .items
                .iter()
                .zip(&other.items)
                .all(|(a, b)| a.key == b.key && a.text == b.text)
    }
}

impl<'a> FromIterator<&'a ViewItem> for SelectionList {
    fn from_iter<T: IntoIterator<Item = &'a ViewItem>>(iter: T) -> Self {
        let items = iter
            .into_iter()
            .map(|item| SelectionItem {
                key: item.key().clone(),
                text: item.marked_text().clone(),
                quantity: item.quantity(),
                min_quantity: item.range().min,
                max_quantity: item.range().max,
            })
            .collect();
        Self { items }
    }
}

/// One item of a [`SelectionList`]. Its quantity is 0 when it is not selected; without
/// `options.quantity` its range is 0 to 1.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectionItem {
    pub key: ItemKey,
    text: MarkedText,
    quantity: i64,
    min_quantity: i64,
    max_quantity: i64,
}

impl SelectionItem {
    pub fn text(&self) -> &str {
        self.text.text()
    }

    /// The item's text with what its tags say about its parts.
    pub fn marked_text(&self) -> &MarkedText {
        &self.text
    }

    pub fn quantity(&self) -> i64 {
        self.quantity
    }

    pub fn is_selected(&self) -> bool {
        self.quantity != 0
    }

    pub fn min_quantity(&self) -> i64 {
        self.min_quantity
    }

    pub fn max_quantity(&self) -> i64 {
        self.max_quantity
    }

    /// The quantity [`Input::Confirm`](crate::Input::Confirm) toggles the item to: 0 if it is
    /// selected, else 1, or -1 for an item that can only go below 0 (e.g. only be sold).
    pub fn toggled_quantity(&self) -> i64 {
        match self.quantity {
            0 if self.max_quantity == 0 => -1,
            0 => 1,
            _ => 0,
        }
    }
}
