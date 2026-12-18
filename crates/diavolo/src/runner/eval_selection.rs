//! Evaluating a selection line when it is reached: its items, the range of each, what each
//! starts with, and the range of the total.

use super::RunError;
use super::eval_items;
use crate::boa_ctx::{BoaCtx, EvaluatedChoiceTexts, EvaluatedTexts};
use crate::visit::TotalRange;
use crate::visit::selection::SelectionBounds;
use boa_engine::JsValue;
use dialogue::{
    ChoiceTexts, ItemKey, Items, JsExpression, MAX_QUANTITY, QuantityBound, QuantityRange,
    Selection,
};

type Result<T> = std::result::Result<T, RunError>;

/// A selection's items, the range of each, and the quantities they start with.
type EvaluatedItems = (
    EvaluatedChoiceTexts,
    Vec<QuantityRange>,
    Vec<(ItemKey, i64)>,
);

/// The items of `selection` and what its visit starts with, every expression evaluated now: the
/// items' if they come from one, then the line's `quantity.min` and `max`, each item's own
/// bounds, and the total's.
pub(super) fn eval_selection(
    ctx: &mut BoaCtx,
    selection: &Selection,
) -> Result<(EvaluatedChoiceTexts, SelectionBounds)> {
    let (texts, ranges, initial) = match &selection.items {
        Items::Fixed(texts) => {
            let evaluated = ctx.eval_choice_texts(texts)?;
            let ranges = eval_fixed_ranges(ctx, selection, texts)?;
            let initial = (selection.initial().into_iter())
                .map(|(key, n)| (key.clone(), n))
                .collect();
            (evaluated, ranges, initial)
        }
        Items::Expression(source) => eval_items(ctx, selection, source)?,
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
    key: ItemKey,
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
) -> Result<EvaluatedItems> {
    let value = ctx.eval_expression(source)?;
    let line = eval_line_range(ctx, selection)?;
    let items = read_items(ctx, &value, selection.has_quantity(), line).map_err(|error| {
        RunError::InvalidValue(format!("selection items from '{source}': {error}"))
    })?;

    let count = items.len();
    if selection.min() > count {
        return Err(RunError::InvalidValue(format!(
            "selection min {} is above the {count} items '{source}' gave, so it could never be committed",
            selection.min()
        )));
    }
    let selected = items.iter().filter(|item| item.initial != 0).count();
    if let Some(max) = selection.max()
        && selected > max
    {
        return Err(RunError::InvalidValue(format!(
            "selection items from '{source}' start with {selected} selected, but max is {max}"
        )));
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

/// The properties an item may have besides its key and text.
const ITEM_PROPERTIES: [&str; 3] = ["min", "max", "initial"];

/// Reads `value` as an array of items, with `line` the range of an item that gives none.
fn read_items(
    ctx: &mut BoaCtx,
    value: &JsValue,
    has_quantity: bool,
    line: QuantityRange,
) -> std::result::Result<Vec<Item>, String> {
    let objects = eval_items::read_items(ctx, value, &ITEM_PROPERTIES)?;
    let mut items = Vec::with_capacity(objects.len());
    for object in objects {
        let place = object.place();
        let min = object.get(ctx, "min")?;
        let max = object.get(ctx, "max")?;
        let initial = object.get(ctx, "initial")?;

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
        items.push(Item {
            key: object.key,
            text: object.text,
            range,
            initial,
        });
    }
    Ok(items)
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
        return Err(RunError::InvalidValue(format!(
            "selection quantity.total.min ({min}) must not be above quantity.total.max ({max})"
        )));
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
        RunError::InvalidValue(format!(
            "selection {place} must be an integer {rule}, but '{source}' evaluated to {}",
            value.display()
        ))
    })
}
