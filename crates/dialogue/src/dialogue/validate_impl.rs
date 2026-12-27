use super::Dialogue;
use super::actor_info::ActorCount;
use super::emphases::EmphasisName;
use super::events::{EventName, Events};
use super::imports::{ImportName, ImportedContent, Imports};
use super::line::{Call, CallTarget, GotoValue, LineType, Owner};
use super::line_location::{DialogueLocation, LineLocation};
use super::node::Node;
use super::node_key::NodeKey;
use super::params::{ParamName, ParamPath, ParamPathError, ParamType, Params};
use super::qualified::Qualified;
use super::type_scope::{TypeScope, same_event};
use super::types::{TypeName, Types};
use crate::dialogue::texts::{Markup, Texts};

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;

/// What contradicts the rest of the dialogue, found only by checking a value against other parts
/// of it: the nodes, `actor.count`, or the other lines of a node.
///
/// What a value alone shows to be wrong (e.g. a `goto` that is not a line index or id, or an
/// empty `call`) is rejected while parsing instead, as [`ParseDialogueError::Yaml`](crate::ParseDialogueError::Yaml).
#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum ValidationErrorKind {
    #[error("Owner {owner} is not an actor: actor.count is {count}")]
    OwnerOutOfRange { owner: Owner, count: ActorCount },
    #[error("A system message is spoken by no actor, but it has owner {owner}")]
    SystemMessageWithOwner { owner: Owner },
    #[error("Choice default '{default}' is not one of the item keys")]
    ChoiceDefaultNotFound { default: String },
    #[error(
        "Choice default '{default}' has a condition in options.items, but it must be an item that can always be selected"
    )]
    ChoiceDefaultConditional { default: String },
    #[error("Choice items has '{key}', which is not one of the item keys")]
    ChoiceItemNotFound { key: String },
    #[error(
        "Choice items come from an expression, so options.items cannot name them: leave out the items not to show, and give the others `enabled` in the expression"
    )]
    ChoiceOptionNamesItemsOfExpression,
    #[error(
        "Choice has a timeout, but a node is called from it: the time would start again each time the player comes back"
    )]
    ChoiceTimeoutWithCall,
    #[error("emphasis '{kind}' is not declared under `emphases`")]
    UndeclaredEmphasis { kind: Qualified<EmphasisName> },
    #[error("'{text}' has a pause, but only a message is typed, and so can pause")]
    PauseOutsideMessage { text: String },
    #[error("Selection initial '{key}' is not one of the item keys")]
    SelectionInitialNotFound { key: String },
    #[error("Selection quantity.items has '{key}', which is not one of the item keys")]
    SelectionQuantityItemNotFound { key: String },
    #[error("Selection min {min} is above its {count} items, so it could never be committed")]
    SelectionMinAboveItems { min: usize, count: usize },
    #[error(
        "Selection items come from an expression, so options.{option} cannot name them: give each item's {item_property} in the expression"
    )]
    SelectionOptionNamesItemsOfExpression {
        option: &'static str,
        item_property: &'static str,
    },
    #[error("Duplicate line id '{id}' (first defined at {first})")]
    DuplicateLineId { id: String, first: LineLocation },
    #[error("set of '{target}': {error}")]
    SetTarget {
        target: ParamPath,
        error: ParamPathError,
    },
    #[error(
        "node '{node}' changes '{param}' without saying so: \
         add it to the node's `mutates`, as in `mutates: [{param}]`"
    )]
    SetNotInMutates { param: ParamName, node: NodeKey },
    #[error(
        "node '{node}' calls '{called}', which may change '{param}', without saying so: \
         add it to the `mutates` of '{node}' too"
    )]
    CallNotInMutates {
        param: ParamName,
        node: NodeKey,
        called: Qualified<NodeKey>,
    },
    #[error("`mutates` names '{param}', which is not declared under the dialogue's `params`")]
    MutatesUndeclared { param: ParamName },
    #[error("`mutates` names '{param}', which is not `mut`")]
    MutatesNotMut { param: ParamName },
    #[error("compute has no `id`, without which its value cannot be read")]
    ComputeWithoutId,
    #[error("goto target '{target}' is not a line of node '{node}'")]
    GotoTargetNotFound { target: String, node: NodeKey },
    #[error("call target '{target}' is not a node")]
    CallTargetNotFound { target: String },
    #[error("call of '{node}' gives arg '{arg}', which is not one of its params")]
    UnknownCallArg {
        arg: String,
        node: Qualified<NodeKey>,
    },
    #[error("call of '{node}' gives no arg for its param '{param}'")]
    MissingCallArg {
        param: String,
        node: Qualified<NodeKey>,
    },
    #[error("event '{event}' is not declared under `events`")]
    UndeclaredEvent { event: Qualified<EventName> },
    #[error("line sending event '{event}' gives arg '{arg}', which is not one of its params")]
    UnknownEventArg {
        arg: String,
        event: Qualified<EventName>,
    },
    #[error("line sending event '{event}' gives no arg for its param '{param}'")]
    MissingEventArg {
        param: String,
        event: Qualified<EventName>,
    },
    #[error("{used_by} has type '{name}', which is not declared under `types`")]
    UndeclaredType {
        name: Qualified<TypeName>,
        used_by: String,
    },
    #[error("type '{name}' contains itself: {cycle}")]
    RecursiveType { name: TypeName, cycle: String },
    #[error("'{name}' is of import '{import}', which is not declared under `imports`")]
    UndeclaredImport { import: ImportName, name: String },
    #[error("'{name}' is not declared in '{path}'")]
    NotInImport { name: String, path: String },
    #[error("import '{import}' needs its file '{path}': load the dialogue with its files")]
    ImportNotLoaded { import: ImportName, path: String },
    #[error(
        "import '{import}' is a dialogue with `params`, which nobody would give values: \
         give its nodes `params` instead"
    )]
    ImportHasParams { import: ImportName },
    #[error("import '{import}' has actor.count {count}, above this file's {own}")]
    ImportActorCount {
        import: ImportName,
        count: ActorCount,
        own: ActorCount,
    },
    #[error("import '{import}' is a dialogue: a declaration file imports only declaration files")]
    ImportNotDeclarations { import: ImportName },
    #[error("event '{event}' is declared differently in {first} and {second}")]
    ConflictingEvent {
        event: EventName,
        first: String,
        second: String,
    },
}

/// Where in the source text a line starts: 1-based line and column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourcePosition {
    line: usize,
    column: usize,
}

impl SourcePosition {
    pub(crate) fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }

    /// The line, counted from 1.
    pub fn line(&self) -> usize {
        self.line
    }

    /// The column, counted from 1.
    pub fn column(&self) -> usize {
        self.column
    }
}

impl fmt::Display for SourcePosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}", self.line, self.column)
    }
}

/// A contradiction in a dialogue: what it is ([`kind`](Self::kind)), the line it is at
/// ([`location`](Self::location)), and, when the dialogue was read from text with
/// [`Dialogue::from_yaml`], where that line starts in the text
/// ([`position`](Self::position)).
///
/// Displayed as `<kind> at <node>[<index>]`, followed by ` (line L, column C)` when the position
/// is known.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidationError {
    kind: ValidationErrorKind,
    location: DialogueLocation,
    position: Option<SourcePosition>,
}

impl ValidationError {
    fn new(kind: ValidationErrorKind, location: impl Into<DialogueLocation>) -> Self {
        Self {
            kind,
            location: location.into(),
            position: None,
        }
    }

    /// What the contradiction is.
    pub fn kind(&self) -> &ValidationErrorKind {
        &self.kind
    }

    /// Where the contradiction was found: a line, or the declarations of params, types, events or imports.
    pub fn location(&self) -> &DialogueLocation {
        &self.location
    }

    /// Where the line starts in the source text, if the dialogue was read from text and the line
    /// could be found there.
    pub fn position(&self) -> Option<SourcePosition> {
        self.position
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.kind, self.location)?;
        if let Some(position) = self.position {
            write!(f, " ({position})")?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationError {}

/// Every contradiction found in a dialogue, in the order of its nodes and lines. Never empty.
///
/// Displayed as one error per line.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidationErrors(Vec<ValidationError>);

impl ValidationErrors {
    /// `None` if there is no error.
    pub(crate) fn new(errors: Vec<ValidationError>) -> Option<Self> {
        (!errors.is_empty()).then_some(Self(errors))
    }

    /// The first error, by the order of nodes and lines.
    pub fn first(&self) -> &ValidationError {
        &self.0[0]
    }

    pub fn iter(&self) -> std::slice::Iter<'_, ValidationError> {
        self.0.iter()
    }

    pub fn as_slice(&self) -> &[ValidationError] {
        &self.0
    }

    pub fn into_vec(self) -> Vec<ValidationError> {
        self.0
    }

    /// Gives each error the position `position` finds for its location.
    pub(crate) fn locate(
        &mut self,
        position: impl Fn(&DialogueLocation) -> Option<SourcePosition>,
    ) {
        for error in &mut self.0 {
            error.position = position(&error.location);
        }
    }
}

impl fmt::Display for ValidationErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, error) in self.0.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationErrors {}

impl IntoIterator for ValidationErrors {
    type Item = ValidationError;
    type IntoIter = std::vec::IntoIter<ValidationError>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a> IntoIterator for &'a ValidationErrors {
    type Item = &'a ValidationError;
    type IntoIter = std::slice::Iter<'a, ValidationError>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// The texts of the line that are shown at once, not typed as a message is: the items written in
/// the file and a confirm's responses.
fn texts_not_typed(line: &LineType) -> impl Iterator<Item = &Texts<Markup>> {
    let (items, response) = match line {
        LineType::Choice(choice) => (choice.items.fixed(), None),
        LineType::Selection(selection) => (selection.items.fixed(), None),
        LineType::Confirm(confirm) => (None, confirm.response()),
        _ => (None, None),
    };
    let items = items.into_iter().flat_map(|texts| texts.values());
    items.chain(response.into_iter().flat_map(|r| [&r.yes, &r.no]))
}

/// The text of every language.
fn markups(texts: &Texts<Markup>) -> Vec<&Markup> {
    match texts {
        Texts::Universal(markup) => vec![markup],
        Texts::Multilingual(texts) => texts.iter().map(|(_, markup)| markup).collect(),
    }
}

impl Dialogue {
    /// Checks what the format alone cannot, in one pass over the lines: owners within
    /// `actor.count`, choice defaults and items and selection initials and quantity items that are their
    /// line's keys, selection
    /// mins within the item count, line ids unique within their node
    /// (`goto` and `lines.<id>` resolve per node), fixed `goto` and `call` targets that exist,
    /// `set`s that change `mut` params and values their types have, `compute`s with an id,
    /// that each node names in its `mutates` what it and the nodes it calls change,
    /// fixed `call`s, of lines and of choices, that give the called node's params their args,
    /// choices that call without a `timeout`, and `emit`s and `await`s
    /// that name a declared event and give its params theirs.
    pub(crate) fn validate(&self) -> Result<(), ValidationErrors> {
        let actor_count = self.actor.count();
        let declared = Declared {
            types: &self.types,
            events: &self.events,
            imports: &self.imports,
        };
        let types = self.type_scope();
        let mut errors = declared.validate(Some(self));
        for (node_key, node) in self.nodes.iter() {
            let is_main = node_key.as_str() == NodeKey::MAIN;
            for param in node.mutates() {
                let kind = match self.params.get(param) {
                    None => ValidationErrorKind::MutatesUndeclared {
                        param: param.clone(),
                    },
                    Some(var) if !var.is_mutable() => ValidationErrorKind::MutatesNotMut {
                        param: param.clone(),
                    },
                    Some(_) => continue,
                };
                let location = DialogueLocation::NodeMutates(node_key.clone());
                errors.push(ValidationError::new(kind, location));
            }

            let mut first_ids: HashMap<&str, usize> = HashMap::new();
            for (line_idx, line) in node.iter().enumerate() {
                let location = |index| LineLocation::new(node_key.clone(), index);
                let mut report = |kind| errors.push(ValidationError::new(kind, location(line_idx)));

                if let Some(id) = &line.id {
                    match first_ids.entry(id.as_str()) {
                        Entry::Occupied(first) => {
                            report(ValidationErrorKind::DuplicateLineId {
                                id: id.to_string(),
                                first: location(*first.get()),
                            });
                        }
                        Entry::Vacant(entry) => {
                            entry.insert(line_idx);
                        }
                    }
                }

                if let Some(message) = line.r#type.message()
                    && let Some(owner) = message.owner()
                {
                    if message.is_system() {
                        report(ValidationErrorKind::SystemMessageWithOwner { owner });
                    } else if !actor_count.contains(owner) {
                        report(ValidationErrorKind::OwnerOutOfRange {
                            owner,
                            count: actor_count,
                        });
                    }
                }

                let message = line.r#type.message().map(|message| &message.texts);
                let shown = message.into_iter().chain(texts_not_typed(&line.r#type));
                for kind in shown.flat_map(markups).flat_map(Markup::emphasis_kinds) {
                    let is_declared = match &kind.import {
                        None => self.emphases.contains(&kind.name),
                        Some(import) => (self.imports.file(import))
                            .is_some_and(|file| file.emphases().contains(&kind.name)),
                    };
                    let own = ValidationErrorKind::UndeclaredEmphasis { kind: kind.clone() };
                    if !is_declared && let Some(error) = declared.not_found(kind, own) {
                        report(error);
                    }
                }

                let pauses = texts_not_typed(&line.r#type).flat_map(markups);
                for text in pauses.filter(|markup| markup.has_pause()) {
                    report(ValidationErrorKind::PauseOutsideMessage {
                        text: text.to_string(),
                    });
                }

                match &line.r#type {
                    // A choice's `options.default` must be one of its item keys: those written in
                    // the file, as an expression's are checked when it is evaluated. So must the
                    // keys of `options.items`, which may not name an expression's items at all.
                    LineType::Choice(choice) => {
                        let options = choice.options.as_ref();
                        for call in choice.calls() {
                            self.check_call(node_key, node, call, declared, &mut report);
                        }
                        if options.is_some_and(|o| o.timeout.is_some())
                            && choice.calls().next().is_some()
                        {
                            report(ValidationErrorKind::ChoiceTimeoutWithCall);
                        }
                        let items = options.and_then(|o| o.items.as_ref());
                        let Some(texts) = choice.items.fixed() else {
                            if items.is_some() {
                                report(ValidationErrorKind::ChoiceOptionNamesItemsOfExpression);
                            }
                            continue;
                        };
                        for key in items.into_iter().flat_map(|items| items.keys()) {
                            if !texts.contains_key(key) {
                                report(ValidationErrorKind::ChoiceItemNotFound {
                                    key: key.to_string(),
                                });
                            }
                        }
                        if let Some(default) = options.and_then(|o| o.default.as_ref()) {
                            if !texts.contains_key(default) {
                                report(ValidationErrorKind::ChoiceDefaultNotFound {
                                    default: default.to_string(),
                                });
                            } else if choice
                                .item_options(default)
                                .is_some_and(|o| o.has_conditions())
                            {
                                report(ValidationErrorKind::ChoiceDefaultConditional {
                                    default: default.to_string(),
                                });
                            }
                        }
                    }
                    // A selection's `options.initial` and `options.quantity.items` must be its
                    // keys, and `options.min` must leave it possible to commit.
                    // With items from an expression, those are checked when it is evaluated,
                    // and the options may not name items at all.
                    LineType::Selection(selection) => {
                        let options = selection.options.as_ref();
                        let has_initial = options.is_some_and(|o| !o.initial.is_none());
                        let has_items = selection.quantity().is_some_and(|q| q.items.is_some());
                        let Some(texts) = selection.items.fixed() else {
                            if has_initial {
                                report(
                                    ValidationErrorKind::SelectionOptionNamesItemsOfExpression {
                                        option: "initial",
                                        item_property: "initial",
                                    },
                                );
                            }
                            if has_items {
                                report(
                                    ValidationErrorKind::SelectionOptionNamesItemsOfExpression {
                                        option: "quantity.items",
                                        item_property: "min and max",
                                    },
                                );
                            }
                            continue;
                        };
                        let initial = options.into_iter().flat_map(|o| o.initial.quantities());
                        for (key, _) in initial {
                            if !texts.contains_key(key) {
                                report(ValidationErrorKind::SelectionInitialNotFound {
                                    key: key.to_string(),
                                });
                            }
                        }
                        let quantity = selection.quantity();
                        for key in quantity.into_iter().flat_map(|q| q.item_keys()) {
                            if !texts.contains_key(key) {
                                report(ValidationErrorKind::SelectionQuantityItemNotFound {
                                    key: key.to_string(),
                                });
                            }
                        }
                        let count = texts.len();
                        if selection.min() > count {
                            report(ValidationErrorKind::SelectionMinAboveItems {
                                min: selection.min(),
                                count,
                            });
                        }
                    }
                    LineType::Set(set) => {
                        // Two values set in one param are one thing not said.
                        let mut unsaid: Vec<&ParamName> = Vec::new();
                        for (target, _) in set.iter() {
                            match target.resolve(&self.params, &types) {
                                // An undeclared type is reported where it is written.
                                Ok(_) | Err(ParamPathError::UndeclaredType(_)) => {
                                    let param = &target.param;
                                    if !is_main
                                        && !node.mutates().contains(param)
                                        && !unsaid.contains(&param)
                                    {
                                        unsaid.push(param);
                                        report(ValidationErrorKind::SetNotInMutates {
                                            param: param.clone(),
                                            node: node_key.clone(),
                                        });
                                    }
                                }
                                Err(error) => report(ValidationErrorKind::SetTarget {
                                    target: target.clone(),
                                    error,
                                }),
                            }
                        }
                    }
                    LineType::Compute(_) => {
                        if line.id.is_none() {
                            report(ValidationErrorKind::ComputeWithoutId);
                        }
                    }
                    // A `goto` with a fixed target (not a template) must name a line of its own
                    // node.
                    LineType::Goto(goto) => {
                        if let GotoValue::Target(target) = &goto.value
                            && target.resolve(node).is_none()
                        {
                            report(ValidationErrorKind::GotoTargetNotFound {
                                target: target.to_string(),
                                node: node_key.clone(),
                            });
                        }
                    }
                    LineType::Call(call) => {
                        self.check_call(node_key, node, call, declared, &mut report)
                    }
                    // The event an `emit` or an `await` sends must be declared, and get an arg
                    // for each of its params and for nothing else.
                    LineType::Emit(call) | LineType::Await(call) => {
                        let Some(event) = self.event(&call.event) else {
                            let own = ValidationErrorKind::UndeclaredEvent {
                                event: call.event.clone(),
                            };
                            if let Some(kind) = declared.not_found(&call.event, own) {
                                report(kind);
                            }
                            continue;
                        };
                        for arg in call.args.keys() {
                            if !event.params().contains_key(arg) {
                                report(ValidationErrorKind::UnknownEventArg {
                                    arg: arg.to_string(),
                                    event: call.event.clone(),
                                });
                            }
                        }
                        for param in event.params().keys() {
                            if call.args.get(param).is_none() {
                                report(ValidationErrorKind::MissingEventArg {
                                    param: param.to_string(),
                                    event: call.event.clone(),
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        ValidationErrors::new(errors).map_or(Ok(()), Err)
    }

    /// The dialogue's params that its node `key` may change, itself or through the nodes it
    /// calls: those its `mutates` names, or every `mut` one for `main`. None if there is no such
    /// node.
    pub fn changed_by(&self, key: &NodeKey) -> impl Iterator<Item = &ParamName> {
        let is_main = key.as_str() == NodeKey::MAIN;
        let every = self
            .params
            .iter()
            .filter(move |(_, var)| is_main && var.is_mutable())
            .map(|(name, _)| name);
        let declared = self.nodes.get(key).into_iter().flat_map(Node::mutates);
        every.chain(declared)
    }

    /// A `call` with a fixed target (not a template) must name a node, and give an arg for each
    /// of its params and for nothing else. A template target is checked by the runner, once it is
    /// evaluated. `node`, which has the call, must name in its `mutates` what the called one may
    /// change.
    fn check_call(
        &self,
        node_key: &NodeKey,
        node: &Node,
        call: &Call,
        declared: Declared<'_>,
        report: &mut impl FnMut(ValidationErrorKind),
    ) {
        let CallTarget::Node(target) = &call.target else {
            return;
        };
        let Some(called) = self.node(target) else {
            let own = ValidationErrorKind::CallTargetNotFound {
                target: target.to_string(),
            };
            if let Some(kind) = declared.not_found(target, own) {
                report(kind);
            }
            return;
        };
        // A file sees no param of another, so only a node of this one can change any.
        if node_key.as_str() != NodeKey::MAIN && target.import.is_none() {
            for param in self.changed_by(&target.name) {
                if !node.mutates().contains(param) {
                    report(ValidationErrorKind::CallNotInMutates {
                        param: param.clone(),
                        node: node_key.clone(),
                        called: target.clone(),
                    });
                }
            }
        }
        for arg in call.args.keys() {
            if !called.params().contains_key(arg) {
                report(ValidationErrorKind::UnknownCallArg {
                    arg: arg.to_string(),
                    node: target.clone(),
                });
            }
        }
        for param in called.params().keys() {
            if call.args.get(param).is_none() {
                report(ValidationErrorKind::MissingCallArg {
                    param: param.to_string(),
                    node: target.clone(),
                });
            }
        }
    }
}

/// What a dialogue file and a declaration file both have, checked alike.
#[derive(Clone, Copy)]
pub(crate) struct Declared<'a> {
    pub types: &'a Types,
    pub events: &'a Events,
    pub imports: &'a Imports,
}

impl Declared<'_> {
    /// Checks the imports, then the types, then the events against those imported. `dialogue`
    /// is the one the declarations are of, `None` for those of a declaration file.
    pub(crate) fn validate(self, dialogue: Option<&Dialogue>) -> Vec<ValidationError> {
        let mut errors = self.validate_imports(dialogue);
        errors.extend(self.validate_types(dialogue));
        errors.extend(self.validate_same_events());
        errors
    }

    /// The error for a `name` that refers to nothing: `own` for a name of the file itself.
    /// `None` if the import's file is not loaded, which is reported at the import.
    fn not_found<N: fmt::Display>(
        self,
        name: &Qualified<N>,
        own: ValidationErrorKind,
    ) -> Option<ValidationErrorKind> {
        let Some(import) = &name.import else {
            return Some(own);
        };
        let Some(found) = self.imports.get(import) else {
            return Some(ValidationErrorKind::UndeclaredImport {
                import: import.clone(),
                name: name.to_string(),
            });
        };
        found.file().map(|file| ValidationErrorKind::NotInImport {
            name: name.to_string(),
            path: file.path().to_owned(),
        })
    }

    /// Checks that every import has its file, and that the file can be imported here.
    fn validate_imports(self, dialogue: Option<&Dialogue>) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        for (name, import) in self.imports.iter() {
            let import_name = || name.clone();
            let mut report = |kind| {
                errors.push(ValidationError::new(
                    kind,
                    DialogueLocation::Import(name.clone()),
                ));
            };
            let Some(file) = import.file() else {
                report(ValidationErrorKind::ImportNotLoaded {
                    import: import_name(),
                    path: import.path().to_string(),
                });
                continue;
            };
            let ImportedContent::Dialogue(imported) = file.content() else {
                continue;
            };
            let Some(dialogue) = dialogue else {
                report(ValidationErrorKind::ImportNotDeclarations {
                    import: import_name(),
                });
                continue;
            };
            if !imported.params().is_empty() {
                report(ValidationErrorKind::ImportHasParams {
                    import: import_name(),
                });
            }
            let (count, own) = (imported.actor_count(), dialogue.actor_count());
            if count > own {
                report(ValidationErrorKind::ImportActorCount {
                    import: import_name(),
                    count,
                    own,
                });
            }
        }
        errors
    }

    /// Checks that events of one name declared in several of the files, this one and all it
    /// imports, are the same: the host tells events apart by name alone.
    fn validate_same_events(self) -> Vec<ValidationError> {
        const THIS: &str = "this file";
        let mut errors = Vec::new();
        let mut first = HashMap::new();
        let own = TypeScope::new(self.types, self.imports);
        for (name, event) in self.events.iter() {
            first.insert(name, (event, &own, THIS));
        }
        for (import_name, import) in self.imports.iter() {
            let Some(file) = import.file() else { continue };
            let further = file.imports().all_files();
            for file in std::iter::once(file).chain(further) {
                for (name, event) in file.events().iter() {
                    match first.entry(name) {
                        Entry::Vacant(entry) => {
                            entry.insert((event, file.type_scope(), file.path()));
                        }
                        Entry::Occupied(entry) => {
                            let (other, scope, path) = *entry.get();
                            if !same_event((other, scope), (event, file.type_scope())) {
                                errors.push(ValidationError::new(
                                    ValidationErrorKind::ConflictingEvent {
                                        event: name.clone(),
                                        first: path.to_owned(),
                                        second: file.path().to_owned(),
                                    },
                                    DialogueLocation::Import(import_name.clone()),
                                ));
                            }
                        }
                    }
                }
            }
        }
        errors
    }

    /// Checks that every record type a param, a field or an event's result names is declared under `types`, and
    /// that no record type contains itself, through its fields or theirs.
    fn validate_types(self, dialogue: Option<&Dialogue>) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        let mut check_params = |params: &Params, location: DialogueLocation| {
            for (name, var) in params {
                if let Some(record) = var.param_type().record_name()
                    && let Some(kind) = self.undeclared_type(record, || format!("param '{name}'"))
                {
                    errors.push(ValidationError::new(kind, location.clone()));
                }
            }
        };
        if let Some(dialogue) = dialogue {
            check_params(&dialogue.params, DialogueLocation::Params);
            for (node_key, node) in dialogue.nodes.iter() {
                check_params(
                    node.params(),
                    DialogueLocation::NodeParams(node_key.clone()),
                );
            }
        }
        for (event_name, event) in self.events.iter() {
            check_params(event.params(), DialogueLocation::Event(event_name.clone()));
        }
        for (event_name, event) in self.events.iter() {
            if let Some(record) = event.result().and_then(ParamType::record_name)
                && let Some(kind) = self.undeclared_type(record, || "the result".to_owned())
            {
                errors.push(ValidationError::new(
                    kind,
                    DialogueLocation::Event(event_name.clone()),
                ));
            }
        }

        for (type_name, record) in self.types.iter() {
            let location = || DialogueLocation::Type(type_name.clone());
            for (field_name, field) in record.iter() {
                if let Some(record) = field.ty.record_name()
                    && let Some(kind) =
                        self.undeclared_type(record, || format!("field '{type_name}.{field_name}'"))
                {
                    errors.push(ValidationError::new(kind, location()));
                }
            }
            if let Some(cycle) = self.cycle_from(type_name) {
                errors.push(ValidationError::new(
                    ValidationErrorKind::RecursiveType {
                        name: type_name.clone(),
                        cycle,
                    },
                    location(),
                ));
            }
        }
        errors
    }

    /// The error for the type `name`, used by what `used_by` tells, if it is not declared.
    fn undeclared_type(
        self,
        name: &Qualified<TypeName>,
        used_by: impl Fn() -> String,
    ) -> Option<ValidationErrorKind> {
        let found = match &name.import {
            None => self.types.get(&name.name),
            Some(import) => self
                .imports
                .file(import)
                .and_then(|file| file.types().get(&name.name)),
        };
        if found.is_some() {
            return None;
        }
        self.not_found(
            name,
            ValidationErrorKind::UndeclaredType {
                name: name.clone(),
                used_by: used_by(),
            },
        )
    }

    /// The way from the record type `start` back to itself through fields, as
    /// `A.b -> B.a -> A`, or `None` if it never contains itself. An imported type cannot
    /// lead back: files do not import each other in a cycle.
    fn cycle_from(self, start: &TypeName) -> Option<String> {
        /// Depth-first search; `path` is the fields walked so far, `seen` the types already
        /// searched from (a cycle through them that misses `start` is reported from them).
        fn search<'a>(
            types: &'a Types,
            start: &TypeName,
            current: &'a TypeName,
            path: &mut Vec<String>,
            seen: &mut Vec<&'a TypeName>,
        ) -> bool {
            let Some(record) = types.get(current) else {
                return false;
            };
            for (field_name, field) in record.iter() {
                let Some(Qualified {
                    import: None,
                    name: next,
                }) = field.ty.record_name()
                else {
                    continue;
                };
                path.push(format!("{current}.{field_name}"));
                if next == start {
                    return true;
                }
                if !seen.contains(&next) {
                    seen.push(next);
                    if search(types, start, next, path, seen) {
                        return true;
                    }
                }
                path.pop();
            }
            false
        }

        let mut path = Vec::new();
        search(self.types, start, start, &mut path, &mut Vec::new()).then(|| {
            path.push(start.to_string());
            path.join(" -> ")
        })
    }
}
