use kestrel_project::{Campaign, Checkpoint, GameFile, SAMPLES};
use serde_json::{Value, json};

fn data(key: &str) -> Value {
    serde_json::from_str(SAMPLES.iter().find(|x| x.0 == key).unwrap().1).unwrap()
}
fn game() -> GameFile {
    GameFile::new(
        "Journey".into(),
        vec![
            ("launch".into(), data("starwake")),
            ("port".into(), data("beacon")),
        ],
    )
    .unwrap()
}
#[test]
fn switching_preserves_records_and_checkpoint_restarts_level() {
    let source = game().to_json().unwrap();
    let (mut project, c) = GameFile::load(&source, None).unwrap();
    let mut c = c.unwrap();
    assert!(c.advance(&project.simulation).is_err());
    project.simulation.autoplay(1000).unwrap();
    assert!(c.finish(&project.simulation));
    assert!(!c.finish(&project.simulation));
    let next = c.advance(&project.simulation).unwrap();
    assert!(next.simulation.tick == 0 && !next.simulation.environment.is_2d());
    assert!(!c.has_next());
    let checkpoint: Checkpoint =
        serde_json::from_str(&serde_json::to_string(c.checkpoint()).unwrap()).unwrap();
    assert_eq!(checkpoint.level, 1);
    assert_eq!(checkpoint.best[0].unwrap().score, project.simulation.score);
    let mut other = Campaign::new(game(), 0).unwrap();
    let mut bad = checkpoint.clone();
    bad.keys.swap(0, 1);
    assert!(other.restore(bad).is_err());
    assert_eq!(other.index(), 0);
    let mut next = other.restore(checkpoint).unwrap();
    assert_eq!(other.key(), "port");
    assert_eq!(other.status(), c.status());
    next.simulation.autoplay(1000).unwrap();
    assert!(other.finish(&next.simulation));
    assert!(other.advance(&next.simulation).is_err());
    assert_eq!(other.index(), 1);
    assert!(other.restart().unwrap().simulation.environment.is_2d());
    assert!(other.checkpoint().best.iter().all(Option::is_some));
}
#[test]
fn duplicate_keys_empty_levels_and_bad_late_scenes_are_rejected() {
    for key in [
        "LAUNCH",
        "launch",
        "../other",
        "a/b",
        "",
        "name with spaces",
    ] {
        assert!(
            GameFile::new(
                "Game".into(),
                vec![
                    ("launch".into(), data("beacon")),
                    (key.into(), data("relay"))
                ]
            )
            .is_err()
        );
    }
    assert!(GameFile::new("Game".into(), vec![]).is_err());
    assert!(
        GameFile::new(
            "Game".into(),
            vec![
                ("a".into(), data("starwake")),
                ("b".into(), json!({"version":1,"nodes":[{"id":0}]}))
            ]
        )
        .is_err()
    );
    let text = game().to_json().unwrap();
    assert!(GameFile::load(&text, Some("unknown")).is_err());
    assert_eq!(
        GameFile::load(&text, Some("port"))
            .unwrap()
            .0
            .scene()
            .name(),
        "Beacon Bay"
    );
    assert!(GameFile::load(SAMPLES[0].1, Some("launch")).is_err());
    assert!(GameFile::load(SAMPLES[0].1, None).unwrap().1.is_none());
}
#[cfg(all(feature = "import", not(target_arch = "wasm32")))]
mod folder {
    use super::*;
    use kestrel_project::{Controls, Project, Reload, folder::GameFolder};
    use std::{fs, path::PathBuf};
    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Self {
            let p =
                std::env::temp_dir().join(format!("Kestrel folder {name} {}", std::process::id()));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
        fn root(&self) -> PathBuf {
            self.0.join("Game folder")
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn extract_assets_reopen_and_live_reload_a_separate_script() {
        let tmp = Temp::new("round trip");
        let image = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        let scene = json!({"name":"Texture lab","version":1,"nodes":[{
            "id":1,"name":"Panel","components":{"mesh":{},"material":{"maps":{"albedo":{"format":"png","data":image}}}}
        }]});
        let game = GameFile::new(
            "Test".into(),
            vec![("port".into(), data("beacon")), ("lab".into(), scene)],
        )
        .unwrap();
        let root = tmp.root();
        GameFolder::create(&root, &game).unwrap();
        assert!(GameFolder::create(&root, &game).is_err());
        let doc = GameFolder::open(&root).unwrap();
        assert_eq!(doc.game.to_json().unwrap(), game.to_json().unwrap());
        assert!(!doc.dependencies.changed());
        assert!(doc.dependencies.paths().len() >= 6);
        let mut p: Project = doc.game.open(0).unwrap();
        for _ in 0..30 {
            p.simulation.step(Controls::default()).unwrap();
        }
        let script = root.join("scripts/01-port-8.rs");
        let original = fs::read_to_string(&script).unwrap();
        fs::write(&script, "this is not a script").unwrap();
        assert!(doc.dependencies.changed());
        assert!(GameFolder::open(&root).is_err());
        fs::write(&script, original.replace("0.06", "0.042")).unwrap();
        assert!(GameFolder::open(&root).is_err());
        fs::write(&script, include_str!("../../script/presets/spin.rs")).unwrap();
        fs::write(
            script.with_extension("wasm"),
            include_bytes!("../../script/presets/spin.wasm"),
        )
        .unwrap();
        let updated = GameFolder::open(&root).unwrap();
        assert_eq!(
            p.reload(updated.game.open(0).unwrap()).unwrap(),
            Reload::Scripts
        );
        assert_eq!(p.simulation.tick, 30);
        p.simulation.step(Controls::default()).unwrap();
        assert!(p.simulation.faults().next().is_none());
        let tex = root.join("textures/02-lab-1-albedo.png");
        fs::write(&tex, b"broken").unwrap();
        assert!(GameFolder::open(&root).is_err());
    }
    #[test]
    fn links_are_scoped_to_the_game_and_only_read_expected_types() {
        let tmp = Temp::new("scope");
        let root = tmp.root();
        GameFolder::create(&root, &game()).unwrap();
        fs::write(tmp.0.join("outside.rs"), "pub fn update() {}").unwrap();
        let file = root.join("levels/02-port.kestrel.json");
        let scene = fs::read_to_string(&file).unwrap();
        for name in [
            "../outside.rs",
            "/outside.rs",
            "scripts/../../outside.rs",
            "game.json",
            "D:/outside.rs",
            "scripts\\file.rs",
        ] {
            let mut value: Value = serde_json::from_str(&scene).unwrap();
            let node = value["nodes"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|n| n["id"] == 8)
                .unwrap();
            node["components"]["script"]["file"] = json!(name);
            fs::write(&file, value.to_string()).unwrap();
            assert!(GameFolder::open(&root).is_err(), "{name}");
        }
    }
}
