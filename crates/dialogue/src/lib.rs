mod dialogue;

// The crate's public API: every public item is listed here, and only here. A `pub` item a
// module does not get listed is not reachable from outside, which `unreachable_pub` reports.

pub use dialogue::actor_info::{ActorCount, ActorInfo};
pub use dialogue::args::{
    ArgName, ArgType, ArgVar, Args, ArgsIter, DuplicateArgError, Mutability, ParseArgNameError,
    ParseArgTypeError, ParseArgVarError,
};
pub use dialogue::dialogue_name::DialogueName;
pub use dialogue::hidden_char::{HiddenChar, find_hidden_in_name};
pub use dialogue::ident::{Ident, ParseIdentError};
pub use dialogue::js::names::{JS_BUILTIN_GLOBALS, JS_RESERVED_WORDS, RUNTIME_GLOBALS};
pub use dialogue::line::{
    Call, CallTarget, Choice, ChoiceKey, ChoiceOptions, ChoiceTexts, Confirm, ConfirmOptions,
    ConfirmResponse, EmptyChoiceTextsError, Eval, Exit, ExitValue, FontProperties, Goto,
    GotoTarget, GotoValue, Listeners, Message, MessageKind, MessageOptions, Owner,
    ParseChoiceKeyError, ParseGotoTargetError, Return, Timeout, TypingSpeedFactor,
};
pub use dialogue::line::{
    JsExpression, JsScript, Line, LineId, LineIf, LineKind, LineType, ParseJsCodeError,
    ParseLineIdError, ParseLineIfError,
};
pub use dialogue::line_location::LineLocation;
pub use dialogue::name::{Name, ParseNameError};
pub use dialogue::node::Node;
pub use dialogue::node_key::{NodeKey, ParseNodeKeyError};
pub use dialogue::nodes::{Nodes, NodesError};
pub use dialogue::texts::{
    LangMap, LangMapError, LangTexts, LangTextsError, LiteralText, ParseTextError, TemplateText,
    Text, Texts, fallback_language, lookup, lookup_ranges,
};
pub use dialogue::{
    Dialogue, DialogueParts, ParseDialogueError, SourcePosition, ValidationError,
    ValidationErrorKind, ValidationErrors,
};
