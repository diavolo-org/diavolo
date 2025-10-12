use super::Dialogue;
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
    #[error("Owner {owner} exceeds maximum {max_owner}")]
    OwnerOutOfRange { owner: Owner, max_owner: Owner },
    #[error("actor.count is 0, so no message is allowed")]
    MessageNotAllowed,
    #[error("Choice default '{default}' is not one of the choice keys")]
    ChoiceDefaultNotFound { default: String },
    #[error("Duplicate line id '{id}' (first defined at {first})")]
    DuplicateLineId { id: String, first: LineLocation },
    #[error("goto target '{target}' is not a line of node '{node}'")]
    GotoTargetNotFound { target: String, node: NodeKey },
    #[error("call target '{target}' is not a node")]
    CallTargetNotFound { target: String },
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
    /// `actor.count`, choice defaults that are choice keys, line ids unique within their node
    /// (`goto` and `lines.<id>` resolve per node), and fixed `goto` and `call` targets that exist.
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

                let owner = match &line.r#type {
                    LineType::Message(message) => Some(message.owner()),
                    LineType::Confirm(confirm) => Some(confirm.message.owner()),
                    LineType::Choice(choice) => choice
                        .options
                        .as_ref()
                        .and_then(|options| options.message.as_ref())
                        .map(|message| message.owner()),
                    _ => None,
                };
                if let Some(owner) = owner {
                    match actor_count.max_owner() {
                        None => report(ValidationErrorKind::MessageNotAllowed),
                        Some(_) if actor_count.contains(owner) => {}
                        Some(max_owner) => {
                            report(ValidationErrorKind::OwnerOutOfRange { owner, max_owner });
                        }
                    }
                }

                match &line.r#type {
                    // A choice's `options.default` must be one of its choice keys.
                    LineType::Choice(choice) => {
                        let default = choice.options.as_ref().and_then(|o| o.default.as_ref());
                        if let Some(default) = default
                            && !choice.texts.contains_key(default)
                        {
                            report(ValidationErrorKind::ChoiceDefaultNotFound {
                                default: default.to_string(),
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
                    // A `call` with a fixed target (not a template) must name a node.
                    LineType::Call(Call {
                        target: CallTarget::Node(target),
                    }) if !self.nodes.contains_key(target) => {
                        report(ValidationErrorKind::CallTargetNotFound {
                            target: target.to_string(),
                        });
                    }
                    _ => {}
                }
            }
        }
        ValidationErrors::new(errors).map_or(Ok(()), Err)
    }
}
