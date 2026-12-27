mod buffered;
mod js_code;
mod line_id;
mod line_if;
mod line_type;

// What is public outside the crate is decided in `lib.rs`; these make the items reachable
// as `line::X` within the crate. `line_type` lists its own items, so it is taken whole.
pub use js_code::{JsExpression, ParseJsCodeError};
pub use line_id::{LineId, ParseLineIdError};
pub use line_if::{LineIf, ParseLineIfError};
pub use line_type::*;

use crate::dialogue::de::strict::{self, StringOf};
use buffered::Buffered;
use line_type::{ConfirmLineOptions, InputLineOptions};

use serde::de::{DeserializeSeed, IntoDeserializer};
use serde::{Deserialize, Serialize, de, ser::SerializeMap};

/// One line of a node, written as a map: `id` and `if`, then the key of its kind (see
/// [`LineKind::key`]) with its value, then `owner` and `options` for the kinds that take them.
///
/// `Line` reads and writes the keys itself, both ways: the line types read and write only
/// the values, so the key a kind is written with is said in one place.
#[derive(Debug, PartialEq, Clone)]
pub struct Line {
    pub id: Option<LineId>,
    pub r#if: Option<LineIf>,
    pub r#type: LineType,
}

impl Serialize for Line {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let mut map = serializer.serialize_map(None)?;
        if let Some(id) = &self.id {
            map.serialize_entry("id", id)?;
        }
        if let Some(r#if) = &self.r#if {
            map.serialize_entry("if", r#if)?;
        }

        let key = self.r#type.kind().key();
        match &self.r#type {
            LineType::Message(message) => {
                map.serialize_entry(key, &message.texts)?;
                if let Some(owner) = &message.owner {
                    map.serialize_entry("owner", owner)?;
                }
                if let Some(options) = &message.options {
                    map.serialize_entry("options", options)?;
                }
            }
            LineType::Confirm(confirm) => {
                map.serialize_entry(key, &confirm.message.texts)?;
                if let Some(owner) = &confirm.message.owner {
                    map.serialize_entry("owner", owner)?;
                }
                if let Some(options) = confirm.options_to_write() {
                    map.serialize_entry("options", &options)?;
                }
            }
            LineType::Choice(choice) => {
                map.serialize_entry(key, &choice.items)?;
                if let Some(options) = &choice.options {
                    map.serialize_entry("options", options)?;
                }
            }
            LineType::Selection(selection) => {
                map.serialize_entry(key, &selection.items)?;
                if let Some(options) = &selection.options {
                    map.serialize_entry("options", options)?;
                }
            }
            LineType::Input(input) => {
                map.serialize_entry(key, &input.message.texts)?;
                if let Some(owner) = &input.message.owner {
                    map.serialize_entry("owner", owner)?;
                }
                if let Some(options) = input.options_to_write() {
                    map.serialize_entry("options", &options)?;
                }
            }
            LineType::Set(set) => map.serialize_entry(key, set)?,
            LineType::Compute(compute) => map.serialize_entry(key, compute)?,
            LineType::Goto(goto) => map.serialize_entry(key, goto)?,
            LineType::Call(call) => {
                map.serialize_entry(key, &call.target)?;
                if !call.args.is_empty() {
                    map.serialize_entry("args", &call.args)?;
                }
            }
            LineType::Emit(call) | LineType::Await(call) => {
                map.serialize_entry(key, &call.event)?;
                if !call.args.is_empty() {
                    map.serialize_entry("args", &call.args)?;
                }
            }
            LineType::Wait(wait) => map.serialize_entry(key, wait)?,
            LineType::Return(r#return) => map.serialize_entry(key, r#return)?,
            LineType::Exit(exit) => map.serialize_entry(key, exit)?,
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Line {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_map(LineVisitor)
    }
}

/// Reads a line's keys into a [`RawLine`], which then makes the [`Line`].
///
/// Every value is read straight from the file as the type it is, so an error in it is placed
/// at the value, and a key written twice inside it is found. The one exception is `options`
/// written before the kind's key: which type it is depends on the kind, so it is kept as
/// [`Buffered`] until the kind is known.
struct LineVisitor;

impl<'de> de::Visitor<'de> for LineVisitor {
    type Value = Line;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("a map representing a Line")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: de::MapAccess<'de>,
    {
        let mut raw = RawLine::default();
        while let Some(key) = map.next_key::<String>()? {
            if let Some(kind) = LineKind::from_key(&key) {
                if let Some(present) = &raw.r#type {
                    let present = present.kind();
                    let msg = format!("mutually exclusive keys present: '{present}' and '{kind}'");
                    return Err(de::Error::custom(msg));
                }
                raw.r#type = Some(read_kind_value(kind, &mut map)?);
                continue;
            }
            match key.as_str() {
                "id" => read_once(&mut map, &mut raw.id, "id", |map| {
                    next_string_value(map, "id")
                })?,
                "if" => read_once(&mut map, &mut raw.r#if, "if", |map| {
                    next_string_value(map, "if")
                })?,
                "owner" => read_once(&mut map, &mut raw.owner, "owner", |map| map.next_value())?,
                // Whether the line takes `args` is checked once its kind is known.
                "args" => read_once(&mut map, &mut raw.args, "args", |map| {
                    map.next_value_seed(strict::NotNull::new())
                })?,
                "options" => {
                    if raw.options_written {
                        return Err(de::Error::custom("duplicate 'options' key found"));
                    }
                    raw.options_written = true;
                    match &mut raw.r#type {
                        // The kind is known: read the options straight into its line.
                        Some(r#type) => {
                            check_options_allowed(r#type.kind())?;
                            map.next_value_seed(OptionsSeed(r#type))?;
                        }
                        None => raw.buffered_options = Some(map.next_value()?),
                    }
                }
                _ => return Err(de::Error::custom(format!("unexpected key: {key}"))),
            }
        }
        raw.into_line()
    }
}

/// Reads the value of `key` into `slot`, unless `key` was read already.
fn read_once<'de, A, T>(
    map: &mut A,
    slot: &mut Option<T>,
    key: &str,
    read: impl FnOnce(&mut A) -> Result<T, A::Error>,
) -> Result<(), A::Error>
where
    A: de::MapAccess<'de>,
{
    if slot.is_some() {
        return Err(de::Error::custom(format!("duplicate '{key}' key found")));
    }
    *slot = Some(read(map)?);
    Ok(())
}

/// Reads the value of `key` as a string, then makes a `T` from it; an error in making it is
/// the line's, as `T`'s message names `key` itself.
///
/// Only a real string is read: YAML's unquoted `true` or `1` is not taken as its text, which
/// the schema rejects.
fn next_string_value<'de, A, T>(map: &mut A, key: &str) -> Result<T, A::Error>
where
    A: de::MapAccess<'de>,
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    let s: String = map.next_value_seed(StringOf(Some(key)))?;
    s.parse().map_err(de::Error::custom)
}

/// Reads the value of a kind's key, and makes the line type of `kind` from it, without
/// `owner` or `options`: they are set by [`RawLine::into_line`], or by [`OptionsSeed`] once
/// the line type is made.
fn read_kind_value<'de, A>(kind: LineKind, map: &mut A) -> Result<LineType, A::Error>
where
    A: de::MapAccess<'de>,
{
    Ok(match kind {
        LineKind::Message => LineType::Message(Message {
            texts: map.next_value()?,
            owner: None,
            options: None,
        }),
        LineKind::Confirm => LineType::Confirm(Confirm {
            message: Message {
                texts: map.next_value()?,
                owner: None,
                options: None,
            },
            options: None,
        }),
        LineKind::Choice => LineType::Choice(Box::new(Choice {
            items: map.next_value()?,
            options: None,
        })),
        LineKind::Selection => LineType::Selection(Box::new(Selection {
            items: map.next_value()?,
            options: None,
        })),
        LineKind::Input => LineType::Input(Box::new(Input {
            message: Message {
                texts: map.next_value()?,
                owner: None,
                options: None,
            },
            options: None,
        })),
        LineKind::Set => LineType::Set(map.next_value()?),
        LineKind::Compute => LineType::Compute(map.next_value()?),
        LineKind::Goto => LineType::Goto(map.next_value()?),
        LineKind::Call => LineType::Call(Call {
            target: map.next_value()?,
            args: CallArgs::default(),
        }),
        LineKind::Emit => LineType::Emit(EventCall {
            event: next_string_value(map, kind.key())?,
            args: CallArgs::default(),
        }),
        LineKind::Await => LineType::Await(EventCall {
            event: next_string_value(map, kind.key())?,
            args: CallArgs::default(),
        }),
        LineKind::Wait => LineType::Wait(map.next_value()?),
        LineKind::Return => LineType::Return(map.next_value()?),
        LineKind::Exit => LineType::Exit(map.next_value()?),
    })
}

/// A line's keys as read, before they are checked against each other and made into a [`Line`].
#[derive(Default)]
struct RawLine {
    id: Option<LineId>,
    r#if: Option<LineIf>,
    /// The line type, made from the kind's key and its value, with `options` if they came
    /// after it.
    r#type: Option<LineType>,
    owner: Option<Owner>,
    /// `args`, for the kinds that take them.
    args: Option<CallArgs>,
    /// Whether `options` was written, wherever its value went.
    options_written: bool,
    /// `options` written before the kind's key, to be read once the kind is known.
    buffered_options: Option<Buffered>,
}

impl RawLine {
    /// Checks that there is a kind and that `owner` and `options` go with it, then makes the
    /// line.
    fn into_line<E: de::Error>(self) -> Result<Line, E> {
        let RawLine {
            id,
            r#if,
            r#type,
            owner,
            args,
            options_written: _,
            buffered_options,
        } = self;
        let Some(mut r#type) = r#type else {
            let kinds = quoted_kinds(|_| true);
            return Err(E::custom(format!("one of {kinds} must be present")));
        };
        let kind = r#type.kind();
        if owner.is_some() && !kind.allows_owner() {
            let kinds = quoted_kinds(LineKind::allows_owner);
            return Err(E::custom(format!(
                "'owner' can only be used with {kinds}, not with '{kind}'"
            )));
        }
        if args.is_some() && !kind.allows_args() {
            let kinds = quoted_kinds(LineKind::allows_args);
            return Err(E::custom(format!(
                "'args' can only be used with {kinds}, not with '{kind}'"
            )));
        }
        if let Some(buffered) = buffered_options {
            check_options_allowed(kind)?;
            read_buffered_options(buffered, &mut r#type)?;
        }
        match &mut r#type {
            LineType::Message(message) => message.owner = owner,
            LineType::Confirm(confirm) => confirm.message.owner = owner,
            LineType::Input(input) => input.message.owner = owner,
            LineType::Call(call) => call.args = args.unwrap_or_default(),
            LineType::Emit(call) | LineType::Await(call) => {
                call.args = args.unwrap_or_default();
            }
            _ => {}
        }
        Ok(Line { id, r#if, r#type })
    }
}

/// An error unless a line of `kind` may have `options`.
fn check_options_allowed<E: de::Error>(kind: LineKind) -> Result<(), E> {
    if kind.allows_options() {
        return Ok(());
    }
    let kinds = quoted_kinds(LineKind::allows_options);
    Err(E::custom(format!(
        "'options' can only be used with {kinds}, not with '{kind}'"
    )))
}

/// The keys of the kinds `filter` keeps, quoted, as in `'message', 'confirm' or 'choice'`.
fn quoted_kinds(filter: impl Fn(LineKind) -> bool) -> String {
    let keys: Vec<String> = LineKind::ALL
        .into_iter()
        .filter(|kind| filter(*kind))
        .map(|kind| format!("'{kind}'"))
        .collect();
    match keys.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// Reads a line's `options` into its line type, as the type of options its kind takes.
struct OptionsSeed<'a>(&'a mut LineType);

impl<'de> DeserializeSeed<'de> for OptionsSeed<'_> {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<(), D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        match self.0 {
            LineType::Message(message) => {
                message.options = Some(strict::not_null(deserializer)?);
            }
            LineType::Confirm(confirm) => {
                confirm.set_options(strict::not_null::<_, ConfirmLineOptions>(deserializer)?);
            }
            LineType::Choice(choice) => {
                choice.options = Some(strict::not_null(deserializer)?);
            }
            LineType::Selection(selection) => {
                selection.options = Some(strict::not_null(deserializer)?);
            }
            LineType::Input(input) => {
                input.set_options(strict::not_null::<_, InputLineOptions>(deserializer)?);
            }
            other => check_options_allowed(other.kind())?,
        }
        Ok(())
    }
}

/// Reads `options` kept as [`Buffered`] into `r#type`.
///
/// A buffered value keeps no place in the file: an error from it is placed only at the start
/// of the line. So the error says where in the line it happened, as in
/// `options.speed: invalid type: ...`.
fn read_buffered_options<E: de::Error>(buffered: Buffered, r#type: &mut LineType) -> Result<(), E> {
    let mut track = serde_path_to_error::Track::new();
    let deserializer = serde_path_to_error::Deserializer::new(
        IntoDeserializer::<E>::into_deserializer(buffered),
        &mut track,
    );
    OptionsSeed(r#type)
        .deserialize(deserializer)
        .map_err(|error| {
            let place = match track.path().to_string().as_str() {
                "." => "options".to_owned(),
                p if p.starts_with('[') => format!("options{p}"),
                p => format!("options.{p}"),
            };
            E::custom(format!("{place}: {error}"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[track_caller]
    fn parse(yaml: &str) -> Line {
        serde_yaml::from_str(yaml).unwrap_or_else(|error| panic!("{yaml:?}: {error}"))
    }

    fn write(line: &Line) -> String {
        serde_yaml::to_string(line).unwrap()
    }

    /// `yaml` is read, and written back as it is.
    #[track_caller]
    fn assert_round_trip(yaml: &str) {
        assert_eq!(write(&parse(yaml)), yaml, "{yaml:?}");
    }

    /// Reading `yaml` fails with an error whose message contains `expected`.
    #[track_caller]
    fn assert_error(yaml: &str, expected: &str) {
        let Err(error) = serde_yaml::from_str::<Line>(yaml) else {
            panic!("{yaml:?} was read, but should fail with {expected:?}");
        };
        let error = error.to_string();
        assert!(error.contains(expected), "{yaml:?}: {error}");
    }

    #[test]
    fn if_and_id_must_be_strings() {
        for (yaml, expected) in [
            (
                "if: true\nreturn: x",
                "'if' must be a string, but it is the boolean true",
            ),
            (
                "if: 1\nreturn: x",
                "'if' must be a string, but it is the number 1",
            ),
            ("if: ~\nreturn: x", "'if' must be a string, but it is null"),
            (
                "id: false\nreturn: x",
                "'id' must be a string, but it is the boolean false",
            ),
        ] {
            assert_error(yaml, expected);
        }

        let line = parse("id: 'true'\nif: 'true'\nreturn: x");
        assert_eq!(line.id.unwrap().as_str(), "true");
        assert_eq!(line.r#if.unwrap().as_str(), "true");
    }

    #[test]
    fn value_errors_say_where_in_the_line() {
        for (yaml, expected) in [
            (
                "message: hi\noptions:\n  speed: fast\n",
                "options.speed: invalid type: string \"fast\", expected f32",
            ),
            (
                "confirm: OK?\noptions:\n  message:\n    speed: fast\n",
                "options.message.speed: invalid type",
            ),
            (
                "choice: [a, b]\noptions:\n  message:\n    texts: [x]\n",
                "options.message.texts: invalid type",
            ),
            (
                "choice: [Foo]\noptions:\n  timout: 3\n",
                "options: unknown field `timout`, expected one of `message`, `items`, `call`, `args`, `default`, `timeout` at line 3 column 3",
            ),
            (
                "choice: [a, 1]\n",
                "choice[1]: invalid type: integer `1`, expected a text",
            ),
            // `owner` is read straight from the YAML, so the error is placed at its value.
            (
                "message: hi\nowner: -1\n",
                "owner: invalid type: integer `-1`, expected u8 at line 2 column 8",
            ),
            (
                "message:\n  en: [a]\n",
                "message.en: expected a string, but it is a list at line 2",
            ),
            (
                "exit: 300\n",
                "exit: an exit code must be an integer from 0 to 255",
            ),
        ] {
            assert_error(yaml, expected);
        }
    }

    #[test]
    fn options_before_the_kind_are_read_once_it_is_known() {
        let before = parse("options:\n  speed: 2.0\nowner: 0\nmessage: hi\n");
        let after = parse("message: hi\nowner: 0\noptions:\n  speed: 2.0\n");
        assert_eq!(before, after);

        let before = parse("options:\n  kind: system\nmessage: hi\n");
        let after = parse("message: hi\noptions:\n  kind: system\n");
        assert_eq!(before, after);

        let before = parse("options:\n  message:\n    speed: 2.0\nconfirm: OK?\n");
        let after = parse("confirm: OK?\noptions:\n  message:\n    speed: 2.0\n");
        assert_eq!(before, after);

        for (yaml, expected) in [
            (
                "options:\n  speed: fast\nmessage: hi\n",
                "options.speed: invalid type: string \"fast\", expected f32",
            ),
            (
                "options:\n  message:\n    speed: fast\nconfirm: OK?\n",
                "options.message.speed: invalid type",
            ),
            (
                "options:\nmessage: hi\n",
                "options: a key that is written must have a value",
            ),
        ] {
            assert_error(yaml, expected);
        }
    }

    #[test]
    fn keys_written_twice_inside_a_value_are_rejected() {
        for (yaml, expected) in [
            ("choice:\n  a: x\n  a: y\n", "duplicate item key: a"),
            (
                "message:\n  en: a\n  en: b\n",
                "language `en` is given twice",
            ),
            (
                "message: a\noptions:\n  speed: 1\n  speed: 2\n",
                "duplicate field `speed`",
            ),
            (
                "options:\n  speed: 1\n  speed: 2\nmessage: a\n",
                "duplicate field `speed`",
            ),
            (
                "message: a\noptions:\n  font:\n    size: 1\n    size: 2\n",
                "duplicate field `size`",
            ),
            (
                "confirm: a\noptions:\n  response: {yes: y, no: n, no: m}\n",
                "duplicate field `no`",
            ),
            (
                "choice: [a]\noptions:\n  message:\n    texts: t\n    texts: u\n",
                "duplicate field `texts`",
            ),
        ] {
            assert_error(yaml, expected);
        }
    }

    #[test]
    fn return_numbers_are_read_as_javascript_writes_them() {
        for (yaml, expression) in [
            ("return: .inf\n", "Infinity"),
            ("return: -.inf\n", "-Infinity"),
            ("return: .nan\n", "NaN"),
            ("return: 1.5\n", "1.5"),
            ("return: null\n", "undefined"),
        ] {
            let LineType::Return(r#return) = parse(yaml).r#type else {
                panic!("not a return line");
            };
            assert_eq!(r#return.expression.as_str(), expression, "{yaml:?}");
            assert_round_trip(yaml);
        }
    }

    #[test]
    fn key_errors_name_the_kinds() {
        for (yaml, expected) in [
            (
                "id: a\n",
                "one of 'message', 'confirm', 'choice', 'selection', 'input', 'set', 'compute', 'goto', 'call', 'emit', 'await', 'wait', 'return' or 'exit' must be present",
            ),
            (
                "return: x\ngoto: 0\n",
                "mutually exclusive keys present: 'return' and 'goto'",
            ),
            // Whichever comes first, `owner` or `options` and the kind's key, the error is the
            // same.
            (
                "return: x\nowner: 0\n",
                "'owner' can only be used with 'message', 'confirm' or 'input', not with 'return'",
            ),
            (
                "owner: 0\nreturn: x\n",
                "'owner' can only be used with 'message', 'confirm' or 'input', not with 'return'",
            ),
            (
                "return: x\noptions: {}\n",
                "'options' can only be used with 'message', 'confirm', 'choice', 'selection' or 'input', not with 'return'",
            ),
            (
                "options: {}\ngoto: 0\n",
                "'options' can only be used with 'message', 'confirm', 'choice', 'selection' or 'input', not with 'goto'",
            ),
            ("return: x\nwhen: y\n", "unexpected key: when"),
        ] {
            assert_error(yaml, expected);
        }
    }

    #[test]
    fn each_key_may_be_written_once() {
        for (yaml, key) in [
            ("id: a\nid: b\nreturn: x\n", "id"),
            ("if: a\nif: b\nreturn: x\n", "if"),
            ("message: a\nowner: 0\nowner: 1\n", "owner"),
            ("message: a\noptions: {}\noptions: {}\n", "options"),
        ] {
            assert_error(yaml, &format!("duplicate '{key}' key found"));
        }
    }

    #[test]
    fn keys_are_written_in_the_order_they_are_documented() {
        assert_round_trip(
            "id: q\nif: x\nconfirm: OK?\nowner: 1\noptions:\n  response:\n    yes: Y\n    no: N\n",
        );
        assert_eq!(
            write(&parse("options: {}\nchoice: [a]\nif: x\nid: q\n")),
            "id: q\nif: x\nchoice:\n- a\noptions: {}\n"
        );
    }

    #[test]
    fn each_kind_round_trips() {
        for yaml in [
            "message: Hello, world.\n",
            "set:\n  gold: gold - 30\n  bag.potion: 1.0\n",
            "compute: some_expression_here\n",
            "goto: 1\n",
            "goto: line_id_123\n",
            "goto: 3000000000\n",
            "goto: _x\n",
            "goto: ${x}\n",
            "call: some_node\n",
            "return: true\n",
            "return: null\n",
            "exit: 0\n",
            "exit: 'true ? 0 : 1'\n",
        ] {
            assert_round_trip(yaml);
        }
    }

    #[test]
    fn quoted_goto_index_is_written_as_number() {
        for (yaml, expected) in [("goto: '1'\n", "goto: 1\n"), ("goto: '0'\n", "goto: 0\n")] {
            assert_eq!(write(&parse(yaml)), expected);
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn message_round_trips() {
        let yaml = r#"
message:
  en: Hello world.
  ja: こんにちは、世界。
owner: 1
options:
  face_tag: happy
  speed: 1.0
  listeners:
  - 1
"#
        .trim_start();
        assert_round_trip(yaml);

        let LineType::Message(message) = parse(yaml).r#type else {
            panic!("not a message line");
        };
        assert_eq!(message.owner(), Some(Owner::new(1)));
        assert!(message.options.is_some());
    }

    #[test]
    fn system_message_round_trips() {
        let yaml = "message: Saved.\noptions:\n  kind: system\n";
        assert_round_trip(yaml);

        let LineType::Message(message) = parse(yaml).r#type else {
            panic!("not a message line");
        };
        assert_eq!(message.kind(), MessageKind::System);
        assert!(message.is_system());
        assert!(!parse("message: hi\n").r#type.message().unwrap().is_system());
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "multilingual texts")]
    fn message_without_owner_round_trips() {
        let yaml = r#"
message:
  en: Hello world.
  ja: こんにちは、世界。
"#
        .trim_start();
        assert_round_trip(yaml);

        let LineType::Message(message) = parse(yaml).r#type else {
            panic!("not a message line");
        };
        assert_eq!(message.owner(), None);
    }

    #[test]
    fn omitted_owner_is_no_speaker_not_owner_zero() {
        let omitted = parse("message: hi\n");
        let explicit = parse("message: hi\nowner: 0\n");
        assert_ne!(omitted, explicit);
        assert_eq!(write(&omitted), "message: hi\n");
        assert_eq!(write(&explicit), "message: hi\nowner: 0\n");
    }

    #[test]
    fn choice_round_trips() {
        let yaml = r#"
choice:
- Text1
- Text2
options:
  message:
    texts: This is a choice.
    options:
      speed: 1.0
  items:
    '0':
      if: gold > 10
      enabled: '!sold'
  default: '1'
  timeout: 10.0
"#
        .trim_start();
        assert_round_trip(yaml);

        let LineType::Choice(choice) = parse(yaml).r#type else {
            panic!("not a choice line");
        };
        let options = choice.options.unwrap();
        assert_eq!(options.default.unwrap().as_str(), "1");
        assert_eq!(
            options.timeout.map(Timeout::as_duration),
            Some(Duration::from_secs(10))
        );
        assert!(options.message.is_some());
    }

    #[test]
    fn choice_calls_round_trip() {
        let yaml = r#"
choice:
  a: A
  b: B
  c: C
options:
  items:
    b:
      enabled: gold > 1
      call: other
      args:
        n: 1.0
    c:
      call: false
  call: ${self.selected}
  args:
    key: self.selected
"#
        .trim_start();
        assert_round_trip(yaml);

        let LineType::Choice(choice) = parse(yaml).r#type else {
            panic!("not a choice line");
        };
        let target = |key: &str| {
            let call = choice.call(&key.parse().unwrap());
            call.map(|call| call.target.to_string())
        };
        assert_eq!(target("a").as_deref(), Some("${self.selected}"));
        assert_eq!(target("b").as_deref(), Some("other"));
        assert_eq!(target("c"), None);
        assert_eq!(choice.calls().count(), 2);

        // Also when `options` comes first, and so is buffered.
        let first = "options:\n  call: a\n  items: { '0': { call: false } }\nchoice: [A, B]\n";
        let last = "choice: [A, B]\noptions:\n  call: a\n  items: { '0': { call: false } }\n";
        assert_eq!(parse(first), parse(last));
    }

    #[test]
    fn selection_round_trips() {
        let yaml = r#"
selection:
  sword: Sword
  shield: Shield
options:
  message:
    texts: Pick.
  initial:
  - shield
  min: 1
  max: 2
"#
        .trim_start();
        assert_round_trip(yaml);
        // Options written before the kind's key are read the same.
        let options_first = "options:\n  max: 1\nselection: [a, b]\n";
        let LineType::Selection(selection) = parse(options_first).r#type else {
            panic!("not a selection line");
        };
        assert_eq!((selection.min(), selection.max()), (0, Some(1)));

        let LineType::Selection(selection) = parse(yaml).r#type else {
            panic!("not a selection line");
        };
        assert_eq!(selection.initial().len(), 1);
        assert_eq!(selection.initial()[0].0.as_str(), "shield");
        assert_eq!(selection.initial()[0].1, 1);
        assert_eq!((selection.min(), selection.max()), (1, Some(2)));
        assert!(selection.message().is_some());

        let LineType::Selection(selection) = parse("selection: [a, b, c]\n").r#type else {
            panic!("not a selection line");
        };
        assert!(selection.initial().is_empty());
        assert_eq!((selection.min(), selection.max()), (0, Some(3)));
        assert!(!selection.has_quantity());
        let a = "0".parse().unwrap();
        assert_eq!(
            selection.quantity_bounds(&a),
            QuantityBounds::SELECTED_OR_NOT
        );
    }

    #[test]
    fn choice_items_may_be_an_expression() {
        let yaml = r#"
choice: 'quests.map(quest => ({ key: quest.id, text: quest.title }))'
options:
  default: later
  timeout: 5.0
"#
        .trim_start();
        assert_round_trip(yaml);
        let LineType::Choice(choice) = parse(yaml).r#type else {
            panic!("not a choice line");
        };
        assert!(matches!(choice.items, Items::Expression(_)));
        let error = serde_yaml::from_str::<Line>("choice: 3")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("a list or a map of items, or a string of JavaScript"),
            "{error}"
        );
    }

    #[test]
    fn selection_items_may_be_an_expression() {
        let yaml = r#"
selection: 'inventory.map(item => ({ key: item.id, text: item.name, min: -item.count, max: 0 }))'
options:
  quantity: {}
  min: 1
"#
        .trim_start();
        assert_round_trip(yaml);
        let LineType::Selection(selection) = parse(yaml).r#type else {
            panic!("not a selection line");
        };
        assert!(matches!(selection.items, Items::Expression(_)));
        assert!(selection.items.fixed().is_none());
        // The count is known only once it is evaluated.
        assert_eq!((selection.min(), selection.max()), (1, None));

        for (yaml, expected) in [
            ("selection: ''", "JavaScript code must not be empty"),
            ("selection: 'a; b'", "JavaScript syntax error"),
            (
                "selection: 3",
                "a list or a map of items, or a string of JavaScript",
            ),
        ] {
            let error = serde_yaml::from_str::<Line>(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml}: {error}");
        }
    }

    #[test]
    fn selection_with_quantity_round_trips() {
        let yaml = r#"
selection:
  potion: Potion
  ether: Ether
options:
  quantity:
    min: -20
    max: 20
    items:
      ether:
        min: 0
        max: 5
  initial:
    potion: -3
    ether: 0
"#
        .trim_start();
        assert_round_trip(yaml);

        let LineType::Selection(selection) = parse(yaml).r#type else {
            panic!("not a selection line");
        };
        assert!(selection.has_quantity());
        let potion = "potion".parse().unwrap();
        let ether = "ether".parse().unwrap();
        assert_eq!(
            selection.quantity_bounds(&potion).fixed().unwrap(),
            QuantityRange { min: -20, max: 20 }
        );
        assert_eq!(
            selection.quantity_bounds(&ether).fixed().unwrap(),
            QuantityRange { min: 0, max: 5 }
        );
        // A quantity of 0 selects nothing.
        assert_eq!(selection.initial(), vec![(&potion, -3)]);
    }
}
