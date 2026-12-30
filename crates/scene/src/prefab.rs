use crate::{Node, NodeId, Scene, SceneError, Transaction, wire};
use std::collections::BTreeMap;

/// A detached single-root subtree. The root keeps its source local transform.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefab {
    name: String,
    // Nonempty, parent before children. Only the root has no parent.
    nodes: Vec<Node>,
}

/// ID mapping for one instance. Component payloads are copied verbatim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub root: NodeId,
    pub ids: BTreeMap<NodeId, NodeId>,
}

impl Prefab {
    pub fn from_json(json: &str) -> Result<Self, SceneError> {
        let scene = Scene::from_json(json)?;
        let mut roots = scene.roots();
        let root = roots.next().ok_or(SceneError::PrefabRoots(0))?;
        let extra = roots.count();
        if extra != 0 {
            return Err(SceneError::PrefabRoots(extra + 1));
        }
        let mut prefab = scene.prefab(root.id)?;
        prefab.name = scene.name().to_owned();
        Ok(prefab)
    }

    pub fn to_json(&self) -> Result<String, SceneError> {
        wire::encode_nodes(&self.name, self.nodes.iter())
    }

    pub fn root(&self) -> &Node {
        &self.nodes[0]
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
}

impl Scene {
    pub fn prefab(&self, root: NodeId) -> Result<Prefab, SceneError> {
        let mut node = self
            .node(root)
            .ok_or(SceneError::MissingNode(root))?
            .clone();
        node.parent = None;
        let name = node.name.clone();
        let mut nodes = vec![node];
        nodes.extend(self.descendants(root).cloned());
        Ok(Prefab { name, nodes })
    }

    /// Insert a complete prefab as one undoable action.
    pub fn instantiate(
        &mut self,
        prefab: &Prefab,
        parent: Option<NodeId>,
    ) -> Result<Instance, SceneError> {
        self.transaction(self.revision(), |draft| draft.instantiate(prefab, parent))
    }
}

impl Transaction {
    /// Allocate fresh IDs in preorder. Components are opaque, so application
    /// references inside their JSON can be remapped by the caller using `ids`.
    pub fn instantiate(
        &mut self,
        prefab: &Prefab,
        parent: Option<NodeId>,
    ) -> Result<Instance, SceneError> {
        let root = self.next_id().ok_or(SceneError::IdExhausted)?;
        if self.next_id + prefab.nodes.len() as u64 > u64::from(NodeId::MAX) + 1 {
            return Err(SceneError::IdExhausted);
        }
        let mut ids = BTreeMap::new();
        for source in &prefab.nodes {
            let mut node = source.clone();
            node.id = self.next_id().ok_or(SceneError::IdExhausted)?;
            node.parent = source.parent.map(|p| ids[&p]).or(parent);
            ids.insert(source.id, node.id);
            self.insert(node)?;
        }
        Ok(Instance { root, ids })
    }
}
