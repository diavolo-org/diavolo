/// JavaScript threw: the error, as text.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub(crate) struct ScriptError(String);

impl From<boa_engine::JsError> for ScriptError {
    fn from(error: boa_engine::JsError) -> Self {
        Self(error.to_string())
    }
}
