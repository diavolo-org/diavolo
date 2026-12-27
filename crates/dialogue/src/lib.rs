mod dialogue;

// The crate's public API: every public item is listed here, and only here. A `pub` item a
// module does not get listed is not reachable from outside, which `unreachable_pub` reports.

/// The names `options.face_tag` takes, from the crate [`face_tag`].
pub use face_tag::{FaceCategory, FaceTag, ParseFaceTagError};

pub use dialogue::actor_info::{ActorCount, ActorInfo};
pub use dialogue::declarations::Declarations;
pub use dialogue::dialogue_name::DialogueName;
pub use dialogue::emphases::{
    DuplicateEmphasisError, Emphases, EmphasisName, ParseEmphasisNameError,
};
pub use dialogue::events::{
    DuplicateEventError, Event, EventName, Events, MutableEventParamError, ParseEventNameError,
};
pub use dialogue::format_version::{
    FormatVersion, ParseFormatVersionError, UnsupportedVersionError,
};
pub use dialogue::hidden_char::{HiddenChar, find_hidden_in_name};
pub use dialogue::ident::{Ident, ParseIdentError};
pub use dialogue::imports::{
    DeclaredEvent, DuplicateImportError, Import, ImportName, ImportPath, ImportedContent,
    ImportedFile, Imports, ParseImportNameError, ParseImportPathError, imported_paths,
};
pub use dialogue::js::forbidden::ForbiddenJs;
pub use dialogue::js::names::{JS_BUILTIN_GLOBALS, JS_RESERVED_WORDS, RUNTIME_GLOBALS};
pub use dialogue::line::{
    Call, CallArgs, CallTarget, Choice, ChoiceOptions, ChoiceTexts, Compute, Confirm,
    ConfirmOptions, ConfirmResponse, DuplicateCallArgError, EmptyChoiceTextsError, EventCall, Exit,
    ExitValue, FontProperties, Goto, GotoTarget, GotoValue, Input, InputOptions, InputOptionsError,
    ItemCall, ItemKey, ItemOptions, ItemQuantity, Items, Keyboard, Listeners, MAX_QUANTITY,
    Message, MessageData, MessageKind, MessageOptions, Normalization, Owner, ParseGotoTargetError,
    ParseItemKeyError, ParsePatternError, Pattern, QuantityBound, QuantityBounds, QuantityOptions,
    QuantityRange, Return, Selection, SelectionInitial, SelectionOptions, SelectionOptionsError,
    Set, SetError, Timeout, TotalQuantity, TypingSpeedFactor, Wait, WaitTooShortError,
};
pub use dialogue::line::{
    JsExpression, Line, LineId, LineIf, LineKind, LineType, ParseJsCodeError, ParseLineIdError,
    ParseLineIfError,
};
pub use dialogue::line_location::{DialogueLocation, LineLocation};
pub use dialogue::load::{LoadDialogueError, LoadDialogueErrorKind};
pub use dialogue::name::{Name, ParseNameError};
pub use dialogue::node::{MutableNodeParamError, Node};
pub use dialogue::node_key::{NodeKey, ParseNodeKeyError};
pub use dialogue::nodes::{Nodes, NodesError};
pub use dialogue::params::{
    DuplicateParamError, Mutability, ParamName, ParamPath, ParamPathError, ParamType, ParamVar,
    Params, ParamsIter, ParseParamNameError, ParseParamPathError, ParseParamTypeError,
    ParseParamVarError,
};
pub use dialogue::qualified::{ParseQualifiedError, Qualified};
pub use dialogue::texts::{
    LangMap, LangMapError, LangTexts, LangTextsError, LiteralText, Markup, MarkupNode,
    ParseMarkupError, ParseTextError, TemplateText, Text, Texts, fallback_language, lookup,
    lookup_ranges,
};
pub use dialogue::type_scope::TypeScope;
pub use dialogue::types::{
    DuplicateFieldError, DuplicateTypeError, Field, FieldName, ParseFieldNameError,
    ParseTypeNameError, RecordType, TypeName, Types,
};
pub use dialogue::{
    Dialogue, DialogueParts, ParseDialogueError, SourcePosition, ValidationError,
    ValidationErrorKind, ValidationErrors,
};

/// JSON Schema of the dialogue file format (`schema/dialogue.schema.json`).
pub const JSON_SCHEMA: &str = include_str!("../schema/dialogue.schema.json");

/// JSON Schema of the declaration file format (`schema/declarations.schema.json`).
pub const DECLARATIONS_JSON_SCHEMA: &str = include_str!("../schema/declarations.schema.json");
