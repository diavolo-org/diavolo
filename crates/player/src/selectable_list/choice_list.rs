use diavolo::ChoiceItem as ViewItem;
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
            .map(|item| ChoiceItem::new(item.key().clone(), item.text().to_owned()))
            .collect::<Vec<_>>();

        Self { items }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChoiceItem {
    pub key: ItemKey,
    text: String,
}

impl ChoiceItem {
    fn new(key: ItemKey, text: String) -> Self {
        Self { key, text }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}
