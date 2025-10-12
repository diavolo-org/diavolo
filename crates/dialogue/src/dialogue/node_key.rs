use super::ident::{IDENT_RULE, ident_newtype};

ident_newtype! {
    /// A node name, a key of `nodes` in a dialogue file.
    ///
    /// A name follows the rule for every name in a dialogue file: it starts with an ASCII letter
    /// or `_`, and goes on with ASCII letters, digits or `_` (`^[A-Za-z_][A-Za-z0-9_]*$`). So it
    /// never holds `${`, `\` or `` ` ``, which would make a `call` value a template. Every way to
    /// make one from a string checks this.
    pub struct NodeKey(Ident);
    error = ParseNodeKeyError;
}

/// Why a string cannot be a [`NodeKey`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseNodeKeyError {
    #[error("node name must not be empty")]
    Empty,
    #[error("node name '{0}' is not an identifier: {rule}", rule = IDENT_RULE)]
    NotIdentifier(String),
}

impl NodeKey {
    /// The name of the node a dialogue starts from, which every dialogue has.
    pub const MAIN: &'static str = "main";

    /// The key of the node a dialogue starts from, [`NodeKey::MAIN`].
    pub fn main() -> Self {
        NodeKey::MAIN.parse().expect("`main` is an identifier")
    }

    /// Whether this is the key of the node a dialogue starts from.
    pub fn is_main(&self) -> bool {
        self == NodeKey::MAIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_respects_padding() {
        assert_eq!(format!("{:>6}", NodeKey::main()), "  main");
    }

    #[test]
    fn identifiers_are_accepted() {
        for name in ["main", "buy_potion", "_", "Shop2", "next", "default"] {
            let node_key: NodeKey = name.parse().unwrap_or_else(|e| panic!("{name:?}: {e}"));
            assert_eq!(node_key, name);
        }
    }

    #[test]
    #[expect(clippy::non_ascii_literal, reason = "names that are refused")]
    fn empty_names_and_non_identifiers_are_rejected() {
        assert_eq!("".parse::<NodeKey>(), Err(ParseNodeKeyError::Empty));
        for name in [
            "1a", "0", "a-b", "a.b", "a b", " a", "a ", "$a", "a${b}", "a\\b", "a`b", "序章",
        ] {
            assert_eq!(
                name.parse::<NodeKey>(),
                Err(ParseNodeKeyError::NotIdentifier(name.to_owned())),
                "{name:?}"
            );
        }
    }

    #[test]
    fn deserializing_checks_the_name() {
        assert_eq!(serde_yaml::from_str::<NodeKey>("foo").unwrap(), "foo");
        for (yaml, expected) in [("''", "must not be empty"), ("a-b", "is not an identifier")] {
            let error = serde_yaml::from_str::<NodeKey>(yaml).unwrap_err();
            assert!(error.to_string().contains(expected), "{yaml}: {error}");
        }
    }
}
