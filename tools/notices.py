"""Collect license texts from the pinned local dependencies and Rust's standard library."""
import json
from html.parser import HTMLParser
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
WEB = "wasm32-unknown-unknown"


def command(*args):
    return subprocess.check_output(args, cwd=ROOT, encoding="utf8").strip()


class PlainText(HTMLParser):
    def __init__(self):
        super().__init__()
        self.parts = []

    def handle_data(self, data):
        self.parts.append(data)

    def handle_endtag(self, tag):
        if tag in ("li", "p", "h1", "h2", "h3", "pre", "title"):
            self.parts.append("\n")


def notices(targets):
    deps = {}
    for target in targets:
        info = json.loads(command("cargo", "metadata", "--format-version", "1", "--locked",
                                  "--offline", "--filter-platform", target))
        for p in info["packages"]:
            if p["source"]:
                deps[p["name"] + " " + p["version"]] = p
    lines = ["KESTREL — THIRD-PARTY NOTICES", "",
             "Cargo dependencies for " + ", ".join(targets) + ".",
             "Includes build tools and optional workspace dependencies.", ""]
    texts = {}
    for name, p in sorted(deps.items()):
        path = Path(p["manifest_path"]).parent
        lines.append(f"{name}   {p['license']}   https://crates.io/crates/{p['name']}/{p['version']}")
        licenses = sorted(f for f in path.iterdir() if f.is_file()
                          and f.name.upper().startswith(("LICENSE", "NOTICE", "COPYING", "UNLICENSE")))
        if not licenses:
            # These crate tarballs omit their repository-level license texts.
            # Keep a local copy so packaging is reproducible without networking.
            vcs = path / ".cargo_vcs_info.json"
            rev = json.loads(vcs.read_text(encoding="utf8"))["git"]["sha1"] if vcs.is_file() else None
            if (p["name"] in {"wasmi", "wasmi_core", "wasmi_collections", "wasmi_ir"}
                    and p["version"] == "2.0.6" and rev == "73043945031ca07ab283bcad9d0d45c0c01cb4c7"):
                licenses = [ROOT / "tools/licenses/wasmi-2.0.6-MIT.txt"]
                lines.append(f"https://github.com/wasmi-labs/wasmi/blob/{rev}/LICENSE-MIT")
            elif (p["name"] == "wasmparser" and p["version"] == "0.228.0"
                  and rev == "e66235859a6ec0502bf6f9dcc358953eda4cafcc"):
                licenses = [ROOT / "tools/licenses/wasmparser-0.228.0-MIT.txt"]
                lines.append(f"https://github.com/bytecodealliance/wasm-tools/blob/{rev}/LICENSE-MIT")
            else:
                raise RuntimeError(f"Check the license for {name} in {path}")
        for f in licenses:
            body = f.read_text(encoding="utf8").strip()
            texts.setdefault(body, []).append(name + " / " + f.name)
    for body, labels in texts.items():
        lines.extend(["", "=" * 76, *labels, "", body])
    standard = Path(command("rustc", "--print", "sysroot")) / "share/doc/rust"
    library = standard / "COPYRIGHT-library.html"
    if not library.is_file():
        raise RuntimeError("Install the rust-docs component for the packaging toolchain")
    parser = PlainText()
    parser.feed(library.read_text(encoding="utf8"))
    parser.close()
    lines.extend(["", "=" * 76, command("rustc", "-V"), "".join(parser.parts)])
    return "\n".join(lines).rstrip() + "\n"


def write_web():
    path = ROOT / "web/vendor/THIRD-PARTY.txt"
    # Include Windows as well for source builds that use the CLI's embedded
    # fallback when exporting a desktop project without an installed SDK.
    output = notices([WEB, "x86_64-pc-windows-msvc"])
    if not path.is_file() or path.read_text(encoding="utf8") != output:
        path.write_text(output, encoding="utf8", newline="\n")


if __name__ == "__main__":
    write_web()
