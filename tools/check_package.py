"""Extract and verify the portable SDK without using the source checkout for builds."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

from package import DIST, GAMES, LABEL, ROOT, SUFFIX, WEB


def check(archive, temp, portable_only=False):
    folder = Path(temp)
    with zipfile.ZipFile(archive) as z:
        assert len(set(z.namelist())) == len(z.namelist())
        for entry in z.namelist():
            assert (folder / entry).resolve().is_relative_to(folder / "Kestrel")
            assert not {".git", "target", ".lab", "__pycache__"} & set(Path(entry).parts)
        z.extractall(folder)
    home = folder / "Kestrel"
    cli = home / ("kestrel" + SUFFIX)
    pack = home / ("kestrel-pack" + SUFFIX)
    env = os.environ.copy()
    for key in ("KESTREL_HOME", "KESTREL_PLAYER_WASM", "CARGO", "CARGO_BUILD_TARGET"):
        env.pop(key, None)
    env["CARGO_NET_OFFLINE"] = "true"
    env["CARGO_TARGET_DIR"] = str(folder / "build cache")
    if os.name != "nt":
        for exe in [cli, pack, home / "kestrel-player", home / "kestrel-web", home / "kestrel-arena"]:
            exe.chmod(0o755)

    def run(*cmd, cwd=folder, sdk=True):
        local = env.copy()
        if sdk:
            local["CARGO"] = str(folder / "missing-cargo")
            local["RUSTC"] = str(folder / "missing-rustc")
        startup = None
        if os.name == "nt":
            startup = subprocess.STARTUPINFO()
            startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
            startup.wShowWindow = subprocess.SW_HIDE
        result = subprocess.run(list(map(str, cmd)), cwd=cwd, env=local, timeout=180 if sdk else 1200,
                                capture_output=True, encoding="utf8", errors="replace", startupinfo=startup)
        if result.returncode:
            raise RuntimeError(f"{cmd} exited {result.returncode}\n{result.stdout}\n{result.stderr}")
        return result.stdout

    assert "kestrel-player" in run(cli, "run", "--help")
    assert "Kestrel" in run(cli, "--version")
    wasm = (home / "kestrel-player.wasm").read_bytes()
    assert wasm.startswith(b"\0asm\1\0\0\0")

    def verify_html(path, embedded=True):
        html = path.read_text(encoding="utf8")
        blob = re.search(r'id="binary">([^<]+)</script>', html)[1]
        binary = base64.b64decode(blob, validate=True)
        assert binary.startswith(b"\0asm\1\0\0\0")
        assert not embedded or binary == wasm
        assert "THIRD-PARTY NOTICES" in html
        return html

    for game in GAMES:
        scene = home / "samples" / (game + ".kestrel.json")
        assert json.loads(run(cli, "validate", scene))["ok"]
        assert "data-studio" not in verify_html(home / "games" / (game + ".html")).split("<body", 1)[1].split(">", 1)[0]
    for game in ("orbit", "bounce", "arena"):
        verify_html(home / "games" / (game + ".html"), False)
    assert "Arc Rally" in run(cli,"arena","--help")
    server = run(cli,"arena","--serve","127.0.0.1:0","--ticks","3")
    assert json.loads(server.strip().splitlines()[-1])["kind"]=="host"
    verify_html(home / "Kestrel-Studio.html")
    assert (home / "tools/quiet.ps1").is_file()
    expedition = home / "samples/Expedition"
    bundled = home / "games/Expedition.game.json"
    source = json.loads(run(cli, "validate", expedition))
    assert source == json.loads(run(cli, "validate", bundled))
    assert [x["key"] for x in source["levels"]] == ["starwake","relay","vault","beacon"]
    exported = verify_html(home / "games/Expedition.html")
    raw = base64.b64decode(re.search(r'id="project">([^<]+)</script>',exported)[1])
    assert json.loads(raw) == json.loads(bundled.read_text(encoding="utf8"))
    run(cli,"new","Editable","game",bundled)
    compiled = folder / "Editable/scripts/04-beacon-8.wasm"
    assert compiled.is_file()
    module = json.loads(run(cli,"script","info",compiled))
    assert "use kestrel::script::Context;" in module["source"]
    assert json.loads(run(cli,"script","build",compiled.with_suffix(".rs")))["cached"]
    assert json.loads(run(cli,"dev","Editable","--check")) == source
    run(cli,"dev","Editable","--web","Expedition.html")
    verify_html(folder / "Expedition.html")
    verified = json.loads(run(cli,"verify","Editable","--out","Tapes"))
    assert verified["passed"] and len(verified["levels"]) == 4
    run(cli,"level","Editable","vault","--out","vault.json")
    assert json.loads(run(cli,"test","vault.json","Tapes/03-vault.replay.json"))["passed"]
    assert len(json.loads(run(cli,"sense","vault.json"))["rays"]) == 24
    frame=json.loads(run(cli,"frame","vault.json","Tapes/03-vault.replay.json","10"))
    assert frame["tick"]==10 and frame["duration"]>10 and len(frame["sense"]["rays"])==24
    run(cli,"level","Editable","beacon","--out","bay.json")
    debug = json.loads(run(cli,"frame","bay.json","Tapes/04-beacon.replay.json","10"))["scripts"][0]
    assert debug["id"]==8 and debug["last_tick"]==10 and 0<debug["fuel_used"]<=debug["fuel_budget"]
    run(cli,"desktop","Editable","native expedition")
    campaign = folder / "native expedition" / ("Play" + SUFFIX)
    run(pack,"unpack",campaign.with_suffix(".kpak"),"campaign")
    assert json.loads((folder / "campaign/main.kestrel.json").read_bytes()) == json.loads(raw)
    print("PASS portable multi-level source, scripts, assets, sensors, solution tapes and both exports",flush=True)
    run(cli, "studio", "mosslight", "--out", "my studio.html")
    assert "data-studio" in verify_html(folder / "my studio.html")
    run(cli, "sample", "beacon", "my scene.json")
    created = json.loads(run(cli, "generate", "my level.json", "--prompt",
                             "a small 3D castle with 4 crystals and one guard",
                             "--seed", "42", "--replay", "my level.replay.json"))
    assert created["recipe"]["theme"] == "ruins" and len(created["evaluation"]["trials"]) == 4
    assert json.loads(run(cli, "test", "my level.json", "my level.replay.json"))["passed"]
    run(cli, "export", "my level.json", "my level.html")
    verify_html(folder / "my level.html")
    print("PASS standalone level generation, solution playback and HTML export", flush=True)
    run(cli, "autoplay", "my scene.json", "--out", "example.replay.json")
    training=json.loads(run(cli,"learn","my scene.json","example.replay.json","--out","learned.policy.json"))
    assert training["training"]["agreement"]==1
    prediction=json.loads(run(cli,"predict","my scene.json","learned.policy.json"))
    assert prediction["path"] and prediction["input"]
    trial=json.loads(run(cli,"evaluate","my scene.json","learned.policy.json","--out","trial.replay.json"))
    assert trial["passed"] and trial["complete"]
    assert json.loads(run(cli,"test","my scene.json","trial.replay.json"))["passed"]
    print("PASS local learning, prediction, evaluation and regression tape",flush=True)
    if not portable_only:
        bench=json.loads(run(cli, "bench", "my scene.json", "--replay", "trial.replay.json", "--runs", "3"))
        assert bench["results"][0]["outcome"]["complete"]
        assert bench["results"][0]["workload"]=="replay"
    run(cli, "export", "my scene.json", "my game.html")
    verify_html(folder / "my game.html")
    run(cli, "desktop", "sunstep", "native release")
    binary = folder / "native release" / ("Play" + SUFFIX)
    run(pack, "unpack", binary.with_suffix(".kpak"), "content")
    packaged = json.loads((folder / "content/main.kestrel.json").read_text(encoding="utf8"))
    assert packaged["name"] == "Sunstep"
    if os.name == "nt" or os.environ.get("DISPLAY"):
        if portable_only:
            report=run(binary,"--frames","12")
            assert "frames=12" in report and "errors=0" in report
            # Run the last two chapters with vsync and inspect the resulting save.
            lines=run(campaign,"--level","vault","--autoplay","--frames","900").splitlines()
            result=json.loads(lines[0])
            assert result["complete"] and result["campaign"]["key"]=="beacon"
            assert all(result["campaign"]["best"][2:]) and "errors=0" in lines[-1]
        else:
            report = json.loads(run(binary, "--autoplay", "--bench", "620"))
            assert report["complete"] and report["scene"] == "Sunstep" and not report["errors"]
        print("PASS native export launched from an unrelated working directory", flush=True)
    run(cli, "autoplay", "my scene.json", "--out", "my replay.json")
    result = json.loads(run(cli, "test", "my scene.json", "my replay.json", "--patch",
                            home / "samples/patches/lantern.json"))
    assert result["passed"] and result["complete"]
    trial = json.loads(run(cli, "test", "my scene.json", "my replay.json", "--patch",
                           home / "samples/patches/patrol.json"))
    assert trial["passed"] and trial["complete"] and not trial["faults"]
    run(pack, "pack", home / "samples", "data.pack")
    run(pack, "unpack", "data.pack", "unpacked")
    for f in (home / "samples").rglob("*"):
        if f.is_file():
            assert f.read_bytes() == (folder / "unpacked" / f.relative_to(home / "samples")).read_bytes()
    print("PASS portable tools, bundled documents, asset pack and replay with Cargo and rustc unavailable", flush=True)
    if portable_only:
        return
    run(cli, "warm", sdk=False)
    run(cli, "warm", "--web", sdk=False)
    run(cli,"warm","arena",sdk=False)
    run(cli,"warm","arena","--web",sdk=False)
    for kind in ("2d", "3d", "arena"):
        game = folder / ("tiny game " + kind)
        run(cli, "new", game, kind)
        manifest = (game / "Cargo.toml").read_text(encoding="utf8")
        assert home.as_posix() in manifest, "Generated game must link the extracted sources"
        run(cli, "dev", game, "--build", sdk=False)
        run(cli, "dev", game, "--web", "cached.html", sdk=False)
        verify_html(folder / "cached.html", False)
        run("cargo", "generate-lockfile", "--offline", sdk=False, cwd=game)
        if kind=="arena":
            run("cargo","test","--locked","--offline",sdk=False,cwd=game)
        for flags in [[], ["--target", WEB]]:
            run("cargo", "build", "--locked", "--offline", *flags, sdk=False, cwd=game)
        demo = Path(env["CARGO_TARGET_DIR"]) / WEB / "debug" / ("tiny-game-" + kind + ".wasm")
        run(cli, "web", demo, "demo.html")
        verify_html(folder / "demo.html", False)
        print(f"PASS {kind} game from extracted sources on native and WebAssembly", flush=True)
    run("cargo", "check", "--locked", "--offline", "--workspace", "--all-features", sdk=False, cwd=home)
    print("PASS extracted workspace check", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--portable-only", action="store_true", help="Test the SDK with Cargo and rustc unavailable, skipping compilation and throughput benchmarks")
    parser.add_argument("archive", nargs="?", type=Path, default=DIST / f"Kestrel-SDK-{LABEL}.zip")
    args = parser.parse_args()
    (ROOT / ".lab").mkdir(exist_ok=True)
    sums = DIST / "SHA256SUMS.txt"
    if args.archive.resolve().parent == DIST and sums.is_file():
        for line in sums.read_text(encoding="utf8").splitlines():
            checksum, path = line.split("  ", 1)
            assert hashlib.sha256((DIST / path).read_bytes()).hexdigest() == checksum, path
    with tempfile.TemporaryDirectory(prefix="SDK independent test ", dir=ROOT / ".lab") as tmp:
        check(args.archive.resolve(), tmp, args.portable_only)
