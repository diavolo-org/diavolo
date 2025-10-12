use super::message::{Message, MessageOptions};
use crate::dialogue::de::strict;
use crate::dialogue::texts::Texts;

use serde::{Deserialize, Serialize};

/// A `confirm` line: a message followed by a yes/no question.
///
/// ```yaml
/// confirm: OK?          # message.texts
/// owner: 1              # message.owner
/// options:
///   response:           # options.response
///     yes: Yes
///     no: No
///   message:            # message.options
///     speed: 1.0
/// ```
///
/// The message's own options are written under `options.message`, but are kept in
/// [`Message::options`], so that the message part can be shown as any other message.
///
/// `options` is `None` when it was not written, and `Some` with no `response` when it was
/// written without one (`options: {}`, or only `options.message`), so that it serializes back
/// the same way. Equality ignores that, as [`Message`]'s does for `owner`: compare by what
/// [`Confirm::response`] gives.
#[derive(Debug, Clone)]
pub struct Confirm {
    pub message: Message,
    pub options: Option<ConfirmOptions>,
}

impl Confirm {
    /// The yes/no texts, `None` when `options.response` was not written: the player then
    /// shows its default texts.
    pub fn response(&self) -> Option<&ConfirmResponse> {
        self.options.as_ref().and_then(|o| o.response.as_ref())
    }

    /// Sets the line's `options`, as [`Line`](crate::Line) reads them: `options.message` goes
    /// to [`Message::options`], the rest to [`Confirm::options`].
    pub(in crate::dialogue::line) fn set_options(&mut self, options: ConfirmLineOptions) {
        let ConfirmLineOptions { response, message } = options;
        self.message.options = message;
        self.options = Some(ConfirmOptions { response });
    }
}

impl PartialEq for Confirm {
    fn eq(&self, other: &Self) -> bool {
        self.message == other.message && self.response() == other.response()
    }
}

impl Confirm {
    /// The value of the line's `options` key, as [`Line`](crate::Line) writes it: the
    /// response with the message's options under `message`, the reverse of
    /// [`Confirm::set_options`]. `None` when neither part has anything; `options` is written
    /// whenever either does, even if `self.options` is `None`.
    pub(in crate::dialogue::line) fn options_to_write(&self) -> Option<impl Serialize + '_> {
        #[derive(Serialize)]
        struct Options<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            response: Option<&'a ConfirmResponse>,
            #[serde(skip_serializing_if = "Option::is_none")]
            message: Option<&'a MessageOptions>,
        }

        (self.options.is_some() || self.message.options.is_some()).then(|| Options {
            response: self.response(),
            message: self.message.options.as_ref(),
        })
    }
}

/// The `options` of a `confirm` line, but for `options.message`, which goes to
/// [`Message::options`].
///
/// A line's `options` are read as [`ConfirmLineOptions`], which holds `options.message` too:
/// read on its own, `options` with a `message` key is rejected as an unknown field.
#[derive(Debug, PartialEq, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmOptions {
    /// The yes/no texts; see [`Confirm::response`].
    #[serde(default, deserialize_with = "strict::some")]
    pub response: Option<ConfirmResponse>,
}

/// The `options` of a `confirm` line as written, which [`Confirm::set_options`] splits.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::dialogue::line) struct ConfirmLineOptions {
    #[serde(default, deserialize_with = "strict::some")]
    response: Option<ConfirmResponse>,
    #[serde(default, deserialize_with = "strict::some")]
    message: Option<MessageOptions>,
}

/// The texts of a `confirm`'s two answers. Both must be written.
///
/// The runner also uses it for the texts once their expressions have been evaluated.
#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmResponse {
    pub yes: Texts,
    pub no: Texts,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogue::line::{Line, LineType};

    fn confirm(raw_line: &str) -> Confirm {
        let line: Line = serde_yaml::from_str(raw_line).unwrap();
        let LineType::Confirm(confirm) = line.r#type else {
            panic!("not a confirm: {raw_line}")
        };
        confirm
    }

    #[test]
    fn serde_confirm() {
        let raw_line = r#"
confirm: OK?
owner: 1
options:
  response:
    yes: Yes
    no: No
  message:
    speed: 1.0
"#
        .trim_start();
        let deserialized: Line = serde_yaml::from_str(raw_line).unwrap();
        let serialized = serde_yaml::to_string(&deserialized).unwrap();
        assert_eq!(serialized, raw_line);

        let raw_line = "confirm: OK?\n";
        let deserialized: Line = serde_yaml::from_str(raw_line).unwrap();
        let serialized = serde_yaml::to_string(&deserialized).unwrap();
        assert_eq!(serialized, raw_line);
    }

    #[test]
    fn serde_confirm_partial_options() {
        for raw_line in [
            "confirm: OK?\noptions:\n  response:\n    yes: Yes\n    no: No\n",
            "confirm: OK?\noptions:\n  message:\n    speed: 1.0\n",
            "confirm: OK?\noptions: {}\n",
        ] {
            let deserialized: Line = serde_yaml::from_str(raw_line).unwrap();
            let serialized = serde_yaml::to_string(&deserialized).unwrap();
            assert_eq!(serialized, raw_line);
        }
    }

    #[test]
    fn serialize_confirm_message_options_without_confirm_options() {
        let mut confirm = confirm("confirm: OK?\noptions:\n  message:\n    speed: 1.0\n");
        confirm.options = None;
        let line = Line {
            id: None,
            r#if: None,
            r#type: LineType::Confirm(confirm),
        };
        let serialized = serde_yaml::to_string(&line).unwrap();
        assert_eq!(
            serialized,
            "confirm: OK?\noptions:\n  message:\n    speed: 1.0\n"
        );
    }

    #[test]
    fn equality_ignores_how_absent_parts_are_written() {
        let plain = confirm("confirm: OK?\n");
        assert_eq!(plain, confirm("confirm: OK?\noptions: {}\n"));
        assert_eq!(plain, confirm("confirm: OK?\nowner: 0\n"));
        assert_ne!(
            plain,
            confirm("confirm: OK?\noptions:\n  response:\n    yes: Y\n    no: N\n")
        );
        assert_ne!(plain, confirm("confirm: OK?\nowner: 1\n"));
    }

    #[test]
    fn confirm_options_alone_rejects_message() {
        let error = serde_yaml::from_str::<ConfirmOptions>("message:\n  speed: 1.0\n").unwrap_err();
        assert!(
            error.to_string().contains("unknown field `message`"),
            "{error}"
        );
    }
}
