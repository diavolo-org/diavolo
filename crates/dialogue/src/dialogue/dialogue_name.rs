use super::name::{Name, ParseNameError};

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// The name of a dialogue, given by `name` in a dialogue file: a [`Name`], with all its rules.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Deserialize, Serialize)]
#[serde(transparent)]
pub struct DialogueName(Name);

impl From<Name> for DialogueName {
    fn from(name: Name) -> Self {
        DialogueName(name)
    }
}

impl TryFrom<String> for DialogueName {
    type Error = ParseNameError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        Name::try_from(s).map(DialogueName)
    }
}

impl FromStr for DialogueName {
    type Err = ParseNameError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse().map(DialogueName)
    }
}

impl DialogueName {
    pub fn as_name(&self) -> &Name {
        &self.0
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for DialogueName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_str_and_display() {
        let name: DialogueName = serde_yaml::from_str("test dialogue script").unwrap();
        assert_eq!(name.as_str(), "test dialogue script");
        assert_eq!(name.to_string(), "test dialogue script");
        assert_eq!(format!("[{name:>22}]"), "[  test dialogue script]");
        assert_eq!(
            serde_yaml::to_string(&name).unwrap(),
            "test dialogue script\n"
        );
    }

    #[test]
    fn checks_as_name() {
        assert_eq!(
            " a".parse::<DialogueName>(),
            Err(ParseNameError::SurroundingWhitespace(" a".to_owned()))
        );
        assert_eq!(
            DialogueName::try_from(String::new()),
            Err(ParseNameError::Blank)
        );
        assert!(serde_yaml::from_str::<DialogueName>("''").is_err());
        assert!(serde_yaml::from_str::<DialogueName>("1").is_err());
        let name: Name = "a b".parse().unwrap();
        assert_eq!(DialogueName::from(name.clone()).as_name(), &name);
    }
}
