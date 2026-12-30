use glam::{Quat, Vec3};
use kestrel_scene::{Edit, Node, Patch, Scene, SceneError};
use serde_json::{Value, json};

fn sample() -> Scene {
    Scene::from_json(r#"{"nodes":[{"id":1,"name":"A"},{"id":2,"name":"B","parent":1}]}"#).unwrap()
}

#[test]
fn preview_matches_commit_and_a_batch_is_one_undo_step() {
    let mut scene = sample();
    let old = scene.to_json().unwrap();
    let json = r#"{"base_revision":0,"ops":[
        {"op":"rename_scene","name":"World"},
        {"op":"add","node":{"id":3,"name":"Item","parent":2,"scale":[2,2,2]}},
        {"op":"rename","id":3,"name":"Actor"},
        {"op":"set_transform","id":3,"translation":[1,2,3]},
        {"op":"set_transform","id":3,"rotation":[0,0,0,2]},
        {"op":"set_visible","id":3,"visible":false},
        {"op":"set_component","id":3,"key":"status","value":{"alive":true}},
        {"op":"set_component","id":3,"key":"status","value":null},
        {"op":"set_component","id":3,"key":"temp","value":[]},
        {"op":"remove_component","id":3,"key":"temp"},
        {"op":"reparent","id":3,"parent":null},
        {"op":"remove","id":1}
    ]}"#;
    let patch: Patch = serde_json::from_str(json).unwrap();
    let encoded = serde_json::to_string(&patch).unwrap();
    assert_eq!(patch, serde_json::from_str(&encoded).unwrap());
    let preview = scene.preview_patch(&patch).unwrap();
    assert_eq!(scene.to_json().unwrap(), old);
    assert_eq!(scene.revision(), 0);
    assert!(!scene.can_undo());
    assert_eq!(scene.apply_patch_json(json).unwrap(), 1);
    let committed = scene.to_snapshot_json().unwrap();
    assert_eq!(committed, preview.to_snapshot_json().unwrap());
    assert_eq!(scene.name(), "World");
    assert_eq!(scene.len(), 1);
    let node = scene.node(3).unwrap();
    assert_eq!(node.parent, None);
    assert_eq!(node.name, "Actor");
    assert_eq!(node.components.len(), 1);
    assert_eq!(node.components["status"], Value::Null);
    assert_eq!(node.translation, Vec3::new(1., 2., 3.));
    assert_eq!(node.scale, Vec3::splat(2.));
    assert_eq!(node.rotation, Quat::IDENTITY);
    assert!(!scene.is_visible(3));
    assert!(matches!(
        scene.apply_patch(&patch),
        Err(SceneError::RevisionConflict {
            expected: 0,
            actual: 1
        })
    ));
    assert_eq!(scene.to_snapshot_json().unwrap(), committed);

    assert_eq!(scene.undo().unwrap(), 2);
    assert_eq!(scene.to_json().unwrap(), old);
    assert!(matches!(scene.undo(), Err(SceneError::NothingToUndo)));
    assert!(matches!(
        scene.apply_patch(&patch),
        Err(SceneError::RevisionConflict {
            expected: 0,
            actual: 2
        })
    ));
    assert_eq!(scene.redo().unwrap(), 3);
    assert!(!scene.can_redo());
    assert_eq!(scene.to_json().unwrap(), preview.to_json().unwrap());
}

#[test]
fn invalid_late_op_rolls_back_everything_and_keeps_redo() {
    let mut scene = sample();
    let previous = scene.spawn("old", None).unwrap();
    scene.undo().unwrap();
    let before = scene.to_snapshot_json().unwrap();
    let patch = Patch {
        base_revision: 2,
        ops: vec![
            Edit::Add {
                node: Node::new(1000, "staged"),
            },
            Edit::SetComponent {
                id: 1,
                key: "p".into(),
                value: json!([true]),
            },
            Edit::Reparent {
                id: 1,
                parent: Some(2),
            },
        ],
    };
    for result in [
        scene.preview_patch(&patch).map(|s| s.revision()),
        scene.apply_patch(&patch),
    ] {
        assert!(
            matches!(result,Err(SceneError::Operation{index:2,source}) if matches!(*source,SceneError::Cycle(1)))
        );
    }
    assert_eq!(scene.to_snapshot_json().unwrap(), before);
    assert!(!scene.can_undo());
    assert_eq!(scene.redo().unwrap(), 3);
    assert_eq!(scene.node(previous).unwrap().name, "old");
}

#[test]
fn failed_commit_on_nonfinite_world_transform_is_atomic() {
    let mut scene = sample();
    let before = scene.to_snapshot_json().unwrap();
    let failed = scene.transaction(0, |tx| {
        tx.spawn("new", None)?;
        for id in [1, 2] {
            tx.edit(&Edit::SetTransform {
                id,
                translation: None,
                rotation: None,
                scale: Some(Vec3::splat(1e30)),
            })?;
        }
        Ok(())
    });
    assert!(matches!(failed, Err(SceneError::InvalidTransform(2))));
    assert_eq!(scene.to_snapshot_json().unwrap(), before);
    assert!(!scene.can_undo());
}

#[test]
fn invalid_patch_inputs_do_not_detach_or_erase_data() {
    let mut scene = sample();
    let before = scene.to_snapshot_json().unwrap();
    for raw in [
        r#"{"ops":[]}"#,
        r#"[0,[]]"#,
        r#"{"base_revision":0,"ops":[]}{}"#,
        r#"{"base_revision":0,"ops":[],"extra":0}"#,
    ] {
        assert!(scene.apply_patch_json(raw).is_err(), "accepted {raw}");
    }
    for op in [
        json!({"op":"add","node":{"id":1}}),
        json!({"op":"add","node":{"name":"missing id"}}),
        json!({"op":"add","node":{"id":10,"parent":42}}),
        json!({"op":"add","node":[10]}),
        json!({"op":"reparent","id":2}),
        json!({"op":"remove_component","key":"absent","id":1}),
        json!({"op":"set_transform","id":2}),
        json!({"op":"set_transform","id":2,"scale":null,"translation":[1,2,3]}),
        json!({"op":"set_transform","id":2,"rotation":[0,0,0,0]}),
        json!({"op":"set_component","id":2,"key":"missing"}),
        json!({"op":"set_visible","id":2,"visible":true,"extra":true}),
        json!({"op":"remove","id":88}),
        json!({"op":"unknown","id":2}),
    ] {
        let json = json!({"base_revision":0,"ops":[op]}).to_string();
        assert!(scene.apply_patch_json(&json).is_err(), "accepted {json}");
        assert_eq!(scene.to_snapshot_json().unwrap(), before);
    }
}

#[test]
fn edits_check_revision_before_callback_and_share_staged_values() {
    let mut scene = sample();
    let result: Result<(), _> = scene.transaction(123, |_| panic!("stale transaction ran"));
    assert!(matches!(
        result,
        Err(SceneError::RevisionConflict {
            expected: 123,
            actual: 0
        })
    ));
    let id = scene
        .transaction(0, |tx| {
            let id = tx.spawn("Child", Some(2))?;
            let edit = Edit::SetComponent {
                id,
                key: "health".into(),
                value: json!(100),
            };
            tx.edit(&edit)?;
            assert_eq!(tx.node(id).unwrap().components["health"], 100);
            Ok(id)
        })
        .unwrap();
    assert_eq!(id, 3);
    assert_eq!(scene.revision(), 1);
    scene.undo().unwrap();

    // No-op edits preserve both revision and the redo branch.
    assert_eq!(
        scene
            .edit(Edit::Rename {
                id: 1,
                name: "A".into()
            })
            .unwrap(),
        2
    );
    assert_eq!(
        scene
            .apply_patch_json(r#"{"base_revision":2,"ops":[]}"#)
            .unwrap(),
        2
    );
    assert!(scene.can_redo());
    let new_id = scene.spawn("New", None).unwrap();
    assert!(new_id > id);
    assert!(matches!(scene.redo(), Err(SceneError::NothingToRedo)));
    scene.edit(Edit::Remove { id: new_id }).unwrap();
    assert!(scene.spawn("Another", None).unwrap() > new_id);
}

#[test]
fn snapshot_retains_allocator_and_revision_without_history() {
    let mut scene = sample();
    scene.spawn("Temporary", None).unwrap();
    scene.undo().unwrap();
    let json = scene.to_snapshot_json().unwrap();
    let mut resumed = Scene::from_json(&json).unwrap();
    assert_eq!(resumed.to_snapshot_json().unwrap(), json);
    assert_eq!(resumed.next_id(), Some(4));
    assert_eq!(resumed.revision(), 2);
    assert!(!resumed.can_undo() && !resumed.can_redo());
    assert!(matches!(
        resumed.apply_patch_json(r#"{"base_revision":0,"ops":[]}"#),
        Err(SceneError::RevisionConflict { .. })
    ));
    assert_eq!(resumed.spawn("Persistent", Some(1)).unwrap(), 4);
}

#[test]
fn history_limit_discards_oldest_steps_in_both_directions() {
    let mut scene = Scene::default();
    scene.set_history_limit(2);
    for n in 1..=4 {
        scene.spawn(n.to_string(), None).unwrap();
    }
    scene.undo().unwrap();
    scene.undo().unwrap();
    assert_eq!(scene.len(), 2);
    assert!(!scene.can_undo());
    scene.set_history_limit(1);
    scene.redo().unwrap();
    assert_eq!(scene.len(), 3);
    assert!(!scene.can_redo());
    scene.set_history_limit(0);
    scene.spawn("No history", None).unwrap();
    assert!(!scene.can_undo() && !scene.can_redo());
}

#[test]
fn exhausted_ids_and_revisions_do_not_wrap() {
    let mut scene = Scene::from_json(r#"{"nodes":[{"id":4294967294}]}"#).unwrap();
    assert_eq!(scene.spawn("Last", None).unwrap(), u32::MAX);
    scene.undo().unwrap();
    assert_eq!(scene.next_id(), None);
    assert!(matches!(
        scene.spawn("Overflow", None),
        Err(SceneError::IdExhausted)
    ));
    scene.redo().unwrap();
    assert!(scene.node(u32::MAX).is_some());

    let mut max = Scene::from_json(r#"{"revision":18446744073709551615}"#).unwrap();
    assert!(matches!(
        max.spawn("Overflow", None),
        Err(SceneError::RevisionExhausted)
    ));
    assert!(max.is_empty());
    assert_eq!(max.next_id(), Some(1));
}
