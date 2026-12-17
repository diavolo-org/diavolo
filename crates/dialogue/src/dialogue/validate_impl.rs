use super::Dialogue;
use super::actor_info::ActorCount;
use super::line::{Call, CallTarget, GotoValue, LineType, Owner};
use super::line_location::LineLocation;
use super::node_key::NodeKey;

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
    #[error("Choice default '{default}' is not one of the choice keys")]
    ChoiceDefaultNotFound { default: String },
    #[error("Selection initial '{key}' is not one of the selection keys")]
    SelectionInitialNotFound { key: String },
    #[error("Selection quantity.items has '{key}', which is not one of the selection keys")]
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
    #[error("goto target '{target}' is not a line of node '{node}'")]
    GotoTargetNotFound { target: String, node: NodeKey },
    #[error("call target '{target}' is not a node")]
    CallTargetNotFound { target: String },
    #[error("call of '{node}' gives arg '{arg}', which is not one of its params")]
    UnknownCallArg { arg: String, node: NodeKey },
    #[error("call of '{node}' gives no arg for its param '{param}'")]
    MissingCallArg { param: String, node: NodeKey },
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
    location: LineLocation,
    position: Option<SourcePosition>,
}

impl ValidationError {
    fn new(kind: ValidationErrorKind, location: LineLocation) -> Self {
        Self {
            kind,
            location,
            position: None,
        }
    }

    /// What the contradiction is.
    pub fn kind(&self) -> &ValidationErrorKind {
        &self.kind
    }

    /// The line where the contradiction was found.
    pub fn location(&self) -> &LineLocation {
        &self.location
    }

    /// Where the line starts in the source text, if the dialogue was read from text and the line
    /// could be found there.
    pub fn position(&self) -> Option<SourcePosition> {
        self.position
    }

    pub(crate) fn set_position(&mut self, position: Option<SourcePosition>) {
        self.position = position;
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
    fn new(errors: Vec<ValidationError>) -> Option<Self> {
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

    pub(crate) fn iter_mut(&mut self) -> std::slice::IterMut<'_, ValidationError> {
        self.0.iter_mut()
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

impl Dialogue {
    /// Checks what the format alone cannot, in one pass over the lines: owners within
    /// `actor.count`, choice defaults and selection initials and quantity items that are their
    /// line's keys, selection
    /// mins within the item count, line ids unique within their node
    /// (`goto` and `lines.<id>` resolve per node), fixed `goto` and `call` targets that exist,
    /// and fixed `call`s that give the called node's params their args.
    pub(crate) fn validate(&self) -> Result<(), ValidationErrors> {
        let actor_count = self.actor.count();
        let mut errors = Vec::new();
        for (node_key, node) in self.nodes.iter() {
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

                match &line.r#type {
                    // A choice's `options.default` must be one of its choice keys: those written in
                    // the file, as an expression's are checked when it is evaluated.
                    LineType::Choice(choice) => {
                        let default = choice.options.as_ref().and_then(|o| o.default.as_ref());
                        if let Some(default) = default
                            && let Some(texts) = choice.items.fixed()
                            && !texts.contains_key(default)
                        {
                            report(ValidationErrorKind::ChoiceDefaultNotFound {
                                default: default.to_string(),
                            });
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
                    // A `call` with a fixed target (not a template) must name a node, and give an
                    // arg for each of its params and for nothing else. A template target is
                    // checked by the runner, once it is evaluated.
                    LineType::Call(Call {
                        target: CallTarget::Node(target),
                        args,
                    }) => match self.nodes.get(target) {
                        None => report(ValidationErrorKind::CallTargetNotFound {
                            target: target.to_string(),
                        }),
                        Some(called) => {
                            for arg in args.keys() {
                                if !called.params().contains_key(arg) {
                                    report(ValidationErrorKind::UnknownCallArg {
                                        arg: arg.to_string(),
                                        node: target.clone(),
                                    });
                                }
                            }
                            for param in called.params().keys() {
                                if args.get(param).is_none() {
                                    report(ValidationErrorKind::MissingCallArg {
                                        param: param.to_string(),
                                        node: target.clone(),
                                    });
                                }
                            }
                        }
                    },
                    _ => {}
                }
            }
        }
        ValidationErrors::new(errors).map_or(Ok(()), Err)
    }
}
