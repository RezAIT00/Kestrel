use crate::{NodeId, SceneError};
use glam::{Mat4, Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

fn unit_scale() -> Vec3 {
    Vec3::ONE
}

fn visible() -> bool {
    true
}

/// A local transform and an open set of JSON components. Children are derived
/// from parent links so there is only one source of hierarchy information.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: NodeId,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub parent: Option<NodeId>,
    #[serde(default)]
    pub translation: Vec3,
    #[serde(default)]
    pub rotation: Quat,
    #[serde(default = "unit_scale")]
    pub scale: Vec3,
    #[serde(default = "visible")]
    pub visible: bool,
    #[serde(default)]
    pub components: BTreeMap<String, Value>,
}

impl Node {
    pub fn new(id: NodeId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            parent: None,
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            visible: true,
            components: BTreeMap::new(),
        }
    }

    /// Apply scale, then rotation, then translation. Scene nodes always have
    /// unit quaternions. Standalone nodes must satisfy the same precondition.
    pub fn local_transform(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    pub(crate) fn validate_local(&mut self) -> Result<(), SceneError> {
        if !self.translation.is_finite() || !self.rotation.is_finite() || !self.scale.is_finite() {
            return Err(SceneError::InvalidTransform(self.id));
        }

        // Scale first to avoid overflow or underflow when normalizing input.
        // Preserve already unit values across repeated save/load cycles.
        if (self.rotation.length_squared() - 1.0).abs() > 2.0 * f32::EPSILON {
            let largest = Vec4::from_array(self.rotation.to_array())
                .abs()
                .max_element();
            if largest == 0.0 {
                return Err(SceneError::InvalidTransform(self.id));
            }
            self.rotation = (self.rotation / largest).normalize();
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct World {
    pub transform: Mat4,
    pub visible: bool,
}

pub(crate) type Worlds = BTreeMap<NodeId, World>;
type Children = BTreeMap<Option<NodeId>, BTreeSet<NodeId>>;

/// Clone node handles for staging and history. Large component payloads stay
/// shared until the node is actually edited.
#[derive(Debug, Clone, Default)]
pub(crate) struct Graph {
    pub name: String,
    pub nodes: BTreeMap<NodeId, Arc<Node>>,
    children: Arc<Children>,
}

impl Graph {
    pub fn same_content(&self, other: &Self) -> bool {
        // Children and world state are derived. Compare only changed nodes'
        // payloads, which may include large arbitrary JSON values.
        self.name == other.name
            && self.nodes.len() == other.nodes.len()
            && self
                .nodes
                .values()
                .zip(other.nodes.values())
                .all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id).map(Arc::as_ref)
    }

    pub fn nodes(&self) -> impl ExactSizeIterator<Item = &Node> {
        self.nodes.values().map(Arc::as_ref)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Result<&mut Node, SceneError> {
        self.nodes
            .get_mut(&id)
            .map(Arc::make_mut)
            .ok_or(SceneError::MissingNode(id))
    }

    pub fn child_ids(
        &self,
        parent: Option<NodeId>,
    ) -> impl DoubleEndedIterator<Item = NodeId> + '_ {
        self.children.get(&parent).into_iter().flatten().copied()
    }

    /// Parent existence is checked separately so imports can use any order.
    pub fn insert(&mut self, mut node: Node) -> Result<(), SceneError> {
        if self.nodes.contains_key(&node.id) {
            return Err(SceneError::DuplicateId(node.id));
        }
        node.validate_local()?;
        Arc::make_mut(&mut self.children)
            .entry(node.parent)
            .or_default()
            .insert(node.id);
        self.nodes.insert(node.id, Arc::new(node));
        Ok(())
    }

    fn unlink(&mut self, id: NodeId, parent: Option<NodeId>) {
        let children = Arc::make_mut(&mut self.children);
        if let Some(siblings) = children.get_mut(&parent) {
            siblings.remove(&id);
            if siblings.is_empty() {
                children.remove(&parent);
            }
        }
    }

    pub fn reparent(&mut self, id: NodeId, parent: Option<NodeId>) -> Result<(), SceneError> {
        let old = self.node(id).ok_or(SceneError::MissingNode(id))?.parent;
        if old == parent {
            return Ok(());
        }
        let mut ancestor = parent;
        while let Some(p) = ancestor {
            if p == id {
                return Err(SceneError::Cycle(id));
            }
            ancestor = self
                .node(p)
                .ok_or(SceneError::MissingParent { id, parent: p })?
                .parent;
        }

        self.node_mut(id)?.parent = parent;
        self.unlink(id, old);
        Arc::make_mut(&mut self.children)
            .entry(parent)
            .or_default()
            .insert(id);
        Ok(())
    }

    pub fn remove(&mut self, id: NodeId) -> Result<(), SceneError> {
        let parent = self.node(id).ok_or(SceneError::MissingNode(id))?.parent;
        self.unlink(id, parent);
        let mut stack = vec![id];
        let children = Arc::make_mut(&mut self.children);
        while let Some(id) = stack.pop() {
            self.nodes.remove(&id);
            if let Some(descendants) = children.remove(&Some(id)) {
                stack.extend(descendants);
            }
        }
        Ok(())
    }

    /// Visit the forest once, without using the call stack even for long chains.
    /// Every node has at most one parent, so a disconnected component with no
    /// missing parent must contain a cycle.
    pub fn worlds(&self) -> Result<Worlds, SceneError> {
        let mut worlds = Worlds::new();
        let mut stack: Vec<_> = self.child_ids(None).collect();
        while let Some(id) = stack.pop() {
            let node = &self.nodes[&id];
            let mut world = World {
                transform: node.local_transform(),
                visible: node.visible,
            };
            if let Some(parent) = node.parent {
                let parent = worlds[&parent];
                world.transform = parent.transform * world.transform;
                world.visible &= parent.visible;
            }
            if !world.transform.is_finite() {
                return Err(SceneError::InvalidTransform(id));
            }
            worlds.insert(id, world);
            stack.extend(self.child_ids(Some(id)));
        }
        if worlds.len() != self.nodes.len() {
            for node in self.nodes() {
                if let Some(parent) = node.parent
                    && !self.nodes.contains_key(&parent)
                {
                    return Err(SceneError::MissingParent {
                        id: node.id,
                        parent,
                    });
                }
            }
            if let Some(&id) = self.nodes.keys().find(|id| !worlds.contains_key(id)) {
                return Err(SceneError::Cycle(id));
            }
        }
        Ok(worlds)
    }
}
