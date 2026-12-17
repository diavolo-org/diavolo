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

impl<'a> FromIterator<(&'a ItemKey, &'a str)> for ChoiceList {
    fn from_iter<T: IntoIterator<Item = (&'a ItemKey, &'a str)>>(iter: T) -> Self {
        let items = iter
            .into_iter()
            .map(|(key, text)| ChoiceItem::new(key.clone(), text.to_string()))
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
