use diavolo::ChoiceItem as ViewItem;
use diavolo::MarkedText;
use diavolo::dialogue::ItemKey;

#[derive(Debug, Clone, PartialEq)]
pub struct ChoiceList {
    pub items: Vec<ChoiceItem>,
}

impl ChoiceList {
    pub fn selected_key(&self, idx: usize) -> &ItemKey {
        self.items
            .get(idx)
            .map(|item| &item.key)
            .expect("There should be a selected choice")
    }
}

impl<'a> FromIterator<&'a ViewItem> for ChoiceList {
    fn from_iter<T: IntoIterator<Item = &'a ViewItem>>(iter: T) -> Self {
        let items = iter
            .into_iter()
            .map(|item| ChoiceItem {
                key: item.key().clone(),
                text: item.marked_text().clone(),
                enabled: item.is_enabled(),
            })
            .collect::<Vec<_>>();

        Self { items }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChoiceItem {
    pub key: ItemKey,
    text: MarkedText,
    enabled: bool,
}

impl ChoiceItem {
    pub fn text(&self) -> &str {
        self.text.text()
    }

    /// The item's text with what its tags say about its parts.
    pub fn marked_text(&self) -> &MarkedText {
        &self.text
    }

    /// Whether it can be selected. One that cannot is there to be shown as such, e.g. grayed out.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
}
