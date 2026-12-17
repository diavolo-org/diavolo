use super::super::JsExpression;
use super::{ChoiceKey, ChoiceTexts, Message};
use crate::dialogue::de::strict;

use indexmap::IndexMap;
use serde::de::{self, MapAccess, SeqAccess};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;

/// The largest quantity, and the negation of the smallest: JavaScript's
/// `Number.MAX_SAFE_INTEGER`, so that every quantity is read back exactly in an expression.
pub const MAX_QUANTITY: i64 = (1 << 53) - 1;

/// A selection line: the player gives each of `texts` a quantity, then commits. Without
/// `options.quantity` each quantity is 0 or 1, so an item is just selected or not; with it, a
/// quantity may be any integer in the item's range, negative ones included (e.g. to sell).
/// An item whose quantity is not 0 is selected.
///
/// The committed items become the line's `selected` (their keys, as an array in the order of
/// `texts`) and `quantities` (key to quantity) in the dialogue's JavaScript context.
///
/// ```yaml
/// - selection:
///     potion: { en: Potion }
///     ether: { en: Ether }
///   options:
///     message: { texts: { en: Buy or sell } }
///     quantity:
///       min: -20
///       max: 20
///       items:
///         ether: { min: 0, max: 5 }
///     initial: { potion: 3 }
///     max: 2
/// ```
///
/// Its items are written as a choice's are, or as a JavaScript expression that gives them
/// when the line is reached (see [`SelectionItems`]). It is read and written by
/// [`Line`](crate::Line), which picks the line type by its `selection` key, as for a choice.
#[derive(Debug, PartialEq, Clone)]
pub struct Selection {
    /// The items, written under `selection`.
    pub items: SelectionItems,
    /// The `options` of the line, `None` when it was not written.
    pub options: Option<SelectionOptions>,
}

/// The items of a selection, under its `selection` key.
#[derive(Debug, PartialEq, Clone, Serialize)]
#[serde(untagged)]
pub enum SelectionItems {
    /// Written in the file, as a choice's are (a list or a map): never empty, in the order
    /// they are shown. `options.initial` and `options.quantity.items` name them.
    Fixed(ChoiceTexts),
    /// A string: a JavaScript expression, evaluated each time the line is reached, that gives
    /// an array of items, each an object:
    ///
    /// - `key`: a string, a valid [`ChoiceKey`], unique in the array.
    /// - `text`: a string, or an object of language tag to string.
    /// - `min`, `max` (optional, with `options.quantity` only): the item's range, in place of
    ///   `options.quantity.min` and `max`.
    /// - `initial` (optional): the quantity it starts with; 1 selects it without
    ///   `options.quantity`.
    ///
    /// The items are known only then, so `options.initial` and `options.quantity.items` cannot
    /// be written: each item gives its own.
    Expression(JsExpression),
}

impl SelectionItems {
    /// The items, if written in the file.
    pub fn fixed(&self) -> Option<&ChoiceTexts> {
        match self {
            Self::Fixed(texts) => Some(texts),
            Self::Expression(_) => None,
        }
    }
}

impl From<ChoiceTexts> for SelectionItems {
    fn from(texts: ChoiceTexts) -> Self {
        Self::Fixed(texts)
    }
}

impl<'de> Deserialize<'de> for SelectionItems {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ItemsVisitor;

        impl<'de> de::Visitor<'de> for ItemsVisitor {
            type Value = SelectionItems;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a list or a map of items, or a string of JavaScript that gives them")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                let expression = JsExpression::try_from(v.to_owned()).map_err(E::custom)?;
                Ok(SelectionItems::Expression(expression))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                let texts = ChoiceTexts::deserialize(de::value::SeqAccessDeserializer::new(seq))?;
                Ok(SelectionItems::Fixed(texts))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let texts = ChoiceTexts::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(SelectionItems::Fixed(texts))
            }
        }

        deserializer.deserialize_any(ItemsVisitor)
    }
}

impl Selection {
    /// The message shown with the items, from `options.message`.
    pub fn message(&self) -> Option<&Message> {
        self.options.as_ref().and_then(|opts| opts.message.as_ref())
    }

    /// Whether the items take a quantity (`options.quantity`), rather than only 0 or 1.
    pub fn has_quantity(&self) -> bool {
        self.quantity().is_some()
    }

    /// `options.quantity`, if written.
    pub fn quantity(&self) -> Option<&QuantityOptions> {
        self.options
            .as_ref()
            .and_then(|opts| opts.quantity.as_ref())
    }

    /// The quantity each item starts with that is not 0, from `options.initial`, in the order
    /// written there: 1 for each key of a list.
    pub fn initial(&self) -> Vec<(&ChoiceKey, i64)> {
        match self.options.as_ref().map(|opts| &opts.initial) {
            None => Vec::new(),
            Some(initial) => initial.quantities().filter(|(_, n)| *n != 0).collect(),
        }
    }

    /// The bounds of the quantities `key` may have, as written: 0 to 1 without
    /// `options.quantity`.
    pub fn quantity_bounds(&self, key: &ChoiceKey) -> QuantityBounds {
        self.quantity()
            .map_or(QuantityBounds::SELECTED_OR_NOT, |quantity| {
                quantity.bounds(key)
            })
    }

    /// `options.valid`, the check run when the player commits, if written.
    pub fn valid(&self) -> Option<&JsExpression> {
        self.options.as_ref().and_then(|opts| opts.valid.as_ref())
    }

    /// How many items must be selected to commit, from `options.min`: 0 if not written.
    pub fn min(&self) -> usize {
        self.options.as_ref().and_then(|opts| opts.min).unwrap_or(0)
    }

    /// How many items may be selected at once, from `options.max`. Without it every item may
    /// be: their count when they are written in the file, `None` when an expression gives them
    /// (their count is known only then).
    pub fn max(&self) -> Option<usize> {
        let max = self.options.as_ref().and_then(|opts| opts.max);
        max.or_else(|| self.items.fixed().map(ChoiceTexts::len))
    }
}

/// The quantities an item may have, both ends included. 0, which leaves the item unselected,
/// is always among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QuantityRange {
    pub min: i64,
    pub max: i64,
}

impl QuantityRange {
    /// An item that is selected (1) or not (0): every item without `options.quantity`.
    pub const SELECTED_OR_NOT: Self = Self { min: 0, max: 1 };

    pub fn contains(self, quantity: i64) -> bool {
        (self.min..=self.max).contains(&quantity)
    }
}

impl fmt::Display for QuantityRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} to {}", self.min, self.max)
    }
}

/// One end of a quantity range, as written: a number, or a JavaScript expression evaluated
/// each time the line is reached (e.g. `inventory.potion`), whose value must be an integer
/// within ±[`MAX_QUANTITY`].
#[derive(Debug, PartialEq, Eq, Clone, Serialize)]
#[serde(untagged)]
pub enum QuantityBound {
    /// Written as a number: checked when the dialogue is read.
    Value(i64),
    /// Written as a string: evaluated when the line is reached.
    Expression(JsExpression),
}

impl QuantityBound {
    /// The value, if written as a number.
    pub fn value(&self) -> Option<i64> {
        match self {
            Self::Value(value) => Some(*value),
            Self::Expression(_) => None,
        }
    }
}

impl fmt::Display for QuantityBound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value(value) => write!(f, "{value}"),
            Self::Expression(expression) => write!(f, "'{expression}'"),
        }
    }
}

/// Written by hand, as [`ExitValue`](super::ExitValue) is, so that an error says why.
impl<'de> Deserialize<'de> for QuantityBound {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BoundVisitor;

        impl BoundVisitor {
            fn checked<E: de::Error>(value: i64) -> Result<QuantityBound, E> {
                if value.unsigned_abs() > MAX_QUANTITY.unsigned_abs() {
                    return Err(E::custom(too_large(value)));
                }
                Ok(QuantityBound::Value(value))
            }
        }

        impl<'de> de::Visitor<'de> for BoundVisitor {
            type Value = QuantityBound;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an integer quantity, or a string to evaluate")
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Self::checked(v)
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                i64::try_from(v)
                    .map_err(|_| E::custom(format!("quantity {v} is too large")))
                    .and_then(Self::checked)
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                // `{v:?}` keeps the decimal point, as for an exit code.
                Err(E::custom(format!(
                    "a quantity must be an integer, but it is {v:?}"
                )))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                self.visit_string(v.to_owned())
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                JsExpression::try_from(v)
                    .map(QuantityBound::Expression)
                    .map_err(E::custom)
            }
        }

        deserializer.deserialize_any(BoundVisitor)
    }
}

/// Why a quantity is rejected for being beyond what JavaScript holds exactly.
fn too_large(quantity: i64) -> String {
    format!("quantity {quantity} is too large: it must be from -{MAX_QUANTITY} to {MAX_QUANTITY}")
}

/// Both ends of an item's quantity range, as written. 0 must be within them, which is checked
/// when the dialogue is read for a number and when the line is reached for an expression.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct QuantityBounds {
    pub min: QuantityBound,
    pub max: QuantityBound,
}

impl QuantityBounds {
    /// An item that is selected (1) or not (0): every item without `options.quantity`.
    pub const SELECTED_OR_NOT: Self = Self {
        min: QuantityBound::Value(QuantityRange::SELECTED_OR_NOT.min),
        max: QuantityBound::Value(QuantityRange::SELECTED_OR_NOT.max),
    };

    /// The range, if both ends are written as numbers.
    pub fn fixed(&self) -> Option<QuantityRange> {
        Some(QuantityRange {
            min: self.min.value()?,
            max: self.max.value()?,
        })
    }

    /// Whether `quantity` may be within the range: it is, as far as the ends written as numbers
    /// tell.
    fn may_contain(&self, quantity: i64) -> bool {
        self.min.value().is_none_or(|min| min <= quantity)
            && self.max.value().is_none_or(|max| quantity <= max)
    }
}

impl fmt::Display for QuantityBounds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} to {}", self.min, self.max)
    }
}

/// `options.quantity` of a selection: the range of every item, and of some items apart.
#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuantityOptions {
    /// The least quantity of every item: 0 if not written. Not above 0.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub min: Option<QuantityBound>,
    /// The most quantity of every item: 1 if not written. Not below 0.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub max: Option<QuantityBound>,
    /// The range of some items, by key, in place of `min` and `max`. A bound an item leaves
    /// out is the line's.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub items: Option<IndexMap<ChoiceKey, ItemQuantity>>,
    /// The range of the sum of every item's quantity, negative ones included: buying 5 and
    /// selling 3 sums to 2. Unbounded where not written.
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub total: Option<TotalQuantity>,
}

/// `options.quantity.total` of a selection: the range of the sum of the quantities. Unlike an
/// item's range it need not include 0 (e.g. `min: 1` to make the player take something), and
/// either end may be left out.
#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TotalQuantity {
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub min: Option<QuantityBound>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub max: Option<QuantityBound>,
}

/// The range of one item in `options.quantity.items`.
#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemQuantity {
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub min: Option<QuantityBound>,
    #[serde(
        default,
        deserialize_with = "strict::some",
        skip_serializing_if = "Option::is_none"
    )]
    pub max: Option<QuantityBound>,
}

impl QuantityOptions {
    /// The line's own bounds: `min` and `max`, or 0 and 1 where they are not written.
    pub fn line_bounds(&self) -> QuantityBounds {
        let defaults = QuantityBounds::SELECTED_OR_NOT;
        QuantityBounds {
            min: self.min.clone().unwrap_or(defaults.min),
            max: self.max.clone().unwrap_or(defaults.max),
        }
    }

    /// The bounds of `key` written under `items`, if any: each is `None` where it is the line's.
    pub fn item(&self, key: &ChoiceKey) -> Option<&ItemQuantity> {
        self.items.as_ref().and_then(|items| items.get(key))
    }

    /// The bounds of `key`: its own from `items`, else the line's.
    pub fn bounds(&self, key: &ChoiceKey) -> QuantityBounds {
        let line = self.line_bounds();
        let item = self.item(key);
        QuantityBounds {
            min: item.and_then(|item| item.min.clone()).unwrap_or(line.min),
            max: item.and_then(|item| item.max.clone()).unwrap_or(line.max),
        }
    }

    /// The keys written under `items`.
    pub fn item_keys(&self) -> impl Iterator<Item = &ChoiceKey> {
        self.items.iter().flat_map(|items| items.keys())
    }

    /// Every range these options can give: the line's, and each item's.
    fn all_bounds(&self) -> impl Iterator<Item = (Option<&ChoiceKey>, QuantityBounds)> {
        std::iter::once((None, self.line_bounds()))
            .chain(self.item_keys().map(|key| (Some(key), self.bounds(key))))
    }
}

/// `options.initial` of a selection: the keys selected when the line is reached, as a list,
/// or, with `options.quantity`, the quantity of each key, as a map.
#[derive(Debug, PartialEq, Clone, Default)]
pub enum SelectionInitial {
    /// Not written: nothing is selected.
    #[default]
    None,
    /// Keys selected, each with quantity 1.
    Keys(Vec<ChoiceKey>),
    /// The quantity of each key. Only with `options.quantity`.
    Quantities(IndexMap<ChoiceKey, i64>),
}

impl SelectionInitial {
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Each key written, with its quantity: 1 for each key of a list.
    pub fn quantities(&self) -> Box<dyn Iterator<Item = (&ChoiceKey, i64)> + '_> {
        match self {
            Self::None => Box::new(std::iter::empty()),
            Self::Keys(keys) => Box::new(keys.iter().map(|key| (key, 1))),
            Self::Quantities(quantities) => Box::new(quantities.iter().map(|(key, n)| (key, *n))),
        }
    }
}

impl Serialize for SelectionInitial {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::None => serializer.serialize_none(),
            Self::Keys(keys) => keys.serialize(serializer),
            Self::Quantities(quantities) => quantities.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for SelectionInitial {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct InitialVisitor;

        impl<'de> de::Visitor<'de> for InitialVisitor {
            type Value = SelectionInitial;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a list of keys, or a map of key to quantity")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                let keys = Vec::deserialize(de::value::SeqAccessDeserializer::new(seq))?;
                Ok(SelectionInitial::Keys(keys))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let quantities = IndexMap::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(SelectionInitial::Quantities(quantities))
            }
        }

        deserializer.deserialize_any(InitialVisitor)
    }
}

/// The `options` of a selection line. Unknown keys are rejected, as the schema does.
///
/// What the options alone show to be wrong is rejected when they are read (see
/// [`SelectionOptionsError`]). What needs the items (a key in `initial` or `quantity.items`
/// that is not one, `min` above their count) is left to validation.
#[derive(Debug, PartialEq, Clone, Serialize)]
pub struct SelectionOptions {
    /// A message shown before the items, which become available once it has been shown in
    /// full. Its text is written under `texts`, not `message`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
    /// The range of quantities the items take. Without it, each is 0 or 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantity: Option<QuantityOptions>,
    /// What is selected when the line is reached.
    #[serde(skip_serializing_if = "SelectionInitial::is_none")]
    pub initial: SelectionInitial,
    /// How many items must be selected to commit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<usize>,
    /// How many items may be selected at once. At least 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<usize>,
    /// An expression evaluated when the player commits, with the quantities about to be
    /// committed as `self.selected` and `self.quantities`: `false` refuses the commit (e.g. when
    /// the player cannot pay), `true` lets it through. Any other value is an error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid: Option<JsExpression>,
}

/// [`SelectionOptions`] as written, before they are checked against each other.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSelectionOptions {
    #[serde(default, deserialize_with = "strict::some")]
    message: Option<Message>,
    #[serde(default, deserialize_with = "strict::some")]
    quantity: Option<QuantityOptions>,
    #[serde(default, deserialize_with = "strict::some")]
    initial: Option<SelectionInitial>,
    #[serde(default, deserialize_with = "strict::some")]
    min: Option<usize>,
    #[serde(default, deserialize_with = "strict::some")]
    max: Option<usize>,
    #[serde(default, deserialize_with = "strict::some")]
    valid: Option<JsExpression>,
}

/// Why a selection's `options` contradict themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionOptionsError {
    /// `max` is 0, so nothing could ever be selected.
    ZeroMax,
    /// `min` is above `max`, so the selection could never be committed.
    MinAboveMax { min: usize, max: usize },
    /// A key is written twice in `initial`.
    DuplicateInitial(ChoiceKey),
    /// `initial` selects more keys than `max` allows.
    TooManyInitial { count: usize, max: usize },
    /// `initial` is a map of quantities, but there is no `quantity`.
    InitialQuantitiesWithoutQuantity,
    /// `initial` is a list of keys, but there is `quantity`: write each key's quantity.
    InitialKeysWithQuantity,
    /// A quantity range leaves out 0, which an unselected item has: its `min` is above 0 or
    /// its `max` below it. `key` is `None` for the line's own `quantity.min` and `quantity.max`.
    RangeWithoutZero {
        key: Option<ChoiceKey>,
        bounds: QuantityBounds,
    },
    /// A quantity in `initial` is beyond what JavaScript holds exactly.
    QuantityTooLarge(i64),
    /// A quantity in `initial` is outside its item's range, as far as the ends written as
    /// numbers tell.
    InitialOutOfRange {
        key: ChoiceKey,
        quantity: i64,
        bounds: QuantityBounds,
    },
    /// `quantity.total.min` is above `quantity.total.max`, so no total is allowed.
    TotalMinAboveMax { min: i64, max: i64 },
}

impl fmt::Display for SelectionOptionsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroMax => f.write_str("'max' must be at least 1"),
            Self::MinAboveMax { min, max } => {
                write!(f, "'min' ({min}) must not be above 'max' ({max})")
            }
            Self::DuplicateInitial(key) => write!(f, "'initial' has '{key}' twice"),
            Self::TooManyInitial { count, max } => {
                write!(f, "'initial' selects {count} keys, but 'max' is {max}")
            }
            Self::InitialQuantitiesWithoutQuantity => f.write_str(
                "'initial' is a map of quantities, which needs 'quantity': without it, write a list of keys",
            ),
            Self::InitialKeysWithQuantity => f.write_str(
                "'initial' is a list of keys, but with 'quantity' it must be a map of key to quantity",
            ),
            Self::RangeWithoutZero { key: None, bounds } => write!(
                f,
                "'quantity' ranges from {bounds}, which leaves out 0: 'min' must not be above 0, nor 'max' below it"
            ),
            Self::RangeWithoutZero {
                key: Some(key),
                bounds,
            } => write!(
                f,
                "'quantity.items.{key}' ranges from {bounds}, which leaves out 0: 'min' must not be above 0, nor 'max' below it"
            ),
            Self::QuantityTooLarge(quantity) => f.write_str(&too_large(*quantity)),
            Self::InitialOutOfRange {
                key,
                quantity,
                bounds,
            } => write!(
                f,
                "'initial' gives '{key}' quantity {quantity}, outside its range of {bounds}"
            ),
            Self::TotalMinAboveMax { min, max } => write!(
                f,
                "'quantity.total.min' ({min}) must not be above 'quantity.total.max' ({max})"
            ),
        }
    }
}

impl std::error::Error for SelectionOptionsError {}

impl TryFrom<RawSelectionOptions> for SelectionOptions {
    type Error = SelectionOptionsError;

    fn try_from(raw: RawSelectionOptions) -> Result<Self, Self::Error> {
        let RawSelectionOptions {
            message,
            quantity,
            initial,
            min,
            max,
            valid,
        } = raw;
        let initial = initial.unwrap_or_default();
        if max == Some(0) {
            return Err(SelectionOptionsError::ZeroMax);
        }
        if let (Some(min), Some(max)) = (min, max)
            && min > max
        {
            return Err(SelectionOptionsError::MinAboveMax { min, max });
        }

        if let Some(quantity) = &quantity {
            // An expression is checked when the line is reached, once it has a value.
            for (key, bounds) in quantity.all_bounds() {
                if !bounds.may_contain(0) {
                    let key = key.cloned();
                    return Err(SelectionOptionsError::RangeWithoutZero { key, bounds });
                }
            }
            let total = quantity.total.as_ref();
            let min = total
                .and_then(|t| t.min.as_ref())
                .and_then(QuantityBound::value);
            let max = total
                .and_then(|t| t.max.as_ref())
                .and_then(QuantityBound::value);
            if let (Some(min), Some(max)) = (min, max)
                && min > max
            {
                return Err(SelectionOptionsError::TotalMinAboveMax { min, max });
            }
        }

        match (&initial, &quantity) {
            (SelectionInitial::Quantities(_), None) => {
                return Err(SelectionOptionsError::InitialQuantitiesWithoutQuantity);
            }
            (SelectionInitial::Keys(_), Some(_)) => {
                return Err(SelectionOptionsError::InitialKeysWithQuantity);
            }
            (SelectionInitial::Keys(keys), None) => {
                let mut seen = HashSet::new();
                if let Some(key) = keys.iter().find(|key| !seen.insert(*key)) {
                    return Err(SelectionOptionsError::DuplicateInitial(key.clone()));
                }
            }
            (SelectionInitial::Quantities(quantities), Some(quantity)) => {
                for (key, &n) in quantities {
                    if n.unsigned_abs() > MAX_QUANTITY.unsigned_abs() {
                        return Err(SelectionOptionsError::QuantityTooLarge(n));
                    }
                    let bounds = quantity.bounds(key);
                    if !bounds.may_contain(n) {
                        return Err(SelectionOptionsError::InitialOutOfRange {
                            key: key.clone(),
                            quantity: n,
                            bounds,
                        });
                    }
                }
            }
            (SelectionInitial::None, _) => {}
        }

        let count = initial.quantities().filter(|(_, n)| *n != 0).count();
        if let Some(max) = max
            && count > max
        {
            return Err(SelectionOptionsError::TooManyInitial { count, max });
        }
        Ok(Self {
            message,
            quantity,
            initial,
            min,
            max,
            valid,
        })
    }
}

impl<'de> Deserialize<'de> for SelectionOptions {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = RawSelectionOptions::deserialize(deserializer)?;
        Self::try_from(raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(yaml: &str) -> Result<SelectionOptions, String> {
        serde_yaml::from_str(yaml).map_err(|error| error.to_string())
    }

    fn key(name: &str) -> ChoiceKey {
        name.parse().unwrap()
    }

    #[test]
    fn options_are_read_and_written_back() {
        for yaml in [
            "initial:\n- a\n- b\nmin: 1\nmax: 2\n",
            "quantity:\n  min: -20\n  max: 20\n  items:\n    b:\n      min: 0\ninitial:\n  a: -3\n  b: 2\n",
        ] {
            let read = options(yaml).unwrap();
            assert_eq!(serde_yaml::to_string(&read).unwrap(), yaml);
        }
    }

    #[test]
    fn quantity_ranges_fall_back_to_the_line_and_then_to_0_or_1() {
        let read = options("quantity:\n  min: -5\n  items:\n    a: { max: 9 }\n    b: { min: 0 }")
            .unwrap();
        let quantity = read.quantity.unwrap();
        let range = |name| quantity.bounds(&key(name)).fixed().unwrap();
        assert_eq!(range("a"), QuantityRange { min: -5, max: 9 });
        assert_eq!(range("b"), QuantityRange { min: 0, max: 1 });
        assert_eq!(range("c"), QuantityRange { min: -5, max: 1 });
    }

    #[test]
    fn total_and_valid_are_read_and_written_back() {
        let yaml = "quantity:\n  min: -9\n  max: 9\n  total:\n    min: 1\n    max: bag.room\nvalid: gold >= self.quantities.potion * 50\n";
        let read = options(yaml).unwrap();
        assert_eq!(serde_yaml::to_string(&read).unwrap(), yaml);
        let total = read.quantity.unwrap().total.unwrap();
        assert_eq!(total.min, Some(QuantityBound::Value(1)));
        assert_eq!(
            total.max,
            Some(QuantityBound::Expression("bag.room".parse().unwrap()))
        );
        // A total need not include 0.
        assert!(options("quantity:\n  total: { min: -5, max: -1 }").is_ok());
    }

    #[test]
    fn bounds_may_be_expressions() {
        let yaml = "quantity:\n  min: -inventory.potion\n  max: 20\n  items:\n    b:\n      max: Math.floor(gold / 50)\ninitial:\n  a: 3\n";
        let read = options(yaml).unwrap();
        assert_eq!(serde_yaml::to_string(&read).unwrap(), yaml);
        let quantity = read.quantity.as_ref().unwrap();
        let a = quantity.bounds(&key("a"));
        assert_eq!(
            a.min,
            QuantityBound::Expression("-inventory.potion".parse().unwrap())
        );
        assert_eq!(a.max, QuantityBound::Value(20));
        assert_eq!(a.fixed(), None);
        let b = quantity.bounds(&key("b"));
        assert_eq!(
            b.max,
            QuantityBound::Expression("Math.floor(gold / 50)".parse().unwrap())
        );
        // `initial` is only checked against the ends written as numbers.
        assert!(options("quantity: { max: 'n' }\ninitial: { a: 30 }").is_ok());
    }

    #[test]
    fn options_that_contradict_themselves_are_rejected() {
        for (yaml, expected) in [
            ("max: 0", "'max' must be at least 1"),
            ("min: 3\nmax: 2", "'min' (3) must not be above 'max' (2)"),
            ("initial: [a, a]", "'initial' has 'a' twice"),
            (
                "initial: [a, b]\nmax: 1",
                "'initial' selects 2 keys, but 'max' is 1",
            ),
            (
                "quantity: { max: 9 }\ninitial: { a: 1, b: 0, c: 2 }\nmax: 1",
                "'initial' selects 2 keys, but 'max' is 1",
            ),
            ("min: -1", "invalid type"),
            ("min: 1.5", "invalid type"),
            ("initial: ~", "a key that is written must have a value"),
            ("initial: a", "a list of keys, or a map of key to quantity"),
            ("default: a", "unknown field `default`"),
            ("initial: { a: 2 }", "which needs 'quantity'"),
            (
                "quantity: { max: 9 }\ninitial: [a]",
                "it must be a map of key to quantity",
            ),
            (
                "quantity: { min: 1, max: 9 }",
                "'quantity' ranges from 1 to 9, which leaves out 0",
            ),
            ("quantity: { min: -9, max: -1 }", "leaves out 0"),
            (
                "quantity:\n  items:\n    a: { min: 2, max: 3 }",
                "'quantity.items.a' ranges from 2 to 3, which leaves out 0",
            ),
            (
                "quantity: { max: 9007199254740992 }",
                "quantity 9007199254740992 is too large",
            ),
            (
                "quantity: { max: 9 }\ninitial: { a: 10 }",
                "'initial' gives 'a' quantity 10, outside its range of 0 to 9",
            ),
            (
                "quantity: { max: 1.5 }",
                "a quantity must be an integer, but it is 1.5",
            ),
            (
                "quantity: { max: 2.0 }",
                "a quantity must be an integer, but it is 2.0",
            ),
            ("quantity: { max: '' }", "JavaScript code must not be empty"),
            (
                "quantity: { max: true }",
                "an integer quantity, or a string to evaluate",
            ),
            (
                "quantity: { min: 'a', max: -1 }",
                "'quantity' ranges from 'a' to -1, which leaves out 0",
            ),
            (
                "quantity: { min: 1, max: 'n' }",
                "'quantity' ranges from 1 to 'n', which leaves out 0",
            ),
            (
                "quantity: { min: 'n', max: 9 }\ninitial: { a: 10 }",
                "'initial' gives 'a' quantity 10, outside its range of 'n' to 9",
            ),
            (
                "quantity: { max: 'n' }\ninitial: { a: 9007199254740992 }",
                "quantity 9007199254740992 is too large",
            ),
            ("quantity: { step: 1 }", "unknown field `step`"),
            (
                "quantity:\n  total: { min: 3, max: 2 }",
                "'quantity.total.min' (3) must not be above 'quantity.total.max' (2)",
            ),
            (
                "quantity:\n  total: { min: 1.5 }",
                "a quantity must be an integer",
            ),
            ("quantity:\n  total: { each: 1 }", "unknown field `each`"),
            ("valid: ''", "JavaScript code must not be empty"),
            (
                "valid: true",
                "expected a string, but it is the boolean true",
            ),
            ("valid: 'a; b'", "JavaScript syntax error"),
            (
                "quantity:\n  items:\n    a: { default: 1 }",
                "unknown field `default`",
            ),
        ] {
            let error = options(yaml).expect_err(yaml);
            assert!(error.contains(expected), "{yaml:?}: {error}");
        }
    }
}
