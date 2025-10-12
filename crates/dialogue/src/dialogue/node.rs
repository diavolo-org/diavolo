use super::line::{Line, LineId};

use serde::{Deserialize, Serialize};
use std::ops::{Deref, DerefMut};

/// The lines of a node, a value of `nodes` in a dialogue file, run in order from index 0.
///
/// Written in a dialogue file as a list of lines, and dereferences to a slice of them.
///
/// Line ids must be unique within a node. `Node` does not check it, so one made or changed by
/// hand may break it: [`Dialogue::from_parts`](crate::Dialogue::from_parts) checks it, as parsing
/// a dialogue does.
#[derive(Debug, PartialEq, Clone, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Node(Vec<Line>);

impl Node {
    /// The index of the first line whose `id` is `id`, or `None` if no line has it.
    pub fn index_of(&self, id: &LineId) -> Option<usize> {
        self.iter().position(|line| line.id.as_ref() == Some(id))
    }
}

impl Deref for Node {
    type Target = [Line];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Lets a line be changed in place (`node[0] = line`). To add or remove lines, take the
/// `Vec<Line>` out with `Vec::from(node)` and make a node of it again with `Node::from`.
impl DerefMut for Node {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<'a> IntoIterator for &'a Node {
    type Item = &'a Line;
    type IntoIter = std::slice::Iter<'a, Line>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut Node {
    type Item = &'a mut Line;
    type IntoIter = std::slice::IterMut<'a, Line>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}

impl IntoIterator for Node {
    type Item = Line;
    type IntoIter = std::vec::IntoIter<Line>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl From<Vec<Line>> for Node {
    fn from(lines: Vec<Line>) -> Self {
        Node(lines)
    }
}

impl From<Node> for Vec<Line> {
    fn from(node: Node) -> Self {
        node.0
    }
}

impl FromIterator<Line> for Node {
    fn from_iter<I: IntoIterator<Item = Line>>(iter: I) -> Self {
        Node(iter.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_lines() {
        let lines: Vec<Line> = serde_yaml::from_str("- eval: x\n- exit: 0\n").unwrap();
        let node = Node::from(lines.clone());
        assert_eq!(node.len(), 2);
        assert_eq!(&*node, lines.as_slice());
        assert_eq!(lines.into_iter().collect::<Node>(), node);
    }

    #[test]
    fn index_of() {
        let node: Node =
            serde_yaml::from_str("- eval: x\n- id: a\n  eval: x\n- id: b\n  eval: x\n").unwrap();
        assert_eq!(node.index_of(&"a".parse().unwrap()), Some(1));
        assert_eq!(node.index_of(&"b".parse().unwrap()), Some(2));
        assert_eq!(node.index_of(&"c".parse().unwrap()), None);
    }

    #[test]
    fn into_iter_by_ref() {
        let node: Node = serde_yaml::from_str("- eval: x\n- exit: 0\n").unwrap();
        let mut count = 0;
        for line in &node {
            assert!(line.id.is_none());
            count += 1;
        }
        assert_eq!(count, 2);
    }

    #[test]
    fn change_lines() {
        let mut node: Node = serde_yaml::from_str("- eval: x\n- exit: 0\n").unwrap();
        let exit = node[1].clone();

        node[0] = exit.clone();
        assert_eq!(node[0], exit);
        for line in &mut node {
            line.id = Some("a".parse().unwrap());
        }
        assert!(node.iter().all(|line| line.id.is_some()));

        let mut lines = Vec::from(node);
        lines.pop();
        let node = Node::from(lines);
        assert_eq!(node.len(), 1);
        assert_eq!(node.into_iter().count(), 1);
    }
}
