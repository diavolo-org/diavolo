//! The items of a choice when it is reached: those written in the file, or those a JavaScript
//! expression gives.

use super::RunError;
use crate::boa_ctx::{BoaCtx, EvaluatedChoiceItem as Item, GivenItem};
use dialogue::{Choice, ChoiceTexts, ItemKey, Items, JsExpression};

/// The items of `choice` that are shown, every expression evaluated now: at least one that can be
/// selected.
pub(super) fn eval_choice_items(ctx: &mut BoaCtx, choice: &Choice) -> Result<Vec<Item>, RunError> {
    let items = match &choice.items {
        Items::Fixed(texts) => eval_fixed_choice_items(ctx, choice, texts)?,
        Items::Expression(source) => eval_given_choice_items(ctx, choice, source)?,
    };
    if !items.iter().any(|item| item.enabled) {
        return Err(RunError::InvalidValue(format!(
            "choice has no item that can be selected: {} shown, none enabled",
            items.len()
        )));
    }
    Ok(items)
}

/// The items written in the file that their conditions in `options.items` show. An item that is
/// not shown has nothing else evaluated, so that its `if` can guard its text.
fn eval_fixed_choice_items(
    ctx: &mut BoaCtx,
    choice: &Choice,
    texts: &ChoiceTexts,
) -> Result<Vec<Item>, RunError> {
    let mut items = Vec::with_capacity(texts.len());
    for (key, texts) in texts.iter() {
        let conditions = choice.item_options(key);
        let mut eval = |condition: Option<&JsExpression>, name: &str| match condition {
            Some(condition) => eval_condition(ctx, condition, key, name),
            None => Ok(true),
        };
        if !eval(conditions.and_then(|c| c.r#if.as_ref()), "if")? {
            continue;
        }
        let enabled = eval(conditions.and_then(|c| c.enabled.as_ref()), "enabled")?;
        items.push(Item {
            key: key.clone(),
            texts: ctx.eval_markups(texts)?,
            enabled,
            calls: true,
        });
    }
    Ok(items)
}

/// The value of the condition `name` of the item `key`, which must be a boolean.
fn eval_condition(
    ctx: &mut BoaCtx,
    condition: &JsExpression,
    key: &ItemKey,
    name: &str,
) -> Result<bool, RunError> {
    ctx.eval_boolean(condition)?.map_err(|given| {
        RunError::InvalidValue(format!(
            "choice items.{key}.{name} must evaluate to a boolean, but '{condition}' evaluated to {given}"
        ))
    })
}

/// The items `source` gives `choice`: at least one, and its `options.default` among them, as one
/// that can be selected.
fn eval_given_choice_items(
    ctx: &mut BoaCtx,
    choice: &Choice,
    source: &JsExpression,
) -> Result<Vec<Item>, RunError> {
    let has_call = choice.options.as_ref().is_some_and(|o| o.call.is_some());
    let others: &[&str] = if has_call {
        &["enabled", "call"]
    } else {
        &["enabled"]
    };
    let items = ctx
        .eval_items(source, others)?
        .and_then(read_choice_items)
        .map_err(|error| {
            RunError::InvalidValue(format!("choice items from '{source}': {error}"))
        })?;
    if items.is_empty() {
        return Err(RunError::InvalidValue(format!(
            "choice items from '{source}': it gave none, but a choice needs at least one"
        )));
    }
    let default = choice.options.as_ref().and_then(|o| o.default.as_ref());
    if let Some(default) = default {
        match items.iter().find(|item| item.key == *default) {
            None => {
                return Err(RunError::InvalidValue(format!(
                    "choice items from '{source}' have no '{default}', which options.default names"
                )));
            }
            Some(item) if !item.enabled => {
                return Err(RunError::InvalidValue(format!(
                    "choice items from '{source}' have '{default}' not enabled, which options.default names"
                )));
            }
            Some(_) => {}
        }
    }
    Ok(items)
}

/// The flags of the `items` an expression gave a choice.
fn read_choice_items(items: Vec<GivenItem>) -> Result<Vec<Item>, String> {
    items
        .into_iter()
        .map(|item| {
            let enabled = read_flag(&item, "enabled")?;
            let calls = read_flag(&item, "call")?;
            Ok(Item {
                key: item.key,
                texts: item.text,
                enabled,
                calls,
            })
        })
        .collect()
}

/// The boolean property `name` of `item`, `true` if it has none.
fn read_flag(item: &GivenItem, name: &str) -> Result<bool, String> {
    let Some(value) = item.get(name)? else {
        return Ok(true);
    };
    value.as_bool().ok_or_else(|| {
        format!(
            "{} {name} must be a boolean, but it is {value}",
            item.place()
        )
    })
}
