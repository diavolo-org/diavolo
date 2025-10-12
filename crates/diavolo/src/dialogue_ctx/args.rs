use crate::args_state::ArgsState;

use std::ops::Deref;

/// Raw args given by the host, not yet validated against the dialogue's `args` schema.
#[derive(Debug)]
pub(crate) struct Args(serde_json::Value);

impl Deref for Args {
    type Target = serde_json::Value;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Args {
    pub(crate) fn new(args: serde_json::Value) -> Self {
        Self(args)
    }

    /// Checks the args against the dialogue's declaration and builds the runtime state.
    ///
    /// The args must be a JSON object giving a value of the declared type to every declared
    /// arg, and nothing else.
    pub(crate) fn try_to_parsed(
        &self,
        dialogue_args: &dialogue::Args,
    ) -> Result<ArgsState, Box<dyn std::error::Error>> {
        let map = self.0.as_object().ok_or("args must be a JSON object")?;
        if let Some(key) = map
            .keys()
            .find(|key| !dialogue_args.contains_key(key.as_str()))
        {
            return Err(format!("arg '{key}' is not defined").into());
        }

        let mut state = ArgsState::default();
        for (name, arg_var) in dialogue_args.iter() {
            let value = map
                .get(name.as_str())
                .ok_or_else(|| format!("arg '{}' is not given", name.as_str()))?;
            state.insert(name.as_str().to_owned(), *arg_var, value)?;
        }
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ArgValue;
    use serde_json::json;

    fn declared() -> dialogue::Args {
        let dialogue: dialogue::Dialogue =
            "args:\n  gold: mut integer\n  name: string\nnodes:\n  main: []\n"
                .parse()
                .unwrap();
        dialogue.into_parts().args
    }

    fn parse(args: serde_json::Value) -> Result<ArgsState, String> {
        Args::new(args)
            .try_to_parsed(&declared())
            .map_err(|e| e.to_string())
    }

    #[test]
    fn args_are_read_in_declaration_order() {
        let state = parse(json!({"name": "a", "gold": 5.0})).unwrap();
        let values: Vec<_> = state.iter().collect();
        assert_eq!(
            values,
            [
                ("gold", &ArgValue::Integer(5)),
                ("name", &ArgValue::from("a"))
            ]
        );
    }

    #[test]
    fn args_not_matching_the_declaration_are_rejected() {
        let cases = [
            (json!([1]), "args must be a JSON object"),
            (json!({"gold": 1}), "arg 'name' is not given"),
            (
                json!({"gold": 1, "name": "a", "hp": 1}),
                "arg 'hp' is not defined",
            ),
            (
                json!({"gold": 1.5, "name": "a"}),
                "arg 'gold' expects a safe integer, got 1.5",
            ),
            (
                json!({"gold": 1, "name": null}),
                "arg 'name' expects a string, got null",
            ),
        ];
        for (args, expected) in cases {
            assert_eq!(
                parse(args.clone()).err().as_deref(),
                Some(expected),
                "{args}"
            );
        }
    }
}
