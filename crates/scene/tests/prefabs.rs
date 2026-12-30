use glam::Vec3;
use kestrel_scene::{Edit, Prefab, Scene, SceneError};
use serde_json::json;

#[test]
fn subtree_capture_detaches_the_root_and_instances_are_independent() {
    let mut scene = Scene::from_json(
        r#"{"nodes":[
        {"id":7,"name":"Parent","translation":[0,10,0],"visible":false},
        {"id":4,"name":"Tree","parent":7,"translation":[1,0,0]},
        {"id":1,"name":"Leaf","parent":2,"components":{"custom":{"reference":4}}},
        {"id":2,"name":"Branch","parent":4,"translation":[0,0,2]}
    ]}"#,
    )
    .unwrap();
    let prefab = scene.prefab(4).unwrap();
    assert_eq!(prefab.nodes().len(), 3);
    assert_eq!(prefab.root().parent, None);
    assert_eq!(prefab.root().translation, Vec3::X);
    let prefab = Prefab::from_json(&prefab.to_json().unwrap()).unwrap();
    let first = scene.instantiate(&prefab, None).unwrap();
    assert_eq!(first.root, first.ids[&4]);
    assert!(scene.is_visible(first.ids[&1]));
    assert_eq!(
        scene.node(first.ids[&1]).unwrap().parent,
        Some(first.ids[&2])
    );
    assert_eq!(scene.node(first.ids[&2]).unwrap().parent, Some(first.root));
    assert_eq!(
        scene
            .world_transform(first.ids[&1])
            .unwrap()
            .w_axis
            .truncate(),
        Vec3::new(1., 0., 2.)
    );
    let second = scene.instantiate(&prefab, Some(7)).unwrap();
    assert_eq!(scene.node(second.root).unwrap().parent, Some(7));
    assert!(!scene.is_visible(second.ids[&1]));
    assert_eq!(
        scene
            .world_transform(second.ids[&1])
            .unwrap()
            .w_axis
            .truncate(),
        Vec3::new(1., 10., 2.)
    );
    assert!(second.ids.values().all(|&id| id > first.ids[&1]));
    assert_eq!(scene.len(), 10);

    scene
        .edit(Edit::SetComponent {
            id: first.ids[&1],
            key: "custom".into(),
            value: json!(false),
        })
        .unwrap();
    for id in [1, second.ids[&1]] {
        assert_eq!(
            scene.node(id).unwrap().components["custom"],
            json!({"reference":4})
        );
    }
    scene.undo().unwrap();
    scene.undo().unwrap();
    assert_eq!(scene.len(), 7);
    assert!(second.ids.values().all(|&id| scene.node(id).is_none()));
    scene.redo().unwrap();
    assert!(second.ids.values().all(|&id| scene.node(id).is_some()));
}

#[test]
fn prefab_validation_and_instancing_fail_without_partial_insertions() {
    assert!(matches!(
        Prefab::from_json("{}"),
        Err(SceneError::PrefabRoots(0))
    ));
    assert!(matches!(
        Prefab::from_json(r#"{"nodes":[{},{}]}"#),
        Err(SceneError::PrefabRoots(2))
    ));
    let prefab = Prefab::from_json(r#"{"nodes":[{"id":5},{"id":4,"parent":5}]}"#).unwrap();
    let mut scene = Scene::new("Target");
    assert!(matches!(
        scene.instantiate(&prefab, Some(777)),
        Err(SceneError::MissingParent { .. })
    ));
    assert_eq!(scene.next_id(), Some(1));
    assert!(scene.is_empty());

    let mut limited = Scene::from_json(r#"{"next_id":4294967295}"#).unwrap();
    assert!(matches!(
        limited.instantiate(&prefab, None),
        Err(SceneError::IdExhausted)
    ));
    assert_eq!(limited.next_id(), Some(u32::MAX));
    assert_eq!(limited.revision(), 0);
    assert!(limited.is_empty());
}

#[test]
fn instance_and_per_node_overrides_commit_in_one_transaction() {
    let prefab = Prefab::from_json(r#"{"nodes":[{"id":500},{"id":3,"parent":500}]}"#).unwrap();
    let mut target = Scene::default();
    let instance = target
        .transaction(0, |tx| {
            let instance = tx.instantiate(&prefab, None)?;
            tx.edit(&Edit::Rename {
                id: instance.ids[&3],
                name: "Overridden".into(),
            })?;
            Ok(instance)
        })
        .unwrap();
    assert_eq!(target.node(instance.ids[&3]).unwrap().name, "Overridden");
    assert_eq!(target.revision(), 1);
    target.undo().unwrap();
    assert!(target.is_empty());
}
