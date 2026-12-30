use crate::{Node, NodeId, Scene, SceneError, graph::Graph};
use glam::{Quat, Vec3};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// An ordered batch. A revision is mandatory even for an empty patch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    pub base_revision: u64,
    pub ops: Vec<Edit>,
}

// A missing field means "unchanged". Explicit null is a malformed vector.
fn supplied<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// One operation in a patch. See the crate documentation for the JSON spelling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Add {
        #[serde(deserialize_with = "crate::wire::object")]
        node: Node,
    },
    Remove {
        id: NodeId,
    },
    Rename {
        id: NodeId,
        name: String,
    },
    RenameScene {
        name: String,
    },
    Reparent {
        id: NodeId,
        // Require an explicit null to detach a node.
        #[serde(deserialize_with = "Option::deserialize")]
        parent: Option<NodeId>,
    },
    SetVisible {
        id: NodeId,
        visible: bool,
    },
    SetTransform {
        id: NodeId,
        #[serde(
            default,
            deserialize_with = "supplied",
            skip_serializing_if = "Option::is_none"
        )]
        translation: Option<Vec3>,
        #[serde(
            default,
            deserialize_with = "supplied",
            skip_serializing_if = "Option::is_none"
        )]
        rotation: Option<Quat>,
        #[serde(
            default,
            deserialize_with = "supplied",
            skip_serializing_if = "Option::is_none"
        )]
        scale: Option<Vec3>,
    },
    SetComponent {
        id: NodeId,
        key: String,
        value: Value,
    },
    RemoveComponent {
        id: NodeId,
        key: String,
    },
}

/// Staged edits inside [`Scene::transaction`]. Propagate errors with `?` to
/// abort the whole transaction. World transforms are rebuilt at commit.
pub struct Transaction {
    pub(crate) graph: Graph,
    pub(crate) next_id: u64,
}

impl Transaction {
    /// Read the result of earlier operations in this transaction.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.graph.node(id)
    }

    pub fn next_id(&self) -> Option<NodeId> {
        self.next_id.try_into().ok()
    }

    pub fn insert(&mut self, node: Node) -> Result<(), SceneError> {
        let id = node.id;
        if let Some(parent) = node.parent
            && self.node(parent).is_none()
        {
            return Err(SceneError::MissingParent { id, parent });
        }
        self.graph.insert(node)?;
        self.next_id = self.next_id.max(u64::from(id) + 1);
        Ok(())
    }

    pub fn spawn(
        &mut self,
        name: impl Into<String>,
        parent: Option<NodeId>,
    ) -> Result<NodeId, SceneError> {
        let id = self.next_id().ok_or(SceneError::IdExhausted)?;
        let mut node = Node::new(id, name);
        node.parent = parent;
        self.insert(node)?;
        Ok(id)
    }

    /// Apply one edit against the staged state, checking local invariants
    /// before changing it.
    pub fn edit(&mut self, edit: &Edit) -> Result<(), SceneError> {
        match edit {
            Edit::Add { node } => self.insert(node.clone())?,
            Edit::Remove { id } => self.graph.remove(*id)?,
            Edit::Rename { id, name } => self.graph.node_mut(*id)?.name.clone_from(name),
            Edit::RenameScene { name } => self.graph.name.clone_from(name),
            Edit::Reparent { id, parent } => self.graph.reparent(*id, *parent)?,
            Edit::SetVisible { id, visible } => self.graph.node_mut(*id)?.visible = *visible,
            Edit::SetTransform {
                id,
                translation,
                rotation,
                scale,
            } => {
                if translation.is_none() && rotation.is_none() && scale.is_none() {
                    return Err(SceneError::EmptyTransformEdit(*id));
                }
                let node = self.graph.node_mut(*id)?;
                let old = (node.translation, node.rotation, node.scale);
                node.translation = translation.unwrap_or(node.translation);
                node.rotation = rotation.unwrap_or(node.rotation);
                node.scale = scale.unwrap_or(node.scale);
                if let Err(err) = node.validate_local() {
                    (node.translation, node.rotation, node.scale) = old;
                    return Err(err);
                }
            }
            Edit::SetComponent { id, key, value } => {
                self.graph
                    .node_mut(*id)?
                    .components
                    .insert(key.clone(), value.clone());
            }
            Edit::RemoveComponent { id, key } => {
                self.graph
                    .node_mut(*id)?
                    .components
                    .remove(key)
                    .ok_or_else(|| SceneError::MissingComponent {
                        id: *id,
                        key: key.clone(),
                    })?;
            }
        }
        Ok(())
    }

    fn apply_ops(&mut self, ops: &[Edit]) -> Result<(), SceneError> {
        for (index, op) in ops.iter().enumerate() {
            self.edit(op).map_err(|source| SceneError::Operation {
                index,
                source: Box::new(source),
            })?;
        }
        Ok(())
    }
}

impl Scene {
    /// Stage a batch against a known revision and publish it as one undo step.
    /// The return value of the closure is passed back on success.
    pub fn transaction<T>(
        &mut self,
        base_revision: u64,
        apply: impl FnOnce(&mut Transaction) -> Result<T, SceneError>,
    ) -> Result<T, SceneError> {
        let mut draft = self.begin(base_revision)?;
        let result = apply(&mut draft)?;
        if self.changed(&draft) {
            let revision = self.next_revision()?;
            let worlds = draft.graph.worlds()?;
            let previous = std::mem::replace(&mut self.graph, draft.graph);
            self.worlds = worlds;
            self.revision = revision;
            self.next_id = draft.next_id;
            self.redo.clear();
            if self.history_limit > 0 {
                self.undo.push_back(previous);
                if self.undo.len() > self.history_limit {
                    self.undo.pop_front();
                }
            }
        }
        Ok(result)
    }

    fn begin(&self, base_revision: u64) -> Result<Transaction, SceneError> {
        if base_revision != self.revision {
            return Err(SceneError::RevisionConflict {
                expected: base_revision,
                actual: self.revision,
            });
        }
        Ok(Transaction {
            graph: self.graph.clone(),
            next_id: self.next_id,
        })
    }

    fn changed(&self, draft: &Transaction) -> bool {
        draft.next_id != self.next_id || !draft.graph.same_content(&self.graph)
    }

    /// Validate and show the result of a patch without touching the live scene.
    /// A preview starts with empty undo and redo histories.
    pub fn preview_patch(&self, patch: &Patch) -> Result<Self, SceneError> {
        let mut draft = self.begin(patch.base_revision)?;
        draft.apply_ops(&patch.ops)?;
        let revision = if self.changed(&draft) {
            self.next_revision()?
        } else {
            self.revision
        };
        Self::from_graph(draft.graph, draft.next_id, revision)
    }

    pub fn apply_patch(&mut self, patch: &Patch) -> Result<u64, SceneError> {
        self.transaction(patch.base_revision, |draft| draft.apply_ops(&patch.ops))?;
        Ok(self.revision)
    }

    pub fn apply_patch_json(&mut self, json: &str) -> Result<u64, SceneError> {
        self.apply_patch(&crate::wire::parse_object(json)?)
    }

    /// One local editor action, using the current revision.
    pub fn edit(&mut self, edit: Edit) -> Result<u64, SceneError> {
        self.transaction(self.revision, |draft| draft.edit(&edit))?;
        Ok(self.revision)
    }

    pub fn insert(&mut self, node: Node) -> Result<(), SceneError> {
        self.transaction(self.revision, |draft| draft.insert(node))
    }

    pub fn spawn(
        &mut self,
        name: impl Into<String>,
        parent: Option<NodeId>,
    ) -> Result<NodeId, SceneError> {
        self.transaction(self.revision, |draft| draft.spawn(name, parent))
    }
}
