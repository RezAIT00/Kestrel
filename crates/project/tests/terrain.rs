use glam::vec2;
use kestrel_project::{Controls, Project};
use serde_json::json;

fn scene() -> Project {
    Project::from_json(&json!({"version":1,"name":"Field","nodes":[
        {"id":1,"name":"Field","translation":[10,3,-8],"components":{"terrain":{"cells":12,"height_scale":0,"foliage":0,"water":false}}},
        {"id":2,"name":"Walker","translation":[10,0.3,-8],"components":{"ground":{},"player":{"bounds":[4,-14,16,-2]}}},
        {"id":3,"name":"Hat","parent":2,"translation":[0,1,0]}
    ]}).to_string()).unwrap()
}

#[test]
fn local_brush_and_ground_offsets_survive_history_and_reload() {
    let mut p = scene();
    let height = |p: &Project, id| p.simulation.object(id).unwrap().center().y;
    assert!((height(&p, 2) - 3.3).abs() < 0.0001);
    let edit = json!({"patch":{"base_revision":0,"ops":[{"op":"set_component","id":1,"key":"terrain",
        "value":{"height_scale":0,"cells":12,"edits":[{"tool":"raise","at":[0,0],"radius":2,"strength":0.8}]}}]}});
    p.invoke("preview", &edit).unwrap();
    assert!((height(&p, 3) - 4.3).abs() < 0.0001);
    p.invoke("apply", &edit).unwrap();
    assert!((height(&p, 3) - 5.1).abs() < 0.0001);
    let saved = Project::from_json(&p.scene().to_snapshot_json().unwrap()).unwrap();
    assert_eq!(height(&p, 3), height(&saved, 3));
    for _ in 0..60 {
        p.simulation
            .step(Controls {
                axis: vec2(1., 0.),
                ..Default::default()
            })
            .unwrap();
    }
    assert!((height(&p, 2) - 3.3).abs() < 0.0001);
    p.undo().unwrap();
    assert!((height(&p, 3) - 4.3).abs() < 0.0001);
    p.redo().unwrap();
    assert!((height(&p, 3) - 5.1).abs() < 0.0001);
}

#[test]
fn rejecting_invalid_terrain_settings_preserves_the_field() {
    let mut p = scene();
    for value in [
        json!({"cells":193}),
        json!({"spacing":0}),
        json!({"erosion":9}),
        json!({"foliage":1.1}),
        json!({"edits":[{"tool":"lower","at":[0,0],"radius":1,"strength":-1}]}),
    ] {
        let patch = json!({"patch":{"base_revision":0,"ops":[{"op":"set_component","id":1,"key":"terrain","value":value}]}});
        assert!(p.invoke("apply", &patch).is_err());
        assert_eq!(p.scene().revision(), 0);
        assert_eq!(
            p.simulation
                .terrain
                .as_ref()
                .unwrap()
                .height_at(vec2(10., -8.)),
            Some(3.)
        );
    }
}

#[test]
fn repeated_instantiation_reuses_validated_data_without_leaking_live_changes() {
    use glam::UVec2;
    use std::sync::Arc;
    let mut p = scene();
    let field = p.simulation.terrain.as_ref().unwrap().field.clone();
    let mut a = p.instantiate().unwrap();
    let shared = a.terrain.as_mut().unwrap();
    assert!(Arc::ptr_eq(&field, &shared.field));
    Arc::make_mut(&mut shared.field)
        .set(UVec2::new(6, 6), 9.)
        .unwrap();
    assert_eq!(shared.height_at(vec2(10., -8.)), Some(12.));
    assert_eq!(
        p.instantiate()
            .unwrap()
            .terrain
            .unwrap()
            .height_at(vec2(10., -8.)),
        Some(3.)
    );
    Arc::make_mut(&mut p.simulation.terrain.as_mut().unwrap().field)
        .set(UVec2::new(6, 6), 20.)
        .unwrap();
    p.reset().unwrap();
    assert!(Arc::ptr_eq(
        &field,
        &p.simulation.terrain.as_ref().unwrap().field
    ));
    let move_patch = json!({"patch":{"base_revision":0,"ops":[
        {"op":"rename","id":3,"name":"New hat"},
        {"op":"set_transform","id":1,"translation":[9,5,-8]}]}});
    p.invoke("apply", &move_patch).unwrap();
    let layer = p.simulation.terrain.as_ref().unwrap();
    assert!(Arc::ptr_eq(&field, &layer.field));
    assert_eq!(layer.height_at(vec2(9., -8.)), Some(5.));
    let change = json!({"patch":{"base_revision":1,"ops":[{"op":"set_component","id":1,"key":"terrain","value":{"cells":8,"seed":1234}}]}});
    p.invoke("apply", &change).unwrap();
    assert!(!Arc::ptr_eq(&field, &p.simulation.terrain.unwrap().field));
}
