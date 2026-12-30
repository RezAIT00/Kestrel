"""Seed sweep plus CLI → HTML → WebAssembly verification for generated levels."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

from playwright.sync_api import sync_playwright
from check_web import check, CAPTURES, ROOT


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli",type=Path,default=Path("dist/kestrel.exe" if os.name=="nt" else "dist/kestrel"))
    parser.add_argument("--wasm",type=Path,default=Path("dist/kestrel-player.wasm"))
    parser.add_argument("--seeds",type=int,default=6)
    parser.add_argument("--exercise",action="store_true")
    args=parser.parse_args()
    cli=args.cli.resolve()
    env=dict(os.environ,KESTREL_PLAYER_WASM=str(args.wasm.resolve()))
    CAPTURES.mkdir(exist_ok=True,parents=True)
    with tempfile.TemporaryDirectory(prefix="levels ",dir=ROOT/".lab") as tmp:
        def run(*params):
            command=subprocess.run([str(cli),*map(str,params)],cwd=tmp,env=env,capture_output=True,text=True,timeout=60)
            if command.returncode:
                raise AssertionError((params,command.stderr))
            return command.stdout
        pages=[]
        for theme in ["garden","forge","ruins","oasis"]:
            for i in range(args.seeds):
                size=["medium","large","small"][i%3]
                seed=(42+i*618033989) % (1<<32)
                name=f"{theme}-{i}"
                path=Path(tmp)/f"{name}.json"
                tape=Path(tmp)/f"{name}.replay.json"
                report=json.loads(run("generate",path,"--seed",seed,"--prompt",f"{size} {theme} with {5+i%5} pickups and {i%4} guards",
                                      "--replay",tape))
                assert len(report["evaluation"]["trials"])==4
                outcome=json.loads(run("test",path,tape))
                assert outcome["passed"] and outcome["complete"] and outcome["collected"]==5+i%5,outcome
                assert outcome["tick"]==report["evaluation"]["ticks"]
                if i==0:
                    html=Path(tmp)/(theme+".html")
                    run("export",path,html)
                    pages.append(html)
            print("PASS",theme,args.seeds,"seeded searches and solution tapes",flush=True)
        with sync_playwright() as p:
            with p.chromium.launch(headless=True, executable_path=p.chromium.executable_path,
                                   args=["--enable-unsafe-swiftshader","--use-angle=swiftshader","--mute-audio"]) as browser:
                for html in pages:
                    check(browser,html,args.exercise)


if __name__=="__main__":
    main()
