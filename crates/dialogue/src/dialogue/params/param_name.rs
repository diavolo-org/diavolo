use crate::dialogue::ident::{IDENT_RULE, Ident, ident_newtype};
use crate::dialogue::js::names::{JS_BUILTIN_GLOBALS, JS_RESERVED_WORDS, RUNTIME_GLOBALS};

ident_newtype! {
    /// The name of a param, a key of `params` in a dialogue file.
    ///
    /// The runner makes every param a global variable of the dialogue's JavaScript context, so a
    /// name must be usable as one. It follows the rule for every name in a dialogue file (as for
    /// [`LineId`](crate::LineId): it starts with an ASCII letter or `_`, and goes on with ASCII
    /// letters, digits or `_`), and it is not a reserved word ([`JS_RESERVED_WORDS`]), a global
    /// the runner defines ([`RUNTIME_GLOBALS`]) or a built-in global ([`JS_BUILTIN_GLOBALS`]).
    /// Every way to make one from a string checks this.
    pub struct ParamName(Ident);
    error = ParseParamNameError;
    check = check_free_variable;
}

/// Why a string cannot be a [`ParamName`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseParamNameError {
    #[error("param name must not be empty")]
    Empty,
    #[error("param name '{0}' is not an identifier: {rule}", rule = IDENT_RULE)]
    NotIdentifier(String),
    #[error("param name '{0}' is a JavaScript reserved word")]
    ReservedWord(String),
    #[error("param name '{0}' is already a global variable of the dialogue's JavaScript context")]
    Global(String),
}

/// Checks that `ident` is free to use as a global variable: not a reserved word, a global the
/// runner defines or a built-in global.
fn check_free_variable(ident: Ident) -> Result<Ident, ParseParamNameError> {
    let name = ident.as_str();
    if JS_RESERVED_WORDS.contains(&name) {
        Err(ParseParamNameError::ReservedWord(ident.into_inner()))
    } else if RUNTIME_GLOBALS.contains(&name) || JS_BUILTIN_GLOBALS.contains(&name) {
        Err(ParseParamNameError::Global(ident.into_inner()))
    } else {
        Ok(ident)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_accepted() {
        let names = [
            "a",
            "gold",
            "player_name",
            "hp2",
            "_",
            "_a",
            "Gold",
            "async",
            "of",
            "get",
            "set",
            "arguments",
            "Lines",
            "dates",
        ];
        for name in names {
            let arg_name: ParamName = name.parse().unwrap_or_else(|e| panic!("{name:?}: {e}"));
            assert_eq!(arg_name.as_str(), name);
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names that are refused")]
    fn empty_names_and_non_identifiers_are_rejected() {
        assert_eq!("".parse::<ParamName>(), Err(ParseParamNameError::Empty));
        let names = [
            "0",
            "1a",
            "my-gold",
            "a.b",
            "x 2",
            " a",
            "a/b",
            "#a",
            "@a",
            "a!",
            "😀",
            "１",
            "$",
            "$a",
            "a$",
            "所持金",
            "café",
        ];
        for name in names {
            assert_eq!(
                name.parse::<ParamName>(),
                Err(ParseParamNameError::NotIdentifier(name.to_owned())),
                "{name:?}"
            );
        }
    }

    #[test]
    fn reserved_words_are_rejected() {
        for name in [
            "if", "class", "let", "await", "yield", "true", "null", "this",
        ] {
            assert_eq!(
                name.parse::<ParamName>(),
                Err(ParseParamNameError::ReservedWord(name.to_owned())),
                "{name:?}"
            );
        }
    }

    #[test]
    fn globals_are_rejected() {
        for name in [
            "lines",
            "self",
            "prev",
            "next",
            "realtime",
            "undefined",
            "NaN",
            "Date",
            "Math",
            "globalThis",
        ] {
            assert_eq!(
                name.parse::<ParamName>(),
                Err(ParseParamNameError::Global(name.to_owned())),
                "{name:?}"
            );
        }
    }

    #[test]
    fn behaves_as_its_string() {
        let arg_name: ParamName = "gold".parse().unwrap();
        assert_eq!(arg_name.to_string(), "gold");
        assert_eq!(arg_name, *"gold");
        assert_eq!(arg_name, "gold");
        assert_ne!(arg_name, "hp");

        let map: indexmap::IndexMap<ParamName, u8> = [(arg_name, 1)].into_iter().collect();
        assert_eq!(map.get("gold"), Some(&1));
        assert_eq!(map.get("hp"), None);
    }

    #[test]
    fn deserializing_checks_the_name() {
        let arg_name: ParamName = serde_yaml::from_str("gold").unwrap();
        assert_eq!(arg_name.as_str(), "gold");
        assert_eq!(serde_yaml::to_string(&arg_name).unwrap(), "gold\n");

        for (yaml, expected) in [
            ("''", "must not be empty"),
            ("my-gold", "is not an identifier"),
            ("'if'", "is a JavaScript reserved word"),
            ("lines", "is already a global variable"),
        ] {
            let error = serde_yaml::from_str::<ParamName>(yaml).unwrap_err();
            assert!(error.to_string().contains(expected), "{yaml}: {error}");
        }
    }
}
