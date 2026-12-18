//! Reading the items a JavaScript expression gives a choice or a selection, and a choice's.

use super::RunError;
use crate::boa_ctx::{BoaCtx, EvaluatedChoiceTexts, EvaluatedTexts};
use boa_engine::object::builtins::JsArray;
use boa_engine::{JsObject, JsString, JsValue};
use dialogue::{Choice, ItemKey, JsExpression, LangMap};
use language_tags::LanguageTag;
use std::collections::HashMap;

/// One item an expression gave: its key and text, and its object, for the other properties
/// its line reads.
pub(super) struct ItemObject {
    /// Its index in the array.
    pub(super) index: u64,
    pub(super) key: ItemKey,
    pub(super) text: EvaluatedTexts,
    pub(super) object: JsObject,
}

impl ItemObject {
    /// How an error about it starts, as in `item [2] 'potion'`.
    pub(super) fn place(&self) -> String {
        format!("item [{}] '{}'", self.index, self.key)
    }

    /// Its property `name`: `undefined` if it has none.
    pub(super) fn get(&self, ctx: &mut BoaCtx, name: &str) -> Result<JsValue, String> {
        (self.object)
            .get(JsString::from(name), ctx)
            .map_err(|error| error.to_string())
    }
}

/// Reads `value` as an array of items: objects with a `key` and a `text`, and of the other
/// properties only `others`. The keys must be unique.
pub(super) fn read_items(
    ctx: &mut BoaCtx,
    value: &JsValue,
    others: &[&str],
) -> Result<Vec<ItemObject>, String> {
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
    let length = array.length(ctx).map_err(|error| error.to_string())?;
    let properties: Vec<&str> = ["key", "text"]
        .into_iter()
        .chain(others.iter().copied())
        .collect();

    let mut items: Vec<ItemObject> = Vec::new();
    let mut first_index: HashMap<ItemKey, u64> = HashMap::new();
    for index in 0..length {
        let value = array.get(index, ctx).map_err(|error| error.to_string())?;
        let item = read_item(ctx, &value, index, &properties)
            .map_err(|error| format!("item [{index}] {error}"))?;
        if let Some(first) = first_index.insert(item.key.clone(), index) {
            return Err(format!(
                "items must have unique keys, but '{}' is at both [{first}] and [{index}]",
                item.key
            ));
        }
        items.push(item);
    }
    Ok(items)
}

fn read_item(
    ctx: &mut BoaCtx,
    value: &JsValue,
    index: u64,
    properties: &[&str],
) -> Result<ItemObject, String> {
    let object = value
        .as_object()
        .filter(|object| !object.is_array() && !object.is_callable())
        .ok_or_else(|| {
            format!(
                "must be an object with a key and a text, but it is {}",
                value.display()
            )
        })?;
    for name in own_keys(ctx, &object)? {
        if !properties.contains(&name.as_str()) {
            return Err(format!(
                "has '{name}', which is not one of {}",
                properties.join(", ")
            ));
        }
    }
    let mut get = |name: &str| {
        object
            .get(JsString::from(name), ctx)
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
    let text = read_text(ctx, &text).map_err(|error| format!("'{key}' {error}"))?;
    Ok(ItemObject {
        index,
        key,
        text,
        object,
    })
}

/// An item's text: a string, or an object of language tag to string.
fn read_text(ctx: &mut BoaCtx, value: &JsValue) -> Result<EvaluatedTexts, String> {
    if let Some(text) = value.as_string() {
        return Ok(EvaluatedTexts::Universal(text.to_std_string_escaped()));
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
    for name in own_keys(ctx, &object)? {
        let language = LanguageTag::parse(&name)
            .map_err(|error| format!("text has '{name}', which is not a language tag: {error}"))?;
        let text = object
            .get(JsString::from(name.as_str()), ctx)
            .map_err(|error| error.to_string())?;
        let text = text.as_string().ok_or_else(|| {
            format!(
                "text in '{name}' must be a string, but it is {}",
                text.display()
            )
        })?;
        texts.push((language, text.to_std_string_escaped()));
    }
    LangMap::new(texts)
        .map(EvaluatedTexts::Multilingual)
        .map_err(|error| format!("text: {error}"))
}

/// The names of `object`'s own properties.
fn own_keys(ctx: &mut BoaCtx, object: &JsObject) -> Result<Vec<String>, String> {
    let keys = object
        .own_property_keys(ctx)
        .map_err(|error| error.to_string())?;
    Ok(keys.iter().map(ToString::to_string).collect())
}

/// The items `source` gives `choice`: at least one, and its `options.default` among them.
pub(super) fn eval_choice_items(
    ctx: &mut BoaCtx,
    choice: &Choice,
    source: &JsExpression,
) -> Result<EvaluatedChoiceTexts, RunError> {
    let value = ctx.eval_expression(source)?;
    let items = read_items(ctx, &value, &[]).map_err(|error| {
        RunError::InvalidValue(format!("choice items from '{source}': {error}"))
    })?;
    if items.is_empty() {
        return Err(RunError::InvalidValue(format!(
            "choice items from '{source}': it gave none, but a choice needs at least one"
        )));
    }
    let default = choice.options.as_ref().and_then(|o| o.default.as_ref());
    if let Some(default) = default
        && !items.iter().any(|item| item.key == *default)
    {
        return Err(RunError::InvalidValue(format!(
            "choice items from '{source}' have no '{default}', which options.default names"
        )));
    }
    let texts = items
        .into_iter()
        .map(|item| (item.key, item.text))
        .collect();
    Ok(EvaluatedChoiceTexts::new(texts))
}
