use glam::{Mat4, Quat, Vec3};
use kestrel_scene::{Edit, Node, Scene, SceneError};
use serde_json::{Value, json};

const EDITOR: &str = r#"{"version":1,"name":"Demo","nodes":[{"id":1,"name":"A","parent":null,"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1],"visible":true,"components":{"mesh":{"shape":"cube"}}}]}"#;

#[test]
fn readme_patch_applies_to_the_documented_editor_scene() {
    let mut snippets = include_str!("../README.md")
        .split("```json")
        .skip(1)
        .map(|s| s.split("```").next().unwrap().trim());
    let mut scene = Scene::from_json(snippets.next().unwrap()).unwrap();
    assert_eq!(scene.apply_patch_json(snippets.next().unwrap()).unwrap(), 1);
    assert_eq!(scene.name(), "Example");
    assert_eq!(scene.len(), 1);
    assert_eq!(scene.node(2).unwrap().translation, Vec3::new(1., 2., 3.));
    assert!(scene.node(2).unwrap().parent.is_none());
    scene.undo().unwrap();
    assert_eq!(
        scene.to_json().unwrap(),
        Scene::from_json(EDITOR).unwrap().to_json().unwrap()
    );
}

#[test]
fn floating_point_components_keep_all_representable_digits() {
    let mut scene = Scene::new("Precision");
    let mut node = Node::new(9, "Sample");
    node.components
        .insert("speed".into(), json!(1.0_f64 / 11.0));
    scene.insert(node).unwrap();
    let reloaded = Scene::from_json(&scene.to_json().unwrap()).unwrap();
    assert_eq!(scene.node(9), reloaded.node(9));
}

#[test]
fn editor_schema_is_flat_and_components_are_open() {
    let mut scene = Scene::from_json(EDITOR).unwrap();
    assert_eq!(scene.name(), "Demo");
    assert_eq!(scene.node(1).unwrap().components["mesh"]["shape"], "cube");
    assert_eq!(scene.world_transform(1), Some(Mat4::IDENTITY));

    let data = json!({"list":[false, null, "Ω", 42], "nested":{"large":u64::MAX}});
    scene
        .edit(Edit::SetComponent {
            id: 1,
            key: "game.ai/target".into(),
            value: data.clone(),
        })
        .unwrap();
    let encoded = scene.to_json().unwrap();
    let document: Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(document.as_object().unwrap().len(), 3);
    assert_eq!(document["version"], 1);
    let node = &document["nodes"][0];
    assert_eq!(node.as_object().unwrap().len(), 8);
    assert_eq!(node["translation"], json!([0., 0., 0.]));
    assert_eq!(node["rotation"], json!([0., 0., 0., 1.]));
    assert_eq!(node["scale"], json!([1., 1., 1.]));
    assert_eq!(node["components"]["game.ai/target"], data);
    assert_eq!(serde_json::to_value(&scene).unwrap(), document);
    let loaded: Scene = serde_json::from_value(document).unwrap();
    assert_eq!(loaded.to_json().unwrap(), encoded);
    assert_eq!(loaded.revision(), 0);
    assert!(!loaded.can_undo());
}

#[test]
fn missing_fields_and_ids_default_without_clashing_with_later_nodes() {
    let scene = Scene::from_json(r#"{"nodes":[{},{"id":0},{"id":1,"parent":0},{}]}"#).unwrap();
    assert_eq!(scene.name(), "Untitled");
    assert_eq!(scene.node(2), Some(&Node::new(2, "")));
    assert_eq!(
        scene.nodes().map(|n| n.id).collect::<Vec<_>>(),
        [0, 1, 2, 3]
    );
    assert_eq!(scene.next_id(), Some(4));
    assert!(scene.is_visible(1));
    assert!(scene.node(20).is_none());
    assert!(scene.world_transform(20).is_none());
    assert!(!scene.is_visible(20));
    assert_eq!(scene.children(20).count(), 0);
    assert!(Scene::from_json("{}").unwrap().is_empty());
}

#[test]
fn out_of_order_hierarchy_composes_trs_and_visibility() {
    let mut scene = Scene::from_json(
        r#"{"nodes":[
        {"id":2,"name":"Item","parent":5,"translation":[1,0,0],"components":{"tag":null}},
        {"id":1,"name":"Item","parent":2,"translation":[0,1,0],"components":{"tag":42}},
        {"id":4,"parent":5,"visible":false},
        {"id":5,"translation":[10,0,0],"rotation":[0,0,2,2],"scale":[2,3,4],"visible":false},
        {"id":7}
    ]}"#,
    )
    .unwrap();
    let world = scene.world_transform(1).unwrap();
    assert!(
        world
            .transform_point3(Vec3::ZERO)
            .abs_diff_eq(Vec3::new(7., 2., 0.), 1e-5)
    );
    assert!(
        world
            .transform_vector3(Vec3::Z)
            .abs_diff_eq(Vec3::Z * 4., 1e-5)
    );
    assert!(scene.node(5).unwrap().rotation.is_normalized());
    assert!(scene.node(1).unwrap().visible);
    assert!(!scene.is_visible(1));
    assert_eq!(scene.roots().map(|n| n.id).collect::<Vec<_>>(), [5, 7]);
    assert_eq!(
        scene.descendants(5).map(|n| n.id).collect::<Vec<_>>(),
        [2, 1, 4]
    );
    assert_eq!(scene.children(5).map(|n| n.id).collect::<Vec<_>>(), [2, 4]);
    assert_eq!(scene.visible_nodes().map(|n| n.id).collect::<Vec<_>>(), [7]);
    assert_eq!(scene.find_by_name("Item").count(), 2);
    assert_eq!(scene.with_component("tag").count(), 2);

    scene
        .edit(Edit::Reparent {
            id: 2,
            parent: Some(7),
        })
        .unwrap();
    assert!(scene.is_visible(1));
    assert!(!scene.is_visible(4));
    assert_eq!(
        scene.world_transform(1),
        Some(Mat4::from_translation(Vec3::new(1., 1., 0.)))
    );
    scene.edit(Edit::Remove { id: 7 }).unwrap();
    assert_eq!(scene.nodes().map(|n| n.id).collect::<Vec<_>>(), [4, 5]);
    scene.undo().unwrap();
    assert!(scene.is_visible(1));
    scene.undo().unwrap();
    assert_eq!(scene.world_transform(1), Some(world));
    assert!(!scene.is_visible(1));
}

#[test]
fn bad_documents_do_not_produce_partial_scenes() {
    assert!(matches!(
        Scene::from_json(r#"{"version":2}"#),
        Err(SceneError::UnsupportedVersion(2))
    ));
    assert!(matches!(
        Scene::from_json(r#"{"nodes":[{"id":4},{"id":4}]}"#),
        Err(SceneError::DuplicateId(4))
    ));
    assert!(matches!(
        Scene::from_json(r#"{"nodes":[{"id":1,"parent":99}]}"#),
        Err(SceneError::MissingParent { id: 1, parent: 99 })
    ));
    assert!(matches!(
        Scene::from_json(r#"{"nodes":[{"id":1,"parent":2},{"id":2,"parent":1},{"id":3}]}"#),
        Err(SceneError::Cycle(_))
    ));
    for json in [
        "not json",
        "[]",
        r#"{"nodes":[{"id":1,"parent":1}]}"#,
        r#"{"nodes":[{"id":-1}]}"#,
        r#"{"nodes":[{"id":4294967296}]}"#,
        r#"{"nodes":[{"id":null}]}"#,
        r#"{"nodes":[{"rotation":[0,0,0,0]}]}"#,
        r#"{"nodes":[{"translation":[1,2]}]}"#,
        r#"{"nodes":[{"translation":[1e40,0,0]}]}"#,
        r#"{"nodes":[{"scale":[1e30,1,1]},{"parent":1,"scale":[1e30,1,1]}]}"#,
        r#"{"nodes":[{"id":1}],"next_id":1}"#,
        r#"{"next_id":4294967297}"#,
    ] {
        assert!(Scene::from_json(json).is_err(), "accepted {json}");
    }
}

#[test]
fn extreme_finite_quaternions_are_normalized_and_nonfinite_values_rejected() {
    let mut scene = Scene::new("Rotations");
    for (id, s) in [(1, 1e-35), (2, 1e35)] {
        let mut node = Node::new(id, "");
        node.rotation = Quat::from_xyzw(s, 0., s, 0.);
        scene.insert(node).unwrap();
        assert!(scene.node(id).unwrap().rotation.is_normalized());
    }
    let before = scene.to_snapshot_json().unwrap();
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut node = Node::new(5, "");
        node.scale.x = value;
        assert!(matches!(
            scene.insert(node),
            Err(SceneError::InvalidTransform(5))
        ));
    }
    assert_eq!(scene.to_snapshot_json().unwrap(), before);
}

#[test]
fn deep_hierarchies_load_query_and_remove_iteratively() {
    const DEPTH: u32 = 10_000;
    let mut source = Scene::new("Deep");
    source
        .transaction(0, |tx| {
            for id in 1..=DEPTH {
                let mut node = Node::new(id, "");
                node.parent = (id > 1).then_some(id - 1);
                node.translation = Vec3::Y;
                tx.insert(node)?;
            }
            Ok(())
        })
        .unwrap();
    let mut loaded = Scene::from_json(&source.to_json().unwrap()).unwrap();
    assert_eq!(loaded.descendants(1).count(), DEPTH as usize - 1);
    assert_eq!(
        loaded.world_transform(DEPTH).unwrap().w_axis.y,
        DEPTH as f32
    );
    loaded.edit(Edit::Remove { id: 1 }).unwrap();
    assert!(loaded.is_empty());
    loaded.undo().unwrap();
    assert_eq!(loaded.len(), DEPTH as usize);
}
