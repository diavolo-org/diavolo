use super::super::JsScript;

use serde::{Deserialize, Serialize};

/// An `eval` line: runs its script (often statements with side effects, such as
/// `gold -= 30`) and goes on to the next line.
///
/// It reads and writes the value of the `eval` key, the script; [`Line`](super::super::Line)
/// reads and writes the key.
#[derive(Debug, PartialEq, Eq, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Eval {
    pub script: JsScript,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserialize_reads_the_script() {
        let eval: Eval = serde_yaml::from_str("gold -= 30; bought = true").unwrap();
        assert_eq!(eval.script.as_str(), "gold -= 30; bought = true");
    }

    #[test]
    fn empty_and_blank_scripts_are_rejected() {
        for yaml in ["''", "'   '"] {
            let error = serde_yaml::from_str::<Eval>(yaml).unwrap_err().to_string();
            assert!(error.contains("must not be empty"), "{yaml:?}: {error}");
        }
    }

    #[test]
    fn serialized_script_reads_back() {
        let eval = Eval {
            script: "x = 1".parse().unwrap(),
        };
        let serialized = serde_yaml::to_string(&eval).unwrap();
        assert_eq!(serialized, "x = 1\n");
        assert_eq!(serde_yaml::from_str::<Eval>(&serialized).unwrap(), eval);
    }
}
