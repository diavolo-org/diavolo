use crate::dialogue::ident::{IDENT_RULE, ident_newtype};

ident_newtype! {
    /// The name of a line, given by `id` in a dialogue file and unique within its node.
    ///
    /// An id follows the rule for every name in a dialogue file: it starts with an ASCII letter
    /// or `_`, and goes on with ASCII letters, digits or `_` (`^[A-Za-z_][A-Za-z0-9_]*$`). Such
    /// a name is a JavaScript identifier, so every line can be reached as `lines.<id>` in
    /// expressions. Since an id cannot start with a digit, it is never read as a line index by
    /// `goto` or `lines[...]`. Every way to make one from a string checks this.
    pub struct LineId(Ident);
    error = ParseLineIdError;
}

/// Why a string cannot be a [`LineId`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseLineIdError {
    #[error("line id must not be empty")]
    Empty,
    #[error("line id '{0}' is not an identifier: {rule}", rule = IDENT_RULE)]
    NotIdentifier(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_accepted() {
        let ids = [
            "a",
            "choice_a",
            "line_id_123",
            "q1",
            "_",
            "_a",
            "Top",
            "if",
            "next",
        ];
        for id in ids {
            let line_id: LineId = id.parse().unwrap_or_else(|e| panic!("{id:?}: {e}"));
            assert_eq!(line_id.as_ref(), id);
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names that are refused")]
    fn empty_ids_and_non_identifiers_are_rejected() {
        assert_eq!("".parse::<LineId>(), Err(ParseLineIdError::Empty));
        let ids = [
            "0",
            "1",
            "007",
            "+1",
            "-1",
            "1.5",
            "1a",
            "step-2",
            "a.b",
            "x 2",
            " a",
            "a/b",
            "a:b",
            "#a",
            "@a",
            "a!",
            "a?",
            "+",
            "'a'",
            "a(b)",
            "😀",
            "a😀",
            "１",
            "$",
            "$a",
            "a$",
            "選択肢",
            "購入確認2",
            "café",
        ];
        for id in ids {
            assert_eq!(
                id.parse::<LineId>(),
                Err(ParseLineIdError::NotIdentifier(id.to_owned())),
                "{id:?}"
            );
        }
    }

    #[test]
    fn behaves_as_its_string() {
        let line_id: LineId = "top".parse().unwrap();
        assert_eq!(line_id.as_str(), "top");
        assert_eq!(line_id.to_string(), "top");
        assert_eq!(line_id, *"top");
        assert_eq!(line_id, "top");
        assert_ne!(line_id, "other");

        let map: std::collections::HashMap<LineId, u8> = [(line_id, 1)].into();
        assert_eq!(map.get("top"), Some(&1));
        assert_eq!(map.get("other"), None);
    }

    #[test]
    fn deserializing_checks_the_id() {
        let line_id: LineId = serde_yaml::from_str("top").unwrap();
        assert_eq!(line_id.as_ref(), "top");
        assert_eq!(serde_yaml::to_string(&line_id).unwrap(), "top\n");

        let error = serde_yaml::from_str::<LineId>("'1'").unwrap_err();
        assert!(
            error.to_string().contains("is not an identifier"),
            "{error}"
        );
        let error = serde_yaml::from_str::<LineId>("''").unwrap_err();
        assert!(error.to_string().contains("must not be empty"), "{error}");
    }
}
