"""Build the portable desktop SDK, source archive and self-contained WebGL releases."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

from notices import ROOT, WEB, command, notices, write_web

DIST = ROOT / "dist"
HOST = next(line[6:] for line in command("rustc", "-vV").splitlines() if line.startswith("host: "))
SUFFIX = ".exe" if "windows" in HOST else ""
LABEL = "Windows-x64" if HOST == "x86_64-pc-windows-msvc" else HOST
PROGRAMS = ["kestrel", "kestrel-player", "kestrel-pack", "kestrel-web", "kestrel-arena"]
TOOLS = ["kestrel-cli", "kestrel-player", "kestrel-assets", "kestrel-web", "kestrel-arena"]
EXAMPLES = ["bounce", "orbit"]
GAMES = ["beacon", "mosslight", "starwake", "sunstep", "ridgeline", "relay", "yard", "pinfall", "vault"]
ENV = {k: v for k, v in os.environ.items() if k not in ("KESTREL_HOME", "KESTREL_PLAYER_WASM")}


def run(*args, cwd=ROOT):
    subprocess.run(list(map(str, args)), cwd=cwd, check=True, env=ENV)


def source_files():
    for name in [".gitattributes", ".gitignore", "Cargo.toml", "Cargo.lock", "README.md"]:
        yield ROOT / name
    for name in [".cargo", "crates", "docs", "samples", "tools", "web"]:
        for f in sorted((ROOT / name).rglob("*")):
            rel = f.relative_to(ROOT)
            if {"target", ".git", "__pycache__", ".lab", "node_modules"} & set(rel.parts):
                continue
            if f.is_file() and f.suffix not in (".pyc", ".log", ".pdb"):
                if f.is_symlink() or not f.resolve().is_relative_to(ROOT):
                    raise ValueError(f"Unexpected symbolic link: {f}")
                yield f


def archive(target, files):
    tmp = target.with_suffix(".zip.tmp")
    with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED, compresslevel=7) as out:
        for f, rel in files:
            out.write(f, "Kestrel/" + Path(rel).as_posix())
    with zipfile.ZipFile(tmp) as test:
        bad = test.testzip()
        if bad:
            raise ValueError(f"Bad archive member {bad}")
    tmp.replace(target)
    print(f"Built {target.name} ({target.stat().st_size:,} bytes)")


def build(offline):
    flags = ["--locked"] + (["--offline"] if offline else [])
    if not offline:
        run("cargo", "fetch", "--locked", "--target", HOST, "--target", WEB)
    write_web()
    native_flags = [x for key in TOOLS for x in ["-p", key]]
    run("cargo", "build", "--profile", "dist", *flags, *native_flags)
    run("cargo", "build", "--profile", "dist", *flags, "-p", "kestrel-player", "--target", WEB)
    run("cargo", "build", "--profile", "dist", *flags, "-p", "kestrel-arena", "--target", WEB)
    run("cargo", "build", "--profile", "dist", *flags, "-p", "kestrel", "--examples", "--target", WEB)


def package(args):
    if not args.no_build:
        build(args.offline)
    info = json.loads(command("cargo", "metadata", "--format-version", "1",
                              "--no-deps", "--locked", "--offline"))
    target = Path(info["target_directory"])
    native, web = target / "dist", target / WEB / "dist"
    DIST.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="release-", dir=DIST) as tmp:
        staging = Path(tmp)
        for file in PROGRAMS:
            shutil.copy2(native / (file + SUFFIX), staging)
        shutil.copy2(web / "kestrel-player.wasm", staging)
        cli = staging / ("kestrel" + SUFFIX)
        # The executable uses the portable WASM sidecar. No dev build or server.
        run(cli, "studio", "--out", staging / "Kestrel-Studio.html")
        for scene in GAMES:
            run(cli, "export", scene, staging / f"{scene}.html")
        expedition = ROOT / "samples" / "Expedition"
        run(cli, "bundle", expedition, staging / "Expedition.game.json")
        run(cli, "export", expedition, staging / "Expedition.html")
        for game in EXAMPLES:
            run(cli, "web", web / "examples" / f"{game}.wasm", staging / f"{game}.html")
        run(cli, "web", web / "kestrel-arena.wasm", staging / "arena.html")
        native_notices = staging / "THIRD-PARTY.txt"
        native_notices.write_text(notices([HOST, WEB]), encoding="utf8", newline="\n")
        artifacts = []
        for path in sorted(staging.iterdir()):
            path = path.replace(DIST / path.name)
            dest = Path("games", path.name) if path.stem in GAMES + EXAMPLES + ["arena","Expedition","Expedition.game"] else path.name
            artifacts.append((path, dest))
    sources = [(p, p.relative_to(ROOT)) for p in source_files()]
    sdk = DIST / f"Kestrel-SDK-{LABEL}.zip"
    source = DIST / "Kestrel-Source.zip"
    archive(source, sources)
    archive(sdk, sources + artifacts)
    files = [sdk, source] + [f for f, _ in artifacts]
    sums = [f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}" for p in files]
    (DIST / "SHA256SUMS.txt").write_text("\n".join(sums) + "\n", encoding="utf8", newline="\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline", action="store_true", help="Use existing Cargo sources")
    parser.add_argument("--no-build", action="store_true", help="Repackage current dist-profile artifacts")
    package(parser.parse_args())
