//! Reading the items an expression gives a choice or a selection.

use super::{EvaluatedTexts, PlainValue};
use dialogue::{ItemKey, LangMap};

use boa_engine::object::builtins::JsArray;
use boa_engine::{Context, JsObject, JsString, JsValue};
use language_tags::LanguageTag;
use std::collections::HashMap;

/// One item an expression gave: its key and text, and the other properties its line reads.
pub(crate) struct GivenItem {
    /// Its index in the array.
    index: u64,
    pub(crate) key: ItemKey,
    pub(crate) text: EvaluatedTexts,
    /// By name, `None` where it has none, or the error its getter threw: the line reports it when
    /// it comes to the property.
    others: Vec<(&'static str, Result<Option<PlainValue>, String>)>,
}

impl GivenItem {
    /// How an error about it starts, as in `item [2] 'potion'`.
    pub(crate) fn place(&self) -> String {
        format!("item [{}] '{}'", self.index, self.key)
    }

    /// Its property `name`: `None` if it has none, or if its line does not read it.
    pub(crate) fn get(&self, name: &str) -> Result<Option<&PlainValue>, String> {
        match self.others.iter().find(|(other, _)| *other == name) {
            Some((_, value)) => value.as_ref().map(Option::as_ref).map_err(Clone::clone),
            None => Ok(None),
        }
    }
}

/// Reads `value` as an array of items: objects with a `key` and a `text`, and of the other
/// properties only `others`. The keys must be unique.
pub(super) fn read_items(
    context: &mut Context,
    value: &JsValue,
    others: &'static [&'static str],
) -> Result<Vec<GivenItem>, String> {
    let array = value
        .as_object()
        .filter(|object| object.is_array())
        .ok_or_else(|| {
            format!(
                "it must give an array of items, but it gave {}",
                value.display()
            )
        })?;
    let array = JsArray::from_object(array.clone()).map_err(|error| error.to_string())?;
    let length = array.length(context).map_err(|error| error.to_string())?;
    let properties: Vec<&str> = ["key", "text"]
        .into_iter()
        .chain(others.iter().copied())
        .collect();

    let mut items = Vec::new();
    let mut first_index: HashMap<ItemKey, u64> = HashMap::new();
    for index in 0..length {
        let value = array
            .get(index, context)
            .map_err(|error| error.to_string())?;
        let item = read_item(context, &value, &properties)
            .map_err(|error| format!("item [{index}] {error}"))?;
        let key = &item.0;
        if let Some(first) = first_index.insert(key.clone(), index) {
            return Err(format!(
                "items must have unique keys, but '{key}' is at both [{first}] and [{index}]"
            ));
        }
        items.push(item);
    }

    // Read once every item has a key and a text.
    let items = items.into_iter().zip(0..);
    Ok(items
        .map(|((key, text, object), index)| GivenItem {
            index,
            key,
            text,
            others: others
                .iter()
                .map(|name| (*name, read_other(context, &object, name)))
                .collect(),
        })
        .collect())
}

/// The property `name` of an item, `None` if it has none.
fn read_other(
    context: &mut Context,
    object: &JsObject,
    name: &str,
) -> Result<Option<PlainValue>, String> {
    let value = object
        .get(JsString::from(name), context)
        .map_err(|error| error.to_string())?;
    Ok((!value.is_undefined()).then(|| PlainValue::new(&value)))
}

/// An item's key, its text, and its object, for the other properties. Its properties are only
/// `properties`.
fn read_item(
    context: &mut Context,
    value: &JsValue,
    properties: &[&str],
) -> Result<(ItemKey, EvaluatedTexts, JsObject), String> {
    let object = value
        .as_object()
        .filter(|object| !object.is_array() && !object.is_callable())
        .ok_or_else(|| {
            format!(
                "must be an object with a key and a text, but it is {}",
                value.display()
            )
        })?;
    for name in own_keys(context, &object)? {
        if !properties.contains(&name.as_str()) {
            return Err(format!(
                "has '{name}', which is not one of {}",
                properties.join(", ")
            ));
        }
    }
    let mut get = |name: &str| {
        object
            .get(JsString::from(name), context)
            .map_err(|error| error.to_string())
    };

    let key_value = get("key")?;
    let key = key_value
        .as_string()
        .ok_or_else(|| format!("key must be a string, but it is {}", key_value.display()))?
        .to_std_string_escaped();
    let key: ItemKey = key
        .parse()
        .map_err(|error| format!("key '{key}' is not a valid key: {error}"))?;

    let text = get("text")?;
    let text = read_text(context, &text).map_err(|error| format!("'{key}' {error}"))?;
    Ok((key, text, object))
}

/// An item's text: a string, or an object of language tag to string.
fn read_text(context: &mut Context, value: &JsValue) -> Result<EvaluatedTexts, String> {
    if let Some(text) = value.as_string() {
        return Ok(EvaluatedTexts::Universal(
            text.to_std_string_escaped().into(),
        ));
    }
    let wrong = || {
        format!(
            "text must be a string, or an object of language tag to string, but it is {}",
            value.display()
        )
    };
    let object = value
        .as_object()
        .filter(|object| !object.is_array() && !object.is_callable())
        .ok_or_else(wrong)?;
    let mut texts = Vec::new();
    for name in own_keys(context, &object)? {
        let language = LanguageTag::parse(&name)
            .map_err(|error| format!("text has '{name}', which is not a language tag: {error}"))?;
        let text = object
            .get(JsString::from(name.as_str()), context)
            .map_err(|error| error.to_string())?;
        let text = text.as_string().ok_or_else(|| {
            format!(
                "text in '{name}' must be a string, but it is {}",
                text.display()
            )
        })?;
        texts.push((language, text.to_std_string_escaped().into()));
    }
    LangMap::new(texts)
        .map(EvaluatedTexts::Multilingual)
        .map_err(|error| format!("text: {error}"))
}

/// The names of `object`'s own properties.
fn own_keys(context: &mut Context, object: &JsObject) -> Result<Vec<String>, String> {
    let keys = object
        .own_property_keys(context)
        .map_err(|error| error.to_string())?;
    Ok(keys.iter().map(ToString::to_string).collect())
}
