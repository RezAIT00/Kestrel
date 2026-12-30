#![cfg(not(target_arch = "wasm32"))]
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
};

const EXE: &str = env!("CARGO_BIN_EXE_kestrel");
const BAY: &str = include_str!("../../../samples/beacon.kestrel.json");
static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "kestrel tests {} {}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn scene(&self) -> String {
        let file = self.0.join("my scene.json");
        fs::write(&file, BAY).unwrap();
        file.to_string_lossy().into_owned()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Mcp {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    idx: u32,
}
#[test]
fn game_sources_bundle_verify_and_extract_without_cargo() {
    let tmp = Temp::new();
    let call = |args: &[&str], expected: bool| {
        let res = Command::new(EXE)
            .current_dir(&tmp.0)
            .env("CARGO", "kestrel-no-cargo")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            res.status.success(),
            expected,
            "{args:?}: {}",
            String::from_utf8_lossy(&res.stderr)
        );
        serde_json::from_slice::<Value>(&res.stdout).unwrap_or(Value::Null)
    };
    let summary = call(
        &["new", "New game", "game", "starwake", "beacon", "beacon"],
        true,
    );
    assert_eq!(summary["levels"][2]["key"], "beacon-2");
    assert!(tmp.0.join("New game/scripts/02-beacon-8.rs").exists());
    assert_eq!(
        call(&["dev", "New game", "--check"], true)["levels"],
        summary["levels"]
    );
    assert_eq!(
        call(&["bundle", "New game", "game.json"], true)["levels"],
        3
    );
    call(&["bundle", "New game", "game.json"], false);
    let original = fs::read(tmp.0.join("game.json")).unwrap();
    call(&["mcp", "game.json", "--write"], false);
    assert_eq!(fs::read(tmp.0.join("game.json")).unwrap(), original);
    let test = call(&["verify", "game.json", "--out", "recordings"], true);
    assert!(
        test["levels"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["complete"] == true && l["passed"] == true)
    );
    call(&["verify", "game.json", "--out", "recordings"], false);
    call(
        &["level", "New game", "beacon", "--out", "level.json"],
        true,
    );
    assert_eq!(
        call(
            &["test", "level.json", "recordings/02-beacon.replay.json"],
            true
        )["passed"],
        true
    );
    call(
        &["level", "New game", "missing", "--out", "missing.json"],
        false,
    );
    assert!(!tmp.0.join("missing.json").exists());
    assert_eq!(
        call(&["new", "Extracted", "game", "game.json"], true),
        summary
    );
    fs::write(
        tmp.0.join("New game/levels/03-beacon-2.kestrel.json"),
        "false",
    )
    .unwrap();
    call(&["validate", "New game"], false);
    assert_eq!(call(&["validate", "game.json"], true)["ok"], true);
}

#[test]
fn verify_distinguishes_sandbox_and_gameplay_failures() {
    let tmp = Temp::new();
    let level = tmp.0.join("level.json");
    let mut doc = json!({"name":"Free play","version":1,"nodes":[{"id":1,"name":"Signal"}]});
    let run = |scene: &Value| {
        fs::write(&level, scene.to_string()).unwrap();
        let res = Command::new(EXE)
            .arg("verify")
            .arg(&level)
            .output()
            .unwrap();
        let out = serde_json::from_slice::<Value>(&res.stdout).unwrap();
        assert_eq!(res.status.success(), out["passed"] == true);
        out["levels"][0].clone()
    };
    let report = run(&doc);
    assert_eq!(report["ticks"], 60);
    assert_eq!(report["goal"], false);
    assert_eq!(report["passed"], true);
    doc["nodes"][0]["components"] = json!({"objective":{"channel":2,"limit_ticks":10}});
    let report = run(&doc);
    assert_eq!(report["passed"], false);
    assert!(!report["failures"].as_array().unwrap().is_empty());
}
impl Mcp {
    fn spawn(scene: &str, write: bool) -> Self {
        let mut cmd = Command::new(EXE);
        cmd.args(["mcp", scene]);
        if write {
            cmd.arg("--write");
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
            idx: 0,
        }
    }
    fn send(&mut self, v: &Value) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{v}").unwrap();
        input.flush().unwrap();
    }
    fn call(&mut self, method: &str, params: Value) -> Value {
        self.idx += 1;
        self.send(&json!({"id":self.idx,"jsonrpc":"2.0","method":method,"params":params}));
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.idx);
        assert_eq!(reply["jsonrpc"], "2.0");
        reply
    }
    fn initialize(&mut self) {
        let init=self.call("initialize",json!({"protocolVersion":"2025-06-18","clientInfo":{"name":"kestrel-test","version":"1"},"capabilities":{}}));
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        self.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        assert_eq!(self.call("ping", json!({}))["result"], json!({}));
    }
    fn tool(&mut self, name: &str, args: Value) -> Value {
        let response = self.call(
            "tools/call",
            json!({"name":format!("kestrel_{name}"),"arguments":args}),
        );
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }
}
impl Drop for Mcp {
    fn drop(&mut self) {
        self.input.take();
        let _ = self.child.wait();
    }
}
fn rename(rev: u64, name: &str) -> Value {
    json!({"patch":{"base_revision":rev,"ops":[{"op":"rename","id":3,"name":name}]}})
}
#[test]
fn stdio_negotiation_and_memory_only_edits() {
    let tmp = Temp::new();
    let file = tmp.scene();
    let mut m = Mcp::spawn(&file, false);
    assert_eq!(m.call("tools/list", json!({}))["error"]["code"], -32002);
    m.initialize();
    let list = m.call("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 19);
    let sensor = m.tool("sense", json!({"rays":6,"contacts":4}));
    let scan = &sensor["structuredContent"];
    assert_eq!(scan["rays"].as_array().unwrap().len(), 6);
    assert_eq!(scan["tick"], 0);
    assert_eq!(scan["revision"], 0);
    assert!(scan["contacts"].as_array().unwrap().len() <= 4);
    assert_eq!(m.tool("sense", json!({"rays":129}))["isError"], true);
    let generated = m.tool(
        "generate",
        json!({"prompt":"small garden with 2 stars","seed":109}),
    );
    assert_eq!(generated["structuredContent"]["recipe"]["pickups"], 2);
    assert_eq!(
        generated["structuredContent"]["replay"]["expect"]["complete"],
        true
    );
    assert_eq!(
        m.tool("inspect", json!({}))["structuredContent"]["name"],
        "Beacon Bay"
    );
    for item in tools {
        assert_eq!(item["inputSchema"]["type"], "object");
        assert!(item["name"].as_str().unwrap().starts_with("kestrel_"));
    }
    let demonstrated = m.tool("autoplay", json!({"record":true}));
    let frame = m.tool(
        "replay_at",
        json!({"replay":demonstrated["structuredContent"]["replay"],"tick":21,"sense":{"rays":2}}),
    );
    assert_eq!(frame["structuredContent"]["tick"], 21);
    let debug = &frame["structuredContent"]["scripts"][0];
    assert_eq!(debug["id"], 8);
    assert_eq!(debug["last_tick"], 21);
    assert!(debug["fuel_used"].as_u64().unwrap() > 0);
    let live = m.tool("observe", json!({"nodes":[8]}));
    let debug = &live["structuredContent"]["nodes"][0]["script"];
    assert!(debug["last_tick"].is_null());
    assert_eq!(debug["state"].as_array().unwrap().len(), 32);
    assert_eq!(
        frame["structuredContent"]["sense"]["rays"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let trained = m.tool(
        "learn",
        json!({"replay":demonstrated["structuredContent"]["replay"]}),
    );
    let policy = &trained["structuredContent"]["policy"];
    assert_eq!(trained["structuredContent"]["training"]["agreement"], 1.);
    assert_eq!(
        m.tool("predict", json!({"policy":policy}))["structuredContent"]["tick"],
        0
    );
    let evaluated = m.tool("evaluate", json!({"policy":policy,"ticks":900}));
    assert_eq!(evaluated["structuredContent"]["complete"], true);
    assert_eq!(m.tool("observe", json!({}))["structuredContent"]["tick"], 0);
    let patch = rename(0, "Torch");
    assert_eq!(
        m.tool("preview", patch.clone())["structuredContent"]["preview"],
        true
    );
    assert_eq!(
        m.tool(
            "simulate",
            json!({"patch":patch["patch"],"actions":[{"ticks":22}]})
        )["structuredContent"]["tick"],
        22
    );
    assert_eq!(
        m.tool("autoplay", patch.clone())["structuredContent"]["complete"],
        true
    );
    assert_eq!(
        m.tool("inspect", json!({}))["structuredContent"]["revision"],
        0
    );
    assert_eq!(
        m.tool("apply", patch.clone())["structuredContent"]["revision"],
        1
    );
    assert_eq!(m.tool("apply", patch)["isError"], true);
    assert_eq!(
        m.tool("undo", json!({"base_revision":1}))["structuredContent"]["revision"],
        2
    );
    assert_eq!(
        m.tool("redo", json!({"base_revision":2}))["structuredContent"]["revision"],
        3
    );
    assert_eq!(m.tool("observe", json!({}))["structuredContent"]["tick"], 0);
    assert_eq!(
        m.call(
            "tools/call",
            json!({"name":"kestrel_inspect","arguments":{"path":"unrelated"}})
        )["error"]["code"],
        -32602
    );
    drop(m);
    assert_eq!(fs::read_to_string(file).unwrap(), BAY);
}

#[test]
fn write_through_edits_check_external_content_before_replacing() {
    let tmp = Temp::new();
    let file = tmp.scene();
    let mut m = Mcp::spawn(&file, true);
    m.initialize();
    assert_eq!(m.tool("apply", rename(0, "Harbor light"))["isError"], false);
    let update = fs::read_to_string(&file).unwrap();
    let doc: Value = serde_json::from_str(&update).unwrap();
    assert_eq!(doc["revision"], 1);
    assert_eq!(doc["nodes"][2]["name"], "Harbor light");
    fs::write(&file, "outside edit").unwrap();
    assert_eq!(m.tool("apply", rename(1, "Another"))["isError"], true);
    assert_eq!(
        m.tool("inspect", json!({}))["structuredContent"]["revision"],
        1
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "outside edit");
    fs::write(&file, update).unwrap();
    assert_eq!(
        m.tool("undo", json!({"base_revision":1}))["structuredContent"]["revision"],
        2
    );
    assert!(fs::read_to_string(&file).unwrap().contains("North Light"));
    assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 1);
}

#[test]
fn step_replay_reset_and_autoplay_share_a_scene_without_side_effects() {
    let mut m = Mcp::spawn("mosslight", false);
    m.initialize();
    let args = json!({"base_revision":0,"tick":0,"ticks":20,"nodes":[1]});
    assert_eq!(
        m.tool("step", args.clone())["structuredContent"]["tick"],
        20
    );
    assert_eq!(m.tool("step", args)["isError"], true);
    let plan = m.tool("autoplay", json!({"record":true}));
    let replay = &plan["structuredContent"]["replay"];
    assert_eq!(
        m.tool("test", json!({"replay":replay}))["structuredContent"]["passed"],
        true
    );
    assert_eq!(
        m.tool("observe", json!({}))["structuredContent"]["tick"],
        20
    );
    assert_eq!(
        m.tool("reset", json!({"base_revision":0,"tick":20}))["structuredContent"]["tick"],
        0
    );
}

#[test]
fn file_cli_creates_fresh_outputs_and_rejects_invalid_commands() {
    let tmp = Temp::new();
    let cmd = |args: &[&str]| {
        Command::new(EXE)
            .current_dir(&tmp.0)
            .args(args)
            .output()
            .unwrap()
    };
    assert!(cmd(&["sample", "yard", "yard.json"]).status.success());
    assert!(!cmd(&["sample", "beacon", "yard.json"]).status.success());
    assert!(cmd(&["validate", "yard.json"]).status.success());
    assert!(cmd(&["simulate", "yard.json"]).status.success());
    assert!(
        cmd(&["prefab", "beacon", "3", "lighthouse.prefab.json"])
            .status
            .success()
    );
    assert!(
        cmd(&[
            "insert",
            "yard.json",
            "lighthouse.prefab.json",
            "--out",
            "coast.json"
        ])
        .status
        .success()
    );
    assert!(cmd(&["validate", "coast.json"]).status.success());
    assert!(
        cmd(&["autoplay", "starwake", "--out", "my replay.json"])
            .status
            .success()
    );
    assert!(
        cmd(&["test", "starwake", "my replay.json"])
            .status
            .success()
    );
    let failed = cmd(&["test", "yard", "my replay.json"]);
    assert!(!failed.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&failed.stdout).unwrap()["passed"],
        false
    );
    assert!(!cmd(&["mcp", "beacon", "--write"]).status.success());
    fs::write(
        tmp.0.join("proposal.json"),
        rename(0, "Test")["patch"].to_string(),
    )
    .unwrap();
    assert!(
        cmd(&["apply", "beacon", "proposal.json", "--out", "test.json"])
            .status
            .success()
    );
    assert!(cmd(&["inspect", "test.json"]).status.success());
    assert!(cmd(&["new", "space game", "3d"]).status.success());
    assert!(!cmd(&["new", "space game", "3d"]).status.success());
    assert!(
        fs::read_to_string(tmp.0.join("space game/src/main.rs"))
            .unwrap()
            .contains("impl Game for Orbit")
    );
}

#[test]
fn times_planned_and_idle_runs_without_writing_the_project() {
    let sample = Command::new(EXE)
        .args(["bench", "relay", "--runs", "2"])
        .output()
        .unwrap();
    assert!(
        sample.status.success(),
        "{}",
        String::from_utf8_lossy(&sample.stderr)
    );
    let report: Value = serde_json::from_slice(&sample.stdout).unwrap();
    let r = &report["results"][0];
    assert_eq!(r["outcome"]["complete"], true);
    assert_eq!(r["outcome"]["channels"], json!([1, 2, 3]));
    assert_eq!(r["workload"], "planner");
    assert_eq!(r["ticks"], r["outcome"]["tick"]);
    assert!(r["mean_tick_us"]["p50"].as_f64().unwrap() > 0.);
    let dir = Temp::new();
    let file = dir.scene();
    let output = Command::new(EXE)
        .args(["bench", &file, "--runs", "1", "--idle", "12"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let r: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(r["results"][0]["ticks"], 12);
    assert_eq!(r["results"][0]["outcome"]["complete"], false);
    assert_eq!(fs::read_to_string(file).unwrap(), BAY);
    let error = Command::new(EXE)
        .args(["bench", "--all", "--runs", "0"])
        .output()
        .unwrap();
    assert!(!error.status.success());
}
