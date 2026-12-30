use kestrel_project::{Controls, HitKind, Project, SAMPLES, SenseConfig};
use serde_json::{Value, json};

fn world(nodes: Value) -> Project {
    Project::from_json(&json!({"name":"Sensor rig","version":1,"nodes":nodes}).to_string()).unwrap()
}
fn forward() -> SenseConfig {
    SenseConfig {
        rays: 1,
        ..Default::default()
    }
}
#[test]
fn blockers_occlude_until_a_live_switch_opens_the_door() {
    let mut p = world(json!([
        {"id":1,"name":"Deck","components":{"world":{"mode":"2d"}}},
        {"id":2,"name":"Pilot","components":{"player":{}}},
        {"id":3,"name":"Switch","components":{"trigger":{"channel":2,"action":true}}},
        {"id":4,"name":"Door","translation":[0,-2,0],"components":{"blocker":{"half_extents":[1,0.25]},"receiver":{"channel":2,"show_when_on":false}}},
        {"id":5,"name":"Prize","translation":[0,-4,0],"components":{"pickup":{}}},
        {"id":6,"name":"Enemy","translation":[2,0,0],"components":{"hazard":{},"agent":{}}}
    ]));
    let before = p.observe();
    let scan = p
        .simulation
        .sense(SenseConfig {
            rays: 4,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(scan.tick, 0);
    assert_eq!(scan.rays[0].hit.unwrap().id, 4);
    assert_eq!(scan.rays[0].hit.unwrap().kind, HitKind::Blocker);
    assert!((scan.rays[0].distance - 1.75).abs() < 1e-4);
    assert_eq!(scan.contacts.len(), 3);
    assert!(scan.contacts[0].ready && scan.contacts[0].action);
    assert!(scan.contacts[1].hazard && scan.contacts[1].decision.is_some());
    assert_eq!(scan.contacts[1].bearing, 90.);
    assert!(scan.contacts[2].pickup && !scan.contacts[2].visible);
    assert_eq!(scan.contacts[2].occluded_by, Some(4));
    let narrow = p
        .invoke("sense", &json!({"rays":3,"fov":30,"visible_only":true}))
        .unwrap();
    assert_eq!(narrow["rays"][0]["heading"], -15.);
    assert_eq!(narrow["rays"][2]["heading"], 15.);
    assert_eq!(narrow["contacts"].as_array().unwrap().len(), 1);
    assert_eq!(before, p.observe());
    p.simulation
        .step(Controls {
            action: true,
            ..Default::default()
        })
        .unwrap();
    let scan = p.simulation.sense(forward()).unwrap();
    assert!(scan.rays[0].hit.is_none());
    assert!(scan.contacts.iter().find(|o| o.id == 5).unwrap().visible);
    assert_eq!(p.simulation.tick, 1);
}
#[test]
fn solid_tiles_clip_rays_approaching_from_outside_the_board() {
    let p = world(json!([
      {"id":1,"name":"Sky","components":{"world":{"mode":"2d"}}},
      {"id":2,"name":"Island","translation":[-1,-3,0],"components":{"tiles":{"rows":[".s.",".g.",".g."]}}}
    ]));
    for (at, yaw, dist) in [
        ([0.5, 1., 0.], 0., 3.),
        ([4., -2.5, 0.], -90., 3.),
        ([-4., -2.5, 0.], 90., 4.),
    ] {
        let scan = p
            .simulation
            .sense(SenseConfig {
                origin: Some(at.into()),
                heading: Some(yaw),
                ..forward()
            })
            .unwrap();
        assert_eq!(scan.rays[0].hit.unwrap().kind, HitKind::Tile);
        assert!((scan.rays[0].distance - dist).abs() < 1e-4);
    }
    let scan = p
        .simulation
        .sense(SenseConfig {
            origin: Some([0.5, 1., 0.].into()),
            range: 2.9,
            ..forward()
        })
        .unwrap();
    assert!(scan.rays[0].hit.is_none());
}
#[test]
fn dynamic_and_fixed_bodies_occlude_but_sensors_do_not() {
    for two in [true, false] {
        let point = |n: f32| if two { [0., -n, 0.] } else { [0., 0., -n] };
        let p = world(json!([
            {"id":1,"name":"Sky","components":{"world":{"mode":if two{"2d"}else{"3d"}}}},
            {"id":2,"name":"Sensor","translation":point(1.),"components":{"body":{"kind":"fixed","sensor":true}}},
            {"id":3,"name":"Solid","translation":point(3.),"components":{"body":{"kind":"dynamic"}}},
            {"id":4,"name":"Prize","translation":point(4.),"components":{"pickup":{}}}
        ]));
        let scan = p
            .simulation
            .sense(SenseConfig {
                origin: Some([0., 0., 0.].into()),
                ..forward()
            })
            .unwrap();
        assert_eq!(scan.rays[0].hit.unwrap().kind, HitKind::Body);
        assert_eq!(scan.rays[0].hit.unwrap().id, 3);
        assert!((scan.rays[0].distance - 2.5).abs() < 1e-4);
        assert_eq!(scan.contacts[0].occluded_by, Some(3));
    }
}
#[test]
fn walking_origin_and_downward_terrain_queries_follow_world_coordinates() {
    let p = Project::from_json(SAMPLES.iter().find(|e| e.0 == "vault").unwrap().1).unwrap();
    let cam = p.simulation.walk_camera().unwrap();
    let scan = p.simulation.sense(forward()).unwrap();
    assert!((scan.origin - cam.eye).length() < 1e-5);
    assert!((scan.rays[0].direction - cam.forward).length() < 1e-5);
    let p = world(
        json!([{"id":1,"name":"Plateau","translation":[0,2,0],"components":{"terrain":{"cells":8,"height_scale":0}}}]),
    );
    let scan = p
        .simulation
        .sense(SenseConfig {
            origin: Some([0.2, 9., 0.2].into()),
            pitch: Some(90.),
            ..forward()
        })
        .unwrap();
    assert_eq!(scan.rays[0].hit.unwrap().kind, HitKind::Terrain);
    assert!((scan.rays[0].distance - 7.).abs() < 1e-4);
}
#[test]
fn invalid_or_excessive_scans_are_refused() {
    let mut p = world(json!([{"id":1,"name":"Zone","components":{"world":{"mode":"2d"}}}]));
    for a in [
        json!({"contacts":65}),
        json!({"rays":129}),
        json!({"rays":0}),
        json!({"fov":361}),
        json!({"range":513}),
        json!({"pitch":3}),
        json!({"heading":36001}),
        json!({"origin":[0,0]}),
        json!({"distance":10}),
    ] {
        assert!(p.invoke("sense", &a).is_err(), "{a}");
    }
}
