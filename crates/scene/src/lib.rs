#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod edit;
mod error;
mod graph;
mod prefab;
mod wire;

pub use edit::{Edit, Patch, Transaction};
pub use error::SceneError;
pub use graph::Node;
pub use prefab::{Instance, Prefab};

use glam::Mat4;
use graph::{Graph, Worlds};
use std::collections::VecDeque;

/// IDs are local to a scene and remain stable when the hierarchy changes.
pub type NodeId = u32;

/// Version of the editor document written by [`Scene::to_json`].
pub const VERSION: u32 = 1;

const DEFAULT_HISTORY_LIMIT: usize = 64;

/// A validated forest, its derived world state and a bounded local edit history.
#[derive(Clone, Debug)]
pub struct Scene {
    graph: Graph,
    worlds: Worlds,
    // One extra bit allows an exhausted allocator after u32::MAX.
    next_id: u64,
    revision: u64,
    undo: VecDeque<Graph>,
    redo: VecDeque<Graph>,
    history_limit: usize,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new("Untitled")
    }
}

impl Scene {
    pub fn new(name: impl Into<String>) -> Self {
        let mut graph = Graph::default();
        graph.name = name.into();
        Self {
            graph,
            worlds: Worlds::new(),
            next_id: 1,
            revision: 0,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            history_limit: DEFAULT_HISTORY_LIMIT,
        }
    }

    fn from_graph(graph: Graph, next_id: u64, revision: u64) -> Result<Self, SceneError> {
        Ok(Self {
            worlds: graph.worlds()?,
            graph,
            next_id,
            revision,
            ..Self::new("")
        })
    }

    pub fn name(&self) -> &str {
        &self.graph.name
    }

    pub fn len(&self) -> usize {
        self.graph.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.graph.nodes.is_empty()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn next_revision(&self) -> Result<u64, SceneError> {
        self.revision
            .checked_add(1)
            .ok_or(SceneError::RevisionExhausted)
    }

    /// Automatic IDs start at 1 and increase even across undo and deletion.
    pub fn next_id(&self) -> Option<NodeId> {
        self.next_id.try_into().ok()
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.graph.node(id)
    }

    /// Deterministic ascending ID order, independent of document order.
    pub fn nodes(&self) -> impl ExactSizeIterator<Item = &Node> {
        self.graph.nodes()
    }

    pub fn roots(&self) -> impl DoubleEndedIterator<Item = &Node> {
        self.graph
            .child_ids(None)
            .map(|id| self.graph.nodes[&id].as_ref())
    }

    pub fn children(&self, parent: NodeId) -> impl DoubleEndedIterator<Item = &Node> {
        self.graph
            .child_ids(Some(parent))
            .map(|id| self.graph.nodes[&id].as_ref())
    }

    /// Depth-first preorder, excluding the specified node. Siblings visit in ID order.
    pub fn descendants(&self, parent: NodeId) -> impl Iterator<Item = &Node> {
        let mut stack: Vec<_> = self.children(parent).rev().collect();
        std::iter::from_fn(move || {
            let node = stack.pop()?;
            stack.extend(self.children(node.id).rev());
            Some(node)
        })
    }

    /// All exact matches, including hidden nodes. Names need not be unique.
    pub fn find_by_name<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.nodes().filter(move |node| node.name == name)
    }

    pub fn with_component<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Node> {
        self.nodes()
            .filter(move |node| node.components.contains_key(key))
    }

    /// Parent world multiplied by local TRS. Keeping the matrix preserves shear.
    pub fn world_transform(&self, id: NodeId) -> Option<Mat4> {
        self.worlds.get(&id).map(|world| world.transform)
    }

    /// True only when this node and every ancestor exist and are visible.
    pub fn is_visible(&self, id: NodeId) -> bool {
        self.worlds.get(&id).is_some_and(|world| world.visible)
    }

    pub fn visible_nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes().filter(|node| self.is_visible(node.id))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Current maximum number of retained versions in either direction.
    pub fn history_limit(&self) -> usize {
        self.history_limit
    }

    /// Set the maximum history depth per direction (default 64). Zero clears
    /// existing history and disables recording until raised again.
    pub fn set_history_limit(&mut self, limit: usize) {
        self.history_limit = limit;
        for history in [&mut self.undo, &mut self.redo] {
            history.drain(..history.len().saturating_sub(limit));
        }
    }

    pub fn undo(&mut self) -> Result<u64, SceneError> {
        self.restore(false)
    }

    pub fn redo(&mut self) -> Result<u64, SceneError> {
        self.restore(true)
    }

    fn restore(&mut self, redo: bool) -> Result<u64, SceneError> {
        let revision = self.next_revision()?;
        let (from, to, empty) = if redo {
            (&mut self.redo, &mut self.undo, SceneError::NothingToRedo)
        } else {
            (&mut self.undo, &mut self.redo, SceneError::NothingToUndo)
        };
        let worlds = from.back().ok_or(empty)?.worlds()?;
        let previous = from.pop_back().expect("history checked above");
        to.push_back(std::mem::replace(&mut self.graph, previous));
        if to.len() > self.history_limit {
            to.pop_front();
        }
        self.worlds = worlds;
        self.revision = revision;
        // History restores content only. Old patch revisions and automatic IDs
        // must never become current again.
        Ok(revision)
    }
}
