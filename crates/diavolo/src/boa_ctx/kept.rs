//! JS values to and from the [`KeptValue`]s that lines keep.

use super::arg_value::{is_array, own_entries};
use crate::kept_value::{KeptObject, KeptPart, KeptTemporal, KeptValue, PlainKind};

use boa_engine::builtins::object::OrdinaryObject;
use boa_engine::builtins::temporal::{
    Duration, Instant, PlainDate, PlainDateTime, PlainMonthDay, PlainTime, PlainYearMonth,
    ZonedDateTime,
};
use boa_engine::context::intrinsics::StandardConstructor;
use boa_engine::object::IntegrityLevel;
use boa_engine::object::builtins::JsArray;
use boa_engine::{
    Context, JsBigInt, JsNativeError, JsObject, JsResult, JsString, JsValue, js_string,
};
use std::collections::HashMap;

/// How deep lists and objects may be nested: enough for any data, and far from overflowing the
/// stack.
const MAX_DEPTH: usize = 100;

/// Why a JS value is no data that can be kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum NotData {
    #[error("a function")]
    Function,
    #[error("a symbol")]
    Symbol,
    /// Such as a `Date`, a `Map` or a promise: it can change, or is no data.
    #[error("an object that is neither an array, a plain object nor a Temporal value")]
    Object,
    #[error("an object that holds itself")]
    Cycle,
    #[error("a value nested more than {MAX_DEPTH} deep")]
    TooDeep,
}

/// A copy of `value`, down to its values. Reading an object may run its getters, so it may throw.
pub(super) fn from_js(
    value: &JsValue,
    context: &mut Context,
) -> JsResult<Result<KeptValue, NotData>> {
    let mut copy = Copy::default();
    let root = copy.part(value, 0, context)?;
    Ok(root.map(|root| KeptValue::new(copy.objects, root)))
}

#[derive(Default)]
struct Copy {
    objects: Vec<KeptObject>,
    /// The index of the copy of each object met so far, `None` while it is being made.
    copies: HashMap<JsObject, Option<usize>>,
}

impl Copy {
    fn part(
        &mut self,
        value: &JsValue,
        depth: usize,
        context: &mut Context,
    ) -> JsResult<Result<KeptPart, NotData>> {
        let Some(object) = value.as_object() else {
            return Ok(scalar(value));
        };
        match self.copies.get(&object) {
            Some(Some(index)) => return Ok(Ok(KeptPart::Object(*index))),
            Some(None) => return Ok(Err(NotData::Cycle)),
            None => {}
        }
        if object.is_callable() {
            return Ok(Err(NotData::Function));
        }
        if depth >= MAX_DEPTH {
            return Ok(Err(NotData::TooDeep));
        }

        self.copies.insert(object.clone(), None);
        let copied = if let Some(temporal) = temporal_from_js(&object, context)? {
            KeptObject::Temporal(temporal)
        } else if is_array(value, context)? {
            let length = object.get(js_string!("length"), context)?;
            let mut elements = Vec::new();
            for index in 0..length.to_length(context)? {
                let element = object.get(index, context)?;
                match self.part(&element, depth + 1, context)? {
                    Ok(element) => elements.push(element),
                    Err(error) => return Ok(Err(error)),
                }
            }
            KeptObject::List(elements)
        } else if object.is::<OrdinaryObject>() {
            let mut properties = Vec::new();
            for (key, value) in own_entries(&object, context)? {
                match self.part(&value, depth + 1, context)? {
                    Ok(value) => properties.push((key, value)),
                    Err(error) => return Ok(Err(error)),
                }
            }
            KeptObject::Map(properties)
        } else {
            return Ok(Err(NotData::Object));
        };
        let index = self.objects.len();
        self.objects.push(copied);
        self.copies.insert(object, Some(index));
        Ok(Ok(KeptPart::Object(index)))
    }
}

/// A copy of `value`, which is not an object.
fn scalar(value: &JsValue) -> Result<KeptPart, NotData> {
    Ok(if value.is_undefined() {
        KeptPart::Undefined
    } else if value.is_null() {
        KeptPart::Null
    } else if let Some(value) = value.as_boolean() {
        KeptPart::Bool(value)
    } else if let Some(n) = value.as_number() {
        KeptPart::Number(n)
    } else if let Some(n) = value.as_bigint() {
        KeptPart::BigInt(n.to_string_radix(10))
    } else if let Some(s) = value.as_string() {
        match s.to_std_string() {
            Ok(s) => KeptPart::String(s),
            Err(_) => KeptPart::IllFormedString(s.to_vec()),
        }
    } else {
        return Err(NotData::Symbol);
    })
}

/// The properties of a `Temporal.Duration`, in the order its constructor takes them.
const DURATION_UNITS: [&str; 10] = [
    "years",
    "months",
    "weeks",
    "days",
    "hours",
    "minutes",
    "seconds",
    "milliseconds",
    "microseconds",
    "nanoseconds",
];

/// `object` as a value of `Temporal`, if it is one.
fn temporal_from_js(object: &JsObject, context: &mut Context) -> JsResult<Option<KeptTemporal>> {
    let text = |value: JsValue, context: &mut Context| -> JsResult<String> {
        Ok(value.to_string(context)?.to_std_string_escaped())
    };
    let mut get = |name: &str| {
        let value = object.get(JsString::from(name), context)?;
        text(value, context)
    };
    let kind = if object.is::<Instant>() {
        return Ok(Some(KeptTemporal::Instant {
            epoch_nanoseconds: get("epochNanoseconds")?,
        }));
    } else if object.is::<ZonedDateTime>() {
        return Ok(Some(KeptTemporal::ZonedDateTime {
            epoch_nanoseconds: get("epochNanoseconds")?,
            time_zone: get("timeZoneId")?,
            calendar: get("calendarId")?,
        }));
    } else if object.is::<Duration>() {
        let mut units = [0.0; DURATION_UNITS.len()];
        for (unit, name) in units.iter_mut().zip(DURATION_UNITS) {
            *unit = object
                .get(JsString::from(name), context)?
                .to_number(context)?;
        }
        return Ok(Some(KeptTemporal::Duration(units)));
    } else if object.is::<PlainDate>() {
        PlainKind::Date
    } else if object.is::<PlainDateTime>() {
        PlainKind::DateTime
    } else if object.is::<PlainTime>() {
        PlainKind::Time
    } else if object.is::<PlainYearMonth>() {
        PlainKind::YearMonth
    } else if object.is::<PlainMonthDay>() {
        PlainKind::MonthDay
    } else {
        return Ok(None);
    };
    let text = text(object.clone().into(), context)?;
    Ok(Some(KeptTemporal::Plain { kind, text }))
}

/// `kept` as a JS value, frozen down to its values: a list is an array, and a plain object has no
/// prototype, as the args are.
pub(super) fn to_js(kept: &KeptValue, context: &mut Context) -> JsResult<JsValue> {
    let mut objects: Vec<JsObject> = Vec::with_capacity(kept.objects().len());
    for object in kept.objects() {
        let object: JsObject = match object {
            KeptObject::List(elements) => {
                let elements: Vec<JsValue> = elements
                    .iter()
                    .map(|element| part_to_js(element, &objects))
                    .collect();
                JsArray::from_iter(elements, context).into()
            }
            KeptObject::Map(properties) => {
                let object = JsObject::with_null_proto();
                for (key, value) in properties {
                    // Defined, not set: `__proto__` is a key like any other.
                    object.create_data_property_or_throw(
                        js_string!(key.as_str()),
                        part_to_js(value, &objects),
                        context,
                    )?;
                }
                object
            }
            KeptObject::Temporal(temporal) => temporal_to_js(temporal, context)?,
        };
        object.set_integrity_level(IntegrityLevel::Frozen, context)?;
        objects.push(object);
    }
    Ok(part_to_js(kept.root(), &objects))
}

/// `part` as a JS value, where `objects` holds those made so far of its [`KeptValue`].
fn part_to_js(part: &KeptPart, objects: &[JsObject]) -> JsValue {
    match part {
        KeptPart::Undefined => JsValue::undefined(),
        KeptPart::Null => JsValue::null(),
        KeptPart::Bool(value) => (*value).into(),
        KeptPart::Number(n) => (*n).into(),
        KeptPart::BigInt(digits) => bigint(digits).into(),
        KeptPart::String(s) => js_string!(s.as_str()).into(),
        KeptPart::IllFormedString(units) => js_string!(units.as_slice()).into(),
        KeptPart::Object(index) => objects[*index].clone().into(),
    }
}

fn bigint(digits: &str) -> JsBigInt {
    JsBigInt::from_string_radix(digits, 10).expect("a bigint is kept as its digits")
}

fn temporal_to_js(temporal: &KeptTemporal, context: &mut Context) -> JsResult<JsObject> {
    let constructors = context.intrinsics().constructors();
    let string = |s: &str| JsValue::from(js_string!(s));
    let construct = |of: &StandardConstructor, args: &[JsValue], context: &mut Context| {
        of.constructor().construct(args, None, context)
    };
    match temporal {
        KeptTemporal::Instant { epoch_nanoseconds } => {
            let constructor = constructors.instant().clone();
            construct(&constructor, &[bigint(epoch_nanoseconds).into()], context)
        }
        KeptTemporal::ZonedDateTime {
            epoch_nanoseconds,
            time_zone,
            calendar,
        } => {
            let constructor = constructors.zoned_date_time().clone();
            let args = [
                bigint(epoch_nanoseconds).into(),
                string(time_zone),
                string(calendar),
            ];
            construct(&constructor, &args, context)
        }
        KeptTemporal::Duration(units) => {
            let constructor = constructors.duration().clone();
            construct(&constructor, &units.map(JsValue::from), context)
        }
        KeptTemporal::Plain { kind, text } => {
            let constructor = match kind {
                PlainKind::Date => constructors.plain_date(),
                PlainKind::DateTime => constructors.plain_date_time(),
                PlainKind::Time => constructors.plain_time(),
                PlainKind::YearMonth => constructors.plain_year_month(),
                PlainKind::MonthDay => constructors.plain_month_day(),
            }
            .constructor();
            let made = constructor
                .get(js_string!("from"), context)?
                .as_callable()
                .ok_or_else(|| JsNativeError::typ().with_message("Temporal has no `from`"))?
                .call(&constructor.into(), &[string(text)], context)?;
            made.to_object(context)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use boa_engine::Source;

    fn of(code: &str, context: &mut Context) -> Result<KeptValue, NotData> {
        let value = context.eval(Source::from_bytes(code)).unwrap();
        from_js(&value, context).unwrap()
    }

    /// Defines `copied`, the value of `code` after being kept.
    fn define_copied(code: &str, context: &mut Context) {
        let kept = of(code, context).unwrap();
        let copied = to_js(&kept, context).unwrap();
        context
            .global_object()
            .set(js_string!("copied"), copied, true, context)
            .unwrap();
    }

    fn check(code: &str, context: &mut Context) {
        let result = context.eval(Source::from_bytes(code)).unwrap();
        assert_eq!(result.as_boolean(), Some(true), "{code}");
    }

    #[test]
    fn data_is_copied_and_frozen() {
        let mut context = Context::default();
        define_copied(
            "globalThis.shared = { n: 1 }; \
             globalThis.original = { list: [1, undefined, shared], shared, at: Temporal.Now.instant() }",
            &mut context,
        );
        for code in [
            "shared.n = 2; copied.shared.n === 1",
            "copied.list.length === 3 && copied.list[2] === copied.shared",
            "[copied, copied.list, copied.shared, copied.at].every(Object.isFrozen)",
            "Array.isArray(copied.list) && Object.getPrototypeOf(copied) === null",
            "copied.at.equals(original.at)",
        ] {
            check(code, &mut context);
        }
    }

    #[test]
    fn scalars_are_kept_as_they_are() {
        let mut context = Context::default();
        for code in [
            "undefined",
            "null",
            "false",
            "42",
            "-0",
            "NaN",
            "Infinity",
            "0.1",
            "-123456789012345678901234567890n",
            "0n",
            "'\\u3042'",
            // Half of a surrogate pair.
            "'\\u{1F600}'[0]",
        ] {
            define_copied(code, &mut context);
            check(&format!("Object.is(copied, {code})"), &mut context);
        }
        define_copied("1", &mut context);
        check("['a', 'b'][copied] === 'b'", &mut context);
        define_copied("JSON.parse('{\"__proto__\": 1, \"b\": 2}')", &mut context);
        check(
            "JSON.stringify(copied) === '{\"__proto__\":1,\"b\":2}'",
            &mut context,
        );
    }

    #[test]
    fn temporal_values_are_kept_as_they_are() {
        let mut context = Context::default();
        for code in [
            "new Temporal.Instant(-1234567890123456789n)",
            "Temporal.PlainDate.from('2024-02-29[u-ca=japanese]')",
            "Temporal.PlainDateTime.from('2024-02-29T01:02:03.000000004')",
            "Temporal.PlainTime.from('23:59:59.999999999')",
            "Temporal.PlainYearMonth.from('2024-02')",
            "Temporal.PlainMonthDay.from('02-29')",
            // The later of the two 1:30 of that night.
            "new Temporal.ZonedDateTime(1730615400000000001n, 'America/New_York', 'gregory')",
            // An offset with seconds, which text rounds.
            "new Temporal.ZonedDateTime(-3000000000000000000n, 'Europe/Paris')",
        ] {
            define_copied(code, &mut context);
            check(
                &format!(
                    "(x => x.constructor === copied.constructor && x.equals(copied) \
                     && x.toString() === copied.toString())({code})"
                ),
                &mut context,
            );
        }
        define_copied(
            "Temporal.Duration.from({ hours: -30, milliseconds: -1500 })",
            &mut context,
        );
        check(
            "copied.hours === -30 && copied.seconds === 0 && copied.milliseconds === -1500",
            &mut context,
        );
    }

    #[test]
    fn what_is_no_data_is_refused() {
        let mut context = Context::default();
        for (code, expected) in [
            ("[x => x]", NotData::Function),
            ("({ a: Symbol() })", NotData::Symbol),
            ("new Date()", NotData::Object),
            ("new Map()", NotData::Object),
            ("Promise.resolve(1)", NotData::Object),
            ("(o => Object.assign(o, { o }))({})", NotData::Cycle),
            (
                "Array(100000).fill(0).reduce(a => [a], 0)",
                NotData::TooDeep,
            ),
        ] {
            assert_eq!(of(code, &mut context), Err(expected), "{code}");
        }
    }

    /// Copied for each place it is in, the innermost would be copied 2^60 times.
    #[test]
    fn what_is_held_in_many_places_is_copied_once() {
        let mut context = Context::default();
        define_copied("Array(60).fill(0).reduce(a => [a, a], 0)", &mut context);
        check("copied[0] === copied[1]", &mut context);
    }
}
