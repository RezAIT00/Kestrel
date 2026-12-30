"""Compile and run standard Rust on both targets. Uses one rustc invocation at a time."""
import argparse
import base64
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SAMPLE = """use kestrel::script::Context;

struct Gate(u8);

impl Gate {
    fn step(&self, ctx: &mut Context) {
        ctx.state[0] += ctx.dt;
        ctx.set_signal(self.0, ctx.tick >= 2);
        ctx.offset(0.0, ctx.state[0].sin() * 0.25, 0.0);
    }
}

pub fn update(ctx: &mut Context) {
    Gate(12).step(ctx);
}
"""


def command(cli, folder, *args, success=True, raw=False):
    cmd = [str(cli), *map(str, args)]
    result = subprocess.run(cmd, cwd=folder, timeout=120, capture_output=True,
                            encoding="utf8", errors="replace",
                            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    assert (result.returncode == 0) == success, (cmd, result.stderr, result.stdout[:500])
    if not success:
        return result.stderr
    if raw:
        return result.stdout
    return json.loads(result.stdout) if result.stdout.strip() else None


def test_cli(cli, work):
    def run(*args, **kw):
        return command(cli, work, *args, **kw)

    source = work / "Custom behavior.rs"
    binary = source.with_suffix(".wasm")
    run("script", "new", source, "spin")
    assert "pub fn update" in source.read_text(encoding="utf8")
    assert "pub struct Context" in run("script", "api", raw=True)
    source.write_text(SAMPLE, encoding="utf8")
    first = run("script", "build", source)
    assert not first["cached"] and first["bytes"] == binary.stat().st_size
    assert run("script", "build", source)["cached"]
    good = binary.read_bytes()
    assert good.startswith(b"\0asm\1\0\0\0")
    info = run("script", "info", binary)
    assert info["source"] == SAMPLE and base64.b64decode(info["wasm"]) == good
    scene = work / "Test scene.json"
    assert run("script", "attach", "beacon", "8", binary, "--out", scene)["revision"] == 1
    inputs = work / "inputs.json"
    inputs.write_text('[{"ticks":3}]', encoding="utf8")
    observed = run("simulate", scene, inputs)
    assert observed["channels"] == [12] and observed["faults"] == [], observed
    assert "wasm" not in next(n for n in run("inspect", scene)["nodes"] if n["id"] == 8)["components"]["script"]
    source.write_text(SAMPLE.replace("ctx.dt", "ctx.no_such_field"), encoding="utf8")
    diagnostic = run("script", "build", source, success=False)
    assert "no_such_field" in diagnostic and str(source) in diagnostic and binary.read_bytes() == good
    source.write_text(SAMPLE, encoding="utf8")
    other = work / "Other.rs"
    other.write_text(SAMPLE, encoding="utf8")
    unrelated = other.with_suffix(".wasm")
    unrelated.write_bytes(b"unrelated")
    run("script", "build", other, success=False)
    assert unrelated.read_bytes() == b"unrelated"
    print("PASS Rust compiler, standard structs, cached rebuild, script attach, tick, diagnostics and rollback", flush=True)

    run("new", "Editable", "game", "beacon")
    boat = work / "Editable/scripts/01-beacon-8.rs"
    assert boat.exists() and boat.with_suffix(".wasm").exists()
    boat.write_text(SAMPLE, encoding="utf8")
    run("validate", "Editable", success=False)
    previous = boat.with_suffix(".wasm").read_bytes()
    run("dev", "Editable", "--rust", "--typo", success=False)
    assert boat.with_suffix(".wasm").read_bytes() == previous
    run("dev", "Editable", "--rust", "--check")
    assert run("simulate", "Editable", inputs)["channels"] == [12]
    assert run("script", "build", "Editable/scripts")["built"] == 0
    print("PASS trusted Rust project-folder build and stale sidecar rejection", flush=True)

    ide = work / "Game logic"
    ide.mkdir()
    (ide / "Gate test.rs").write_text(SAMPLE + """
#[test]
fn opens_after_two_ticks() {
    let mut ctx = Context { tick: 2, ..Default::default() };
    update(&mut ctx);
    assert_eq!(ctx.enable, 1 << 11);
}
""", encoding="utf8")
    run("script", "new", ide / "Switch.rs", "switch")
    project = run("script", "project", ide)
    assert project["scripts"] == 2 and project["dependencies"] == 0
    run("script", "project", ide)
    output = subprocess.run(["cargo", "test", "--offline", "--quiet", "--jobs=1"],
                            cwd=ide, timeout=120, capture_output=True, text=True, encoding="utf8",
                            env={**os.environ, "RUST_TEST_THREADS":"1", "CARGO_TARGET_DIR":str(work / "ide-target")},
                            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    assert output.returncode == 0 and "3 passed" in output.stdout, (output.stdout,output.stderr)
    manifest = ide / "Cargo.toml"
    manifest.write_text("# User owned",encoding="utf8")
    run("script","project",ide,success=False)
    assert manifest.read_text(encoding="utf8") == "# User owned"
    print("PASS zero-dependency Rust editor project, cargo test and existing manifest protection", flush=True)

    link = work / "Rust builds"
    run("script", "studio", link, "--once")
    assert json.loads((link / "kestrel-compiler.json").read_text(encoding="utf8"))["rust_bridge"] == 1
    good_job = link / ("studio-" + "a" * 24 + ".rs")
    bad_job = link / ("studio-" + "b" * 24 + ".rs")
    other_job = link / "unrelated.rs"
    good_job.write_text(SAMPLE, encoding="utf8")
    bad_job.write_text("pub fn bad(", encoding="utf8")
    other_job.write_text(SAMPLE, encoding="utf8")
    run("script", "studio", link, "--once")
    assert json.loads(good_job.with_suffix(".build.json").read_text(encoding="utf8"))["ok"]
    assert not json.loads(bad_job.with_suffix(".build.json").read_text(encoding="utf8"))["ok"]
    assert run("script", "info", good_job.with_suffix(".wasm"))["source"] == SAMPLE
    assert not other_job.with_suffix(".wasm").exists() and not bad_job.with_suffix(".wasm").exists()
    print("PASS Studio compiler folder handles only matching requests and returns rustc diagnostics", flush=True)
    return binary, link


def test_studio(cli, work, binary, link, html):
    # The native folder chooser is the only replaced UI. Real files in the
    # temporary folder, the actual CLI and a browser WebAssembly player do all
    # compiler, validation, editor and export work.
    from playwright.sync_api import sync_playwright
    from check_web import CAPTURES, capture

    CAPTURES.mkdir(exist_ok=True, parents=True)

    def local_file(name):
        assert name == "kestrel-compiler.json" or re.fullmatch(
            r"studio-[a-f0-9]{24}\.(?:rs|build\.json|wasm)", name)
        return link / name

    def read_file(name):
        file = local_file(name)
        return base64.b64encode(file.read_bytes()).decode() if file.is_file() else None

    def write_file(name, contents):
        file = local_file(name)
        assert file.suffix == ".rs" and not file.exists()
        file.write_text(contents, encoding="utf8")
        command(cli, work, "script", "studio", link, "--once")

    with sync_playwright() as p:
        opts = ["--enable-unsafe-swiftshader", "--use-angle=swiftshader", "--mute-audio",
                "--disable-background-networking", "--renderer-process-limit=1", "--disable-extensions"]
        with p.chromium.launch(headless=True, executable_path=p.chromium.executable_path, args=opts) as browser:
            page = browser.new_page(viewport={"width": 1152, "height": 745}, accept_downloads=True)
            page.set_default_timeout(90000)
            page.context.set_offline(True)
            errors = []
            page.on("pageerror",lambda exc: errors.append(str(exc)))
            page.on("console",lambda m:errors.append(m.text[:600]) if m.type=="error" or "panicked" in m.text else None)
            page.expose_function("testRead", read_file)
            page.expose_function("testWrite", write_file)
            page.add_init_script("""window.showDirectoryPicker = async () => ({
              name:"Rust builds",
              async getFileHandle(name,options) {
                const data=await testRead(name);
                if(data===null&&!options?.create)throw new DOMException("Missing file","NotFoundError");
                return {
                  getFile:async()=>new File([Uint8Array.from(atob(data||""),c=>c.charCodeAt(0))],name),
                  async createWritable(){
                    let text="";
                    return {write:async value=>{text=value;},close:async()=>testWrite(name,text)};
                  }
                };
              }
            });""")
            try:
                page.goto(html.as_uri())
                page.wait_for_function("window.Kestrel?.ready && document.querySelector('#node-name')")
                page.evaluate("""() => {
                  Kestrel.listen(e=>{if(e.type==='state')window.world=e;});
                  Kestrel.send({type:'state'});
                }""")
                page.wait_for_function("window.world?.scene?.name==='Beacon Bay'")
                page.locator('.node[data-id="8"] .node-name').click()
                code = page.locator("#script-source")
                assert "phase.sin()" in code.input_value()
                page.locator("#rust-monitor > summary").click()
                page.wait_for_function("document.querySelectorAll('#rust-slots span').length===32")
                assert "Waiting" in page.locator("#rust-runtime").inner_text()
                page.locator("#rust-monitor > summary").click()
                with page.expect_download() as download:
                    page.locator("[data-edit=rust-save]").click()
                output = work / "Downloaded.rs"
                download.value.save_as(output)
                assert output.read_text(encoding="utf8")==code.input_value()
                page.locator("[data-edit=rust-import]").click()
                page.set_input_files("#open-rust", binary)
                page.wait_for_function("world.scene.revision===1")
                assert code.input_value()==SAMPLE
                observed = page.evaluate("Kestrel.invoke('simulate',{actions:[{ticks:3}]})")
                assert observed["channels"]==[12] and not observed["faults"],observed
                page.locator("#undo").click()
                page.wait_for_function("world.scene.revision===2")
                assert "phase.sin()" in code.input_value()
                print("PASS offline .rs download, compiled module import, simulation and undo", flush=True)

                page.locator("[data-edit=rust-open]").first.click()
                page.locator("#rust-connect").click()
                page.wait_for_function("document.querySelector('#rust-connect').textContent.startsWith('Unlink')")
                editor=page.locator("#rust-code")
                # Markdown and markup in a source comment remain plain text.
                editor.fill('// <img id="untrusted-rust" src="x">\n' + SAMPLE)
                assert page.locator("#rust-ink .rs-keyword").count() >= 4
                assert page.locator("#untrusted-rust").count() == 0
                assert page.locator("#rust-ink").text_content() == editor.input_value()+"\n"
                editor.fill("fn test() {}")
                editor.press("End")
                editor.press("ArrowLeft")
                editor.press("Enter")
                assert editor.input_value()=="fn test() {\n    \n}"
                editor.press("Tab")
                assert editor.input_value()=="fn test() {\n        \n}"
                editor.press("Shift+Tab")
                assert editor.input_value()=="fn test() {\n    \n}"
                editor.fill(SAMPLE.replace("ctx.dt","ctx.no_such_field"))
                page.locator("#modal-actions .primary").click()
                page.wait_for_function("document.querySelector('#rust-output').textContent.includes('no_such_field')")
                assert page.evaluate("world.scene.revision") == 2
                assert not page.evaluate("Kestrel.invoke('observe')")["faults"]
                assert "studio-" not in page.locator("#rust-output").inner_text()
                page.locator("#rust-jump").click()
                assert editor.evaluate("e=>e.value.slice(e.selectionStart,e.selectionEnd)")=="no_such_field"
                assert page.locator("#rust-caret").inner_text().startswith("Ln 7,")
                assert page.locator("#modal-actions .primary").evaluate("""button=>{
                    const r=button.getBoundingClientRect(), modal=button.closest("dialog").getBoundingClientRect();
                    return r.bottom<=modal.bottom && r.right<=modal.right;
                }""")
                capture(page,"studio-rust-diagnostic")
                editor.fill(SAMPLE.replace("Gate(12)", "Gate(6)"))
                assert page.locator("#rust-jump").is_hidden()
                editor.press("Control+Home")
                capture(page,"studio-rust")
                editor.press("Control+Enter")
                page.wait_for_function("world.scene.revision===3 && !document.querySelector('#modal').open")
                assert "Gate(6)" in code.input_value()
                observed=page.evaluate("Kestrel.invoke('simulate',{actions:[{ticks:3}]})")
                assert observed["channels"]==[6] and not observed["faults"], observed
                page.evaluate("Kestrel.request('mode',{name:'pause'})")
                progress = page.evaluate("""async () => {
                  const head=await Kestrel.invoke('observe');
                  return await Kestrel.invoke('step',{base_revision:head.revision,tick:head.tick,ticks:3,nodes:[8]});
                }""")
                snapshot = progress["nodes"][0]["script"]
                assert snapshot["last_tick"] == 3 and snapshot["state"][0] > 0
                assert 0 < snapshot["fuel_used"] <= snapshot["fuel_budget"]
                if not page.locator("#rust-monitor").evaluate("e=>e.open"):
                    page.locator("#rust-monitor > summary").click()
                page.wait_for_function("document.querySelector('#rust-runtime')?.textContent.includes('tick 3')")
                assert page.locator("#rust-slots span.active").count() == 1
                assert page.locator("#rust-fuel").evaluate("e=>e.value") == snapshot["fuel_used"]
                capture(page,"studio-rust-state")
                print("PASS local compiler bridge, rustc diagnostic, repaired module, live state and Rust execution in WebAssembly",flush=True)

                with page.expect_download() as download:
                    page.locator("#export").click()
                export=work / "Rust export.html"
                download.value.save_as(export)
                page.goto(export.as_uri()+"?fps=24")
                page.wait_for_function("window.Kestrel?.ready")
                observed=page.evaluate("Kestrel.invoke('simulate',{actions:[{ticks:3}]})")
                assert observed["channels"]==[6] and not observed["faults"],observed
                assert page.evaluate("gl.getError()")==0
                assert not errors,errors
                print("PASS exported offline HTML retains user-built Rust behavior",flush=True)
            except Exception:
                print("Browser errors",errors,flush=True)
                print("Rust diagnostics",page.locator("#rust-output").all_text_contents(),flush=True)
                page.screenshot(path=str(CAPTURES/"rust-failure.png"))
                raise
            finally:
                page.close(run_before_unload=False)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, default=ROOT / "dist" / ("kestrel.exe" if os.name == "nt" else "kestrel"))
    parser.add_argument("--studio", type=Path, help="Also exercise this offline Studio build with Playwright")
    options = parser.parse_args()
    (ROOT / ".lab").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="Rust test ", dir=ROOT / ".lab") as temp:
        work = Path(temp)
        cli = options.cli.resolve()
        binary, link = test_cli(cli, work)
        if options.studio:
            test_studio(cli, work, binary, link, options.studio.resolve())


if __name__ == "__main__":
    main()
