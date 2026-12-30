use crate::{Node, NodeId, Scene, SceneError, VERSION, graph::Graph};
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::{fmt, marker::PhantomData};

// Serde structs also accept positional sequences, which would let [] stand
// for a scene with all default fields. Require named fields on the wire.
pub(crate) fn object<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<T, D::Error> {
    struct Object<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a JSON object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    d.deserialize_map(Object(PhantomData))
}

pub(crate) fn parse_object<'a, T: Deserialize<'a>>(json: &'a str) -> Result<T, SceneError> {
    let mut d = serde_json::Deserializer::from_str(json);
    let result = object(&mut d)?;
    d.end()?;
    Ok(result)
}

#[derive(Serialize)]
struct Document<'a> {
    version: u32,
    name: &'a str,
    nodes: Vec<&'a Node>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_id: Option<u64>,
}

impl<'a> Document<'a> {
    fn new(name: &'a str, nodes: impl Iterator<Item = &'a Node>) -> Self {
        Self {
            version: VERSION,
            name,
            nodes: nodes.collect(),
            revision: None,
            next_id: None,
        }
    }
}

pub(crate) fn encode_nodes<'a>(
    name: &'a str,
    nodes: impl Iterator<Item = &'a Node>,
) -> Result<String, SceneError> {
    Ok(serde_json::to_string(&Document::new(name, nodes))?)
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Input {
    version: u32,
    name: String,
    nodes: Vec<Map<String, Value>>,
    revision: u64,
    next_id: Option<u64>,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            version: VERSION,
            name: "Untitled".into(),
            nodes: Vec::new(),
            revision: 0,
            next_id: None,
        }
    }
}

impl Input {
    fn into_scene(self) -> Result<Scene, SceneError> {
        if self.version != VERSION {
            return Err(SceneError::UnsupportedVersion(self.version));
        }

        // Reserve explicit IDs first, including those declared later in the file.
        // Zero is a valid explicit ID. Only an absent field requests allocation.
        let max = self
            .nodes
            .iter()
            .filter_map(|obj| obj.get("id").and_then(Value::as_u64))
            .max()
            .unwrap_or(0);
        let mut next_id = self.next_id.unwrap_or_else(|| max.saturating_add(1));
        if next_id <= max || next_id > u64::from(NodeId::MAX) + 1 {
            return Err(SceneError::InvalidNextId(next_id));
        }

        let mut graph = Graph::default();
        graph.name = self.name;
        for mut obj in self.nodes {
            if !obj.contains_key("id") {
                let id = NodeId::try_from(next_id).map_err(|_| SceneError::IdExhausted)?;
                obj.insert("id".into(), Value::from(id));
                next_id += 1;
            }
            graph.insert(serde_json::from_value(Value::Object(obj))?)?;
        }
        Scene::from_graph(graph, next_id, self.revision)
    }
}

impl Scene {
    /// Load and validate an editor document or snapshot, with empty history.
    pub fn from_json(json: &str) -> Result<Self, SceneError> {
        parse_object::<Input>(json)?.into_scene()
    }

    /// Export only editor document fields, in deterministic ID order.
    pub fn to_json(&self) -> Result<String, SceneError> {
        Ok(serde_json::to_string(self)?)
    }

    /// Keep the revision and allocator when transferring a scene between tools.
    pub fn to_snapshot_json(&self) -> Result<String, SceneError> {
        let mut doc = Document::new(self.name(), self.nodes());
        doc.revision = Some(self.revision);
        doc.next_id = Some(self.next_id);
        Ok(serde_json::to_string(&doc)?)
    }
}

impl Serialize for Scene {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Document::new(self.name(), self.nodes()).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Scene {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        object::<Input, _>(deserializer)?
            .into_scene()
            .map_err(serde::de::Error::custom)
    }
}
