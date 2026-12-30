use glam::{IVec2, Vec2, Vec3};
use kestrel_project::*;
use serde_json::json;

fn grid() -> Project {
    Project::from_json(&json!({"version":1,"nodes":[
        {"id":1,"components":{"world":{"mode":"2d"}}},
        {"id":2,"components":{"tiles":{"rows":["sssss","ggwgg","ggbgg","ggwgg","sssss"]}}},
        {"id":3,"translation":[0.5,2.5,0.],"components":{"player":{"speed":5,"radius":0.24,"bounds":[0.25,0.25,4.75,4.75]}}},
        {"id":4,"translation":[4.5,2.5,0.],"components":{"pickup":{"radius":0.2}}}
    ]}).to_string()).unwrap()
}

#[test]
fn painting_changes_collisions_and_autoplay_in_one_revision() {
    let mut p = grid();
    let b = p.simulation.board.as_ref().unwrap();
    let new = b.paint(&[IVec2::new(2, 2)], 'w', false).unwrap();
    assert_eq!(new.rows[2], "ggwgg");
    let patch = json!({"patch":{"base_revision":0,"ops":[{"op":"set_component","id":2,"key":"tiles","value":new}]}});
    assert!(p.invoke("autoplay", &patch).is_err());
    assert_eq!(p.invoke("autoplay", &json!({})).unwrap()["complete"], true);
    p.invoke("apply", &patch).unwrap();
    let board = p.simulation.board.as_ref().unwrap();
    let point = board.slide(Vec2::new(1., 2.5), Vec2::new(4., 0.), 0.24);
    assert!((1.74..1.77).contains(&point.x));
    assert!(p.invoke("autoplay", &json!({})).is_err());
    p.undo().unwrap();
    assert_eq!(p.invoke("autoplay", &json!({})).unwrap()["complete"], true);
    assert_eq!(p.simulation.tick, 0);
    assert_eq!(p.scene().revision(), 2);
}

#[test]
fn flood_fill_stays_inside_the_region_and_validates_the_spawn() {
    let mut p = grid();
    let b = p.simulation.board.as_ref().unwrap();
    let new = b.paint(&[IVec2::new(0, 1)], 's', true).unwrap();
    assert_eq!(new.rows[1], "sswgg");
    assert_eq!(new.rows[2], "ssbgg");
    assert!(b.paint(&[IVec2::new(22, 1)], 'f', true).is_err());
    assert!(b.paint(&[IVec2::ZERO], '?', false).is_err());
    let patch = json!({"patch":{"base_revision":0,"ops":[{"op":"set_component","id":2,"key":"tiles","value":new}]}});
    assert!(p.invoke("apply", &patch).is_err());
    assert_eq!(p.scene().revision(), 0);
}

#[test]
fn transform_clips_follow_their_parent_and_do_not_advance_on_seek() {
    let mut p=Project::from_json(&json!({"version":1,"nodes":[
        {"id":1,"components":{"animation":{"frames":4,"playback":"ping_pong","keys":[
            {"frame":0,"ease":"linear","translation":[0,0,0]},{"frame":4,"translation":[4,0,0]}]}}},
        {"id":2,"parent":1,"translation":[0,3,0]}
    ]}).to_string()).unwrap();
    let sim = &mut p.simulation;
    sim.seek_animation(Some(3));
    assert_eq!(sim.tick, 0);
    assert_eq!(sim.object(2).unwrap().center(), Vec3::new(3., 3., 0.));
    sim.seek_animation(None);
    for x in [1., 2., 3., 4., 3., 2., 1., 0.] {
        sim.step(Controls::default()).unwrap();
        assert_eq!(sim.object(2).unwrap().center(), Vec3::new(x, 3., 0.));
    }
    assert_eq!(p.scene().node(1).unwrap().translation, Vec3::ZERO);
}
#[test]
fn malformed_animation_is_rejected_before_it_can_replace_the_scene() {
    let mut p = grid();
    for clip in [
        json!({"keys":[]}),
        json!({"keys":[{"frame":0},{"frame":0}]}),
        json!({"keys":[{"frame":80},{"frame":50}]}),
        json!({"keys":[{"frame":121}]}),
        json!({"keys":[{"frame":0,"scale":[0,1,1]}]}),
        json!({"keys":[{"frame":0,"rotation":[0,0,0,0]}]}),
        json!({"keys":[{"frame":0,"scale":[-1,1,1]}]}),
        json!({"playback":"bogus","keys":[{"frame":0}]}),
    ] {
        let op = json!({"patch":{"base_revision":0,"ops":[{"op":"set_component","id":4,"key":"animation","value":clip}]}});
        assert!(p.invoke("apply", &op).is_err());
        assert_eq!(p.scene().revision(), 0);
    }
}

#[cfg(feature = "import")]
#[test]
fn bad_asset_fails_preview_and_commit() {
    let mut p = grid();
    let patch = json!({"patch":{"base_revision":0,"ops":[
        {"op":"add","node":{"id":5,"components":{"sprite":{},"asset":{"format":"png","data":"AAAA"}}}}
    ]}});
    for kind in ["preview", "apply"] {
        assert!(p.invoke(kind, &patch).is_err());
    }
    assert_eq!(p.scene().revision(), 0);
}

#[test]
fn garden_is_solvable_and_all_samples_start_cleanly() {
    for (name, data) in SAMPLES {
        let mut p = Project::from_json(data).unwrap();
        assert_eq!(p.observe()["faults"], json!([]));
        if p.simulation.has_goal() {
            let r = p.invoke("autoplay", &json!({})).unwrap();
            assert_eq!(r["complete"], true, "{name}");
            assert_eq!(r["faults"], json!([]));
        }
    }
}
