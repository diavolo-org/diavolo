//! The values of args and of lines in a saved dialogue.

use super::Broken;
use crate::arg_value::ArgValue;
use crate::call_stack::CallParams;
use crate::kept_value::{KeptObject, KeptPart, KeptTemporal, KeptValue, PlainKind};

use dialogue::ParamName;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// A [`KeptValue`] or an [`ArgValue`]. As in the former, objects are in one list, so that a value
/// nested deep is not written so: many readers of JSON only go some levels deep.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedValue {
    /// Each comes after the ones it holds.
    objects: Vec<SavedObject>,
    root: SavedPart,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedPart {
    Undefined,
    Null,
    Bool(bool),
    /// Of an arg that is an integer.
    Integer(i64),
    Number(SavedNumber),
    #[serde(rename = "bigint")]
    BigInt(String),
    String(String),
    /// A string that is not valid Unicode.
    Utf16(Vec<u16>),
    /// By its index in the [`SavedValue`].
    Object(usize),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedObject {
    List(Vec<SavedPart>),
    Map(Vec<(String, SavedPart)>),
    Temporal(SavedTemporal),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedTemporal {
    Instant(String),
    ZonedDateTime {
        epoch_nanoseconds: String,
        time_zone: String,
        calendar: String,
    },
    Duration([SavedNumber; 10]),
    PlainDate(String),
    PlainDateTime(String),
    PlainTime(String),
    PlainYearMonth(String),
    PlainMonthDay(String),
}

/// A number, written as text: JSON has no `NaN` or infinities, and some of its readers do not give
/// back exactly the number that was written.
#[derive(Debug, Clone, Copy)]
struct SavedNumber(f64);

/// `NaN` equals itself, as the same saved dialogue does.
impl PartialEq for SavedNumber {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 || (self.0.is_nan() && other.0.is_nan())
    }
}

impl Serialize for SavedNumber {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // As `Debug` writes it: exact, and 1e300 not with all its zeros.
        serializer.collect_str(&format_args!("{:?}", self.0))
    }
}

impl<'de> Deserialize<'de> for SavedNumber {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map(Self).map_err(de::Error::custom)
    }
}

impl From<&KeptValue> for SavedValue {
    fn from(kept: &KeptValue) -> Self {
        let objects = kept.objects().iter().map(|object| match object {
            KeptObject::List(parts) => SavedObject::List(parts.iter().map(save_part).collect()),
            KeptObject::Map(entries) => SavedObject::Map(
                (entries.iter())
                    .map(|(key, part)| (key.clone(), save_part(part)))
                    .collect(),
            ),
            KeptObject::Temporal(temporal) => SavedObject::Temporal(save_temporal(temporal)),
        });
        Self {
            objects: objects.collect(),
            root: save_part(kept.root()),
        }
    }
}

fn save_part(part: &KeptPart) -> SavedPart {
    match part {
        KeptPart::Undefined => SavedPart::Undefined,
        KeptPart::Null => SavedPart::Null,
        KeptPart::Bool(value) => SavedPart::Bool(*value),
        KeptPart::Number(n) => SavedPart::Number(SavedNumber(*n)),
        KeptPart::BigInt(digits) => SavedPart::BigInt(digits.clone()),
        KeptPart::String(s) => SavedPart::String(s.clone()),
        KeptPart::IllFormedString(units) => SavedPart::Utf16(units.clone()),
        KeptPart::Object(index) => SavedPart::Object(*index),
    }
}

fn save_temporal(temporal: &KeptTemporal) -> SavedTemporal {
    match temporal {
        KeptTemporal::Instant { epoch_nanoseconds } => {
            SavedTemporal::Instant(epoch_nanoseconds.clone())
        }
        KeptTemporal::ZonedDateTime {
            epoch_nanoseconds,
            time_zone,
            calendar,
        } => SavedTemporal::ZonedDateTime {
            epoch_nanoseconds: epoch_nanoseconds.clone(),
            time_zone: time_zone.clone(),
            calendar: calendar.clone(),
        },
        KeptTemporal::Duration(units) => SavedTemporal::Duration(units.map(SavedNumber)),
        KeptTemporal::Plain { kind, text } => {
            let plain = match kind {
                PlainKind::Date => SavedTemporal::PlainDate,
                PlainKind::DateTime => SavedTemporal::PlainDateTime,
                PlainKind::Time => SavedTemporal::PlainTime,
                PlainKind::YearMonth => SavedTemporal::PlainYearMonth,
                PlainKind::MonthDay => SavedTemporal::PlainMonthDay,
            };
            plain(text.clone())
        }
    }
}

impl TryFrom<&SavedValue> for KeptValue {
    type Error = Broken;

    /// Does not check whether a value of `Temporal` can be made, which only JavaScript tells.
    fn try_from(saved: &SavedValue) -> Result<Self, Broken> {
        let objects = saved.objects.iter().enumerate().map(|(index, object)| {
            // Only those before it, so no object holds itself.
            let part = |part| restore_part(part, index);
            Ok(match object {
                SavedObject::List(parts) => {
                    KeptObject::List(parts.iter().map(part).collect::<Result<_, _>>()?)
                }
                SavedObject::Map(entries) => KeptObject::Map(
                    (entries.iter())
                        .map(|(key, value)| Ok((key.clone(), part(value)?)))
                        .collect::<Result<_, _>>()?,
                ),
                SavedObject::Temporal(temporal) => {
                    KeptObject::Temporal(restore_temporal(temporal)?)
                }
            })
        });
        let objects = objects.collect::<Result<Vec<_>, _>>()?;
        let root = restore_part(&saved.root, objects.len())?;
        Ok(KeptValue::new(objects, root))
    }
}

/// `part` of a value with `objects` objects it may be.
fn restore_part(part: &SavedPart, objects: usize) -> Result<KeptPart, Broken> {
    Ok(match part {
        SavedPart::Undefined => KeptPart::Undefined,
        SavedPart::Null => KeptPart::Null,
        SavedPart::Bool(value) => KeptPart::Bool(*value),
        SavedPart::Integer(n) => KeptPart::Number(*n as f64),
        SavedPart::Number(n) => KeptPart::Number(n.0),
        SavedPart::BigInt(digits) => KeptPart::BigInt(checked_digits(digits)?),
        SavedPart::String(s) => KeptPart::String(s.clone()),
        SavedPart::Utf16(units) => KeptPart::IllFormedString(units.clone()),
        SavedPart::Object(index) if *index < objects => KeptPart::Object(*index),
        SavedPart::Object(_) => return Err(NO_OBJECT),
    })
}

const NO_OBJECT: Broken = Broken("a value in it holds an object that is not there");

fn checked_digits(digits: &str) -> Result<String, Broken> {
    let unsigned = digits.strip_prefix('-').unwrap_or(digits);
    if unsigned.is_empty() || !unsigned.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Broken("a bigint in it is no number"));
    }
    Ok(digits.to_owned())
}

fn restore_temporal(temporal: &SavedTemporal) -> Result<KeptTemporal, Broken> {
    let plain = |kind, text: &String| KeptTemporal::Plain {
        kind,
        text: text.clone(),
    };
    Ok(match temporal {
        SavedTemporal::Instant(epoch_nanoseconds) => KeptTemporal::Instant {
            epoch_nanoseconds: checked_digits(epoch_nanoseconds)?,
        },
        SavedTemporal::ZonedDateTime {
            epoch_nanoseconds,
            time_zone,
            calendar,
        } => KeptTemporal::ZonedDateTime {
            epoch_nanoseconds: checked_digits(epoch_nanoseconds)?,
            time_zone: time_zone.clone(),
            calendar: calendar.clone(),
        },
        SavedTemporal::Duration(units) => KeptTemporal::Duration(units.map(|unit| unit.0)),
        SavedTemporal::PlainDate(text) => plain(PlainKind::Date, text),
        SavedTemporal::PlainDateTime(text) => plain(PlainKind::DateTime, text),
        SavedTemporal::PlainTime(text) => plain(PlainKind::Time, text),
        SavedTemporal::PlainYearMonth(text) => plain(PlainKind::YearMonth, text),
        SavedTemporal::PlainMonthDay(text) => plain(PlainKind::MonthDay, text),
    })
}

impl From<&ArgValue> for SavedValue {
    fn from(value: &ArgValue) -> Self {
        let mut objects = Vec::new();
        let root = save_arg(value, &mut objects);
        Self { objects, root }
    }
}

fn save_arg(value: &ArgValue, objects: &mut Vec<SavedObject>) -> SavedPart {
    let object = match value {
        ArgValue::String(s) => return SavedPart::String(s.clone()),
        ArgValue::Integer(n) => return SavedPart::Integer(*n),
        ArgValue::Number(n) => return SavedPart::Number(SavedNumber(*n)),
        ArgValue::Bool(value) => return SavedPart::Bool(*value),
        ArgValue::List(values) => {
            SavedObject::List(values.iter().map(|v| save_arg(v, objects)).collect())
        }
        ArgValue::Object(values) => SavedObject::Map(
            (values.iter())
                .map(|(key, value)| (key.clone(), save_arg(value, objects)))
                .collect(),
        ),
    };
    objects.push(object);
    SavedPart::Object(objects.len() - 1)
}

/// How deep an arg may be nested, far from overflowing the stack.
const MAX_ARG_DEPTH: usize = 500;

impl TryFrom<&SavedValue> for ArgValue {
    type Error = Broken;

    fn try_from(saved: &SavedValue) -> Result<Self, Broken> {
        // Each object with its depth, until the one that holds it takes it: an arg's are held by
        // one each, or a small save could make a value of any size.
        let mut objects: Vec<Option<(ArgValue, usize)>> = Vec::with_capacity(saved.objects.len());
        for object in &saved.objects {
            let mut depth = 0;
            let mut part = |part: &SavedPart| {
                let (value, part_depth) = restore_arg(part, &mut objects)?;
                depth = depth.max(part_depth);
                Ok(value)
            };
            let value = match object {
                SavedObject::List(parts) => {
                    ArgValue::List(parts.iter().map(part).collect::<Result<_, Broken>>()?)
                }
                SavedObject::Map(entries) => ArgValue::Object(
                    (entries.iter())
                        .map(|(key, value)| Ok((key.clone(), part(value)?)))
                        .collect::<Result<_, Broken>>()?,
                ),
                SavedObject::Temporal(_) => return Err(NO_ARG),
            };
            if depth >= MAX_ARG_DEPTH {
                return Err(Broken("an arg in it is nested too deep"));
            }
            objects.push(Some((value, depth + 1)));
        }
        Ok(restore_arg(&saved.root, &mut objects)?.0)
    }
}

const NO_ARG: Broken = Broken("an arg in it has a value that no arg can have");

fn restore_arg(
    part: &SavedPart,
    objects: &mut [Option<(ArgValue, usize)>],
) -> Result<(ArgValue, usize), Broken> {
    let value = match part {
        SavedPart::Bool(value) => ArgValue::Bool(*value),
        SavedPart::Integer(n) => ArgValue::Integer(*n),
        SavedPart::Number(n) if n.0.is_finite() => ArgValue::Number(n.0),
        SavedPart::String(s) => ArgValue::String(s.clone()),
        SavedPart::Object(index) => {
            return (objects.get_mut(*index))
                .and_then(Option::take)
                .ok_or(NO_OBJECT);
        }
        _ => return Err(NO_ARG),
    };
    Ok((value, 0))
}

pub(crate) fn save_params(params: &CallParams) -> Vec<(ParamName, SavedValue)> {
    (params.iter())
        .map(|(name, value)| (name.clone(), value.into()))
        .collect()
}

pub(crate) fn restore_params(saved: &[(ParamName, SavedValue)]) -> Result<CallParams, Broken> {
    (saved.iter())
        .map(|(name, value)| Ok((name.clone(), value.try_into()?)))
        .collect()
}
