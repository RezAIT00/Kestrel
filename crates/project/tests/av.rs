use kestrel_project::*;
use serde_json::{Value, json};

fn node(component: &str, settings: Value) -> Result<Project> {
    Project::from_json(
        &json!({"name":"AV","version":1,"nodes":[{"id":1,"components":{(component):settings}}]})
            .to_string(),
    )
}

#[test]
fn particle_presets_supply_consistent_defaults_and_reject_excess_work() {
    let schema = describe();
    for (key, preset) in schema["particle_presets"].as_object().unwrap() {
        let p = node("particles", json!({"preset":key})).unwrap();
        let e = p.simulation.emitters[0].1;
        assert_eq!(serde_json::to_value(e).unwrap(), *preset);
        assert!(e.capacity() <= 4096);
    }
    for settings in [
        json!({"preset":"bad"}),
        json!({"rate":-1}),
        json!({"size":0}),
        json!({"lifetime":0}),
        json!({"rate":2000,"lifetime":3}),
        json!({"lifetme":1.}),
    ] {
        assert!(node("particles", settings).is_err());
    }
    let nodes = (1..=6)
        .map(|id| json!({"id":id,"components":{"particles":{"rate":1600,"lifetime":2}}}))
        .collect::<Vec<_>>();
    let data = json!({"version":1,"name":"Over budget","nodes":nodes});
    let Err(error) = Project::from_json(&data.to_string()) else {
        panic!("expected a storage error")
    };
    assert!(error.0.contains("16384"));
}

#[test]
fn controls_accept_safe_audio_settings_only() {
    for settings in [
        json!({"volume":-0.1}),
        json!({"pitch":0}),
        json!({"near":4,"far":3}),
        json!({"pan":1.1}),
        json!({"clip":"wav"}),
        json!({"data":"not a clip"}),
        json!({"trigger":"missing"}),
    ] {
        assert!(node("audio", settings).is_err());
    }
    let p = node(
        "audio",
        json!({"clip":"impact","trigger":"hurt","own_events":true}),
    )
    .unwrap();
    assert_eq!(p.simulation.sounds.len(), 1);
    assert_eq!(p.simulation.sounds[0].1.trigger, SoundTrigger::Hurt);
}

#[test]
fn cues_include_stable_owners_and_completion_remains_global() {
    let data = json!({"version":1,"name":"Delivery","nodes":[
        {"id":5,"components":{"player":{}}},{"id":12,"components":{"pickup":{}}},
        {"id":13,"components":{"script":kestrel_project::Script::from_module(include_bytes!("../../script/tests/fixtures/ping.wasm")).unwrap()}}
    ]});
    let mut p = Project::from_json(&data.to_string()).unwrap();
    p.simulation.step(Controls::default()).unwrap();
    let owners: Vec<_> = p.simulation.events().map(|(id, _)| id).collect();
    assert_eq!(owners, [Some(13), Some(12), None]);
    p.simulation.step(Controls::default()).unwrap();
    assert_eq!(p.simulation.events().count(), 1);
    assert_eq!(p.simulation.events().next().unwrap().0, Some(13));
}

#[cfg(feature = "import")]
#[test]
fn bad_embedded_audio_is_rejected_before_commit() {
    let mut p = node("audio", json!({"clip":"click"})).unwrap();
    for data in ["...", "bm90IHdhdmU="] {
        let patch = json!({"base_revision":0,"ops":[{"op":"set_component","id":1,"key":"audio","value":{"clip":"wav","data":data}}]});
        assert!(p.apply(&serde_json::from_value(patch).unwrap()).is_err());
        assert_eq!(p.scene().revision(), 0);
        assert_eq!(p.simulation.sounds[0].1.clip, ClipSource::Click);
    }
}
