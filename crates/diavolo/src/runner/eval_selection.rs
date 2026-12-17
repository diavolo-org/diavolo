//! Evaluating a selection line when it is reached: its items, the range of each, what each
//! starts with, and the range of the total.

use crate::boa_ctx::{BoaCtx, EvaluatedChoiceTexts, EvaluatedTexts};
use crate::line_state::TotalRange;
use crate::line_state::selection::SelectionBounds;
use boa_engine::object::builtins::JsArray;
use boa_engine::{JsObject, JsString, JsValue};
use dialogue::{
    ChoiceKey, ChoiceTexts, JsExpression, LangMap, MAX_QUANTITY, QuantityBound, QuantityRange,
    Selection, SelectionItems,
};
use language_tags::LanguageTag;
use std::collections::HashMap;
use std::error::Error;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The items of `selection` and what its visit starts with, every expression evaluated now: the
/// items' if they come from one, then the line's `quantity.min` and `max`, each item's own
/// bounds, and the total's.
pub(super) fn eval_selection(
    ctx: &mut BoaCtx,
    selection: &Selection,
) -> Result<(EvaluatedChoiceTexts, SelectionBounds)> {
    let (texts, ranges, initial) = match &selection.items {
        SelectionItems::Fixed(texts) => {
            let evaluated = ctx.eval_choice_texts(texts)?;
            let ranges = eval_fixed_ranges(ctx, selection, texts)?;
            let initial = (selection.initial().into_iter())
                .map(|(key, n)| (key.clone(), n))
                .collect();
            (evaluated, ranges, initial)
        }
        SelectionItems::Expression(source) => eval_items(ctx, selection, source)?,
    };
    let bounds = SelectionBounds {
        initial,
        min: selection.min(),
        max: selection.max().unwrap_or(ranges.len()),
        ranges,
        total: eval_total_range(ctx, selection)?,
    };
    Ok((texts, bounds))
}

/// The line's own range: `quantity.min` and `max` evaluated, 0 to 1 without `quantity`.
fn eval_line_range(ctx: &mut BoaCtx, selection: &Selection) -> Result<QuantityRange> {
    let Some(quantity) = selection.quantity() else {
        return Ok(QuantityRange::SELECTED_OR_NOT);
    };
    let line = quantity.line_bounds();
    Ok(QuantityRange {
        min: eval_quantity_bound(ctx, &line.min, Bound::Min, "quantity.min")?,
        max: eval_quantity_bound(ctx, &line.max, Bound::Max, "quantity.max")?,
    })
}

/// The range of each item written in the file, in their order: the line's, or the item's own
/// from `quantity.items`, each bound evaluated once.
fn eval_fixed_ranges(
    ctx: &mut BoaCtx,
    selection: &Selection,
    texts: &ChoiceTexts,
) -> Result<Vec<QuantityRange>> {
    let line = eval_line_range(ctx, selection)?;
    let Some(quantity) = selection.quantity() else {
        return Ok(vec![line; texts.len()]);
    };
    let mut ranges = Vec::with_capacity(texts.len());
    for key in texts.keys() {
        let item = quantity.item(key);
        let min = match item.and_then(|item| item.min.as_ref()) {
            Some(bound) => {
                let place = format!("quantity.items.{key}.min");
                eval_quantity_bound(ctx, bound, Bound::Min, &place)?
            }
            None => line.min,
        };
        let max = match item.and_then(|item| item.max.as_ref()) {
            Some(bound) => {
                let place = format!("quantity.items.{key}.max");
                eval_quantity_bound(ctx, bound, Bound::Max, &place)?
            }
            None => line.max,
        };
        ranges.push(QuantityRange { min, max });
    }
    Ok(ranges)
}

/// One item an expression gave.
struct Item {
    key: ChoiceKey,
    text: EvaluatedTexts,
    range: QuantityRange,
    initial: i64,
}

/// The items `source` gives, with their ranges and the quantities they start with, checked as
/// the dialogue's own items are checked when it is read.
fn eval_items(
    ctx: &mut BoaCtx,
    selection: &Selection,
    source: &JsExpression,
) -> Result<(
    EvaluatedChoiceTexts,
    Vec<QuantityRange>,
    Vec<(ChoiceKey, i64)>,
)> {
    let value = ctx.eval_expression(source)?;
    let line = eval_line_range(ctx, selection)?;
    let items = read_items(ctx, &value, selection.has_quantity(), line)
        .map_err(|error| format!("selection items from '{source}': {error}"))?;

    let count = items.len();
    if selection.min() > count {
        return Err(format!(
            "selection min {} is above the {count} items '{source}' gave, so it could never be committed",
            selection.min()
        )
        .into());
    }
    let selected = items.iter().filter(|item| item.initial != 0).count();
    if let Some(max) = selection.max()
        && selected > max
    {
        return Err(format!(
            "selection items from '{source}' start with {selected} selected, but max is {max}"
        )
        .into());
    }

    let mut texts = Vec::with_capacity(count);
    let mut ranges = Vec::with_capacity(count);
    let mut initial = Vec::new();
    for item in items {
        if item.initial != 0 {
            initial.push((item.key.clone(), item.initial));
        }
        ranges.push(item.range);
        texts.push((item.key, item.text));
    }
    Ok((EvaluatedChoiceTexts::new(texts), ranges, initial))
}

/// The properties an item may have.
const ITEM_PROPERTIES: [&str; 5] = ["key", "text", "min", "max", "initial"];

/// Reads `value` as an array of items, with `line` the range of an item that gives none.
fn read_items(
    ctx: &mut BoaCtx,
    value: &JsValue,
    has_quantity: bool,
    line: QuantityRange,
) -> std::result::Result<Vec<Item>, String> {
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

    let mut items: Vec<Item> = Vec::new();
    let mut first_index: HashMap<ChoiceKey, u64> = HashMap::new();
    for index in 0..length {
        let value = array.get(index, ctx).map_err(|error| error.to_string())?;
        let item = read_item(ctx, &value, has_quantity, line)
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
    has_quantity: bool,
    line: QuantityRange,
) -> std::result::Result<Item, String> {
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
        if !ITEM_PROPERTIES.contains(&name.as_str()) {
            return Err(format!(
                "has '{name}', which is not one of {}",
                ITEM_PROPERTIES.join(", ")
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
    let key: ChoiceKey = key
        .parse()
        .map_err(|error| format!("key '{key}' is not a valid key: {error}"))?;
    let place = format!("'{key}'");

    let text = get("text")?;
    let min = get("min")?;
    let max = get("max")?;
    let initial = get("initial")?;
    let text = read_text(ctx, &text).map_err(|error| format!("{place} {error}"))?;

    let bound = |value: &JsValue, side: Bound, name: &str, line: i64| {
        if value.is_undefined() {
            return Ok(line);
        }
        if !has_quantity {
            return Err(format!("{place} has {name}, which needs options.quantity"));
        }
        quantity_on(value, side).map_err(|rule| {
            format!(
                "{place} {name} must be an integer {rule}, but it is {}",
                value.display()
            )
        })
    };
    let range = QuantityRange {
        min: bound(&min, Bound::Min, "min", line.min)?,
        max: bound(&max, Bound::Max, "max", line.max)?,
    };
    let initial = match initial.as_boolean() {
        _ if initial.is_undefined() => 0,
        Some(selected) => i64::from(selected),
        None => quantity_on(&initial, Bound::Any).map_err(|rule| {
            format!(
                "{place} initial must be a boolean or an integer {rule}, but it is {}",
                initial.display()
            )
        })?,
    };
    Ok(Item {
        key,
        text,
        range,
        initial,
    })
}

/// An item's text: a string, or an object of language tag to string.
fn read_text(ctx: &mut BoaCtx, value: &JsValue) -> std::result::Result<EvaluatedTexts, String> {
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
fn own_keys(ctx: &mut BoaCtx, object: &JsObject) -> std::result::Result<Vec<String>, String> {
    let keys = object
        .own_property_keys(ctx)
        .map_err(|error| error.to_string())?;
    Ok(keys.iter().map(ToString::to_string).collect())
}

/// The range of the sum of `selection`'s quantities, its expressions evaluated now.
fn eval_total_range(ctx: &mut BoaCtx, selection: &Selection) -> Result<TotalRange> {
    let Some(total) = selection.quantity().and_then(|q| q.total.as_ref()) else {
        return Ok(TotalRange::UNBOUNDED);
    };
    let mut eval = |bound: Option<&QuantityBound>, place| {
        bound
            .map(|bound| eval_quantity_bound(ctx, bound, Bound::Any, place))
            .transpose()
    };
    let min = eval(total.min.as_ref(), "quantity.total.min")?;
    let max = eval(total.max.as_ref(), "quantity.total.max")?;
    if let (Some(min), Some(max)) = (min, max)
        && min > max
    {
        return Err(format!(
            "selection quantity.total.min ({min}) must not be above quantity.total.max ({max})"
        )
        .into());
    }
    Ok(TotalRange { min, max })
}

/// Which side of 0 a quantity may be on: an item's `min` must not be above 0, nor its `max`
/// below it, so that 0 is always in its range. The total's ends, and a quantity an item
/// starts with, may be anywhere.
#[derive(Clone, Copy)]
enum Bound {
    Min,
    Max,
    Any,
}

/// The quantity `value` is, if it is an integer within ±[`MAX_QUANTITY`] on the side of 0
/// `side` allows; else the rule it breaks, as in "from 0 to 9007199254740991".
fn quantity_on(value: &JsValue, side: Bound) -> std::result::Result<i64, &'static str> {
    let quantity = value
        .as_number()
        .filter(|n| n.fract() == 0.0 && n.abs() <= MAX_QUANTITY as f64)
        .map(|n| n as i64);
    let (allowed, rule) = match side {
        Bound::Min => (
            quantity.is_some_and(|n| n <= 0),
            "from -9007199254740991 to 0",
        ),
        Bound::Max => (
            quantity.is_some_and(|n| n >= 0),
            "from 0 to 9007199254740991",
        ),
        Bound::Any => (
            quantity.is_some(),
            "from -9007199254740991 to 9007199254740991",
        ),
    };
    match quantity {
        Some(n) if allowed => Ok(n),
        _ => Err(rule),
    }
}

/// The value of a quantity bound, evaluating it if it is an expression. `place` names it in
/// an error, as in `quantity.items.potion.min`.
///
/// A bound written as a number was checked when the dialogue was read; an expression is
/// checked here, as an `exit` expression is: its value must be an integer within
/// ±[`MAX_QUANTITY`], on the side of 0 its end allows.
fn eval_quantity_bound(
    ctx: &mut BoaCtx,
    bound: &QuantityBound,
    side: Bound,
    place: &str,
) -> Result<i64> {
    let source = match bound {
        QuantityBound::Value(value) => return Ok(*value),
        QuantityBound::Expression(source) => source,
    };
    let value = ctx.eval_expression(source)?;
    quantity_on(&value, side).map_err(|rule| {
        format!(
            "selection {place} must be an integer {rule}, but '{source}' evaluated to {}",
            value.display()
        )
        .into()
    })
}
