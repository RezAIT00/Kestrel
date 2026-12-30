"""Measure local Cargo wall time without editing a user's project or caches."""
import argparse
import json
import os
import platform
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

ROOT=Path(__file__).resolve().parents[1]


def run(cmd, cwd, env=None):
    t0=time.perf_counter_ns()
    p=subprocess.run(cmd,cwd=cwd,env=env,text=True,encoding="utf-8",errors="replace",stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    ms=(time.perf_counter_ns()-t0)/1e6
    if p.returncode:
        print(p.stdout,p.stderr)
        raise RuntimeError(f"{cmd} exited {p.returncode}")
    return ms


def measure(args):
    meta={"rustc":subprocess.check_output(["rustc","-vV"],text=True),
          "cargo":subprocess.check_output(["cargo","--version"],text=True).strip(),
          "os":platform.platform(),"logical_cpus":os.cpu_count(),"linker":args.linker or "default",
          "runs":args.repeats,"unit":"ms","measurements":{}}
    env=os.environ.copy()
    if args.linker:
        host=next(line.split(": ",1)[1] for line in meta["rustc"].splitlines() if line.startswith("host:"))
        env["CARGO_TARGET_"+host.upper().replace("-","_")+"_LINKER"]=args.linker
    def record(name, times):
        median=statistics.median(times)
        meta["measurements"][name]={"median":median,"samples":times}
        print(f"{name:<28} {median:9.2f} ms    n={len(times)}",flush=True)
    base=ROOT/".lab"/"measurements"
    base.mkdir(parents=True,exist_ok=True)
    root=Path(tempfile.mkdtemp(prefix="run-",dir=base))
    try:
        if not args.only_templates and not args.only_shared:
            for label,flags in [("core",["-p","kestrel","--no-default-features"]),
                                ("player",["-p","kestrel-player"])]:
                cmd=["cargo","build","--offline","--locked","--timings","--target-dir",str(root/label),*flags]
                record(label+" clean",[run(cmd,ROOT,env)])
                record(label+" no-op",[run([s for s in cmd if s!="--timings"],ROOT,env) for _ in range(args.repeats)])
        for kind in ([] if args.only_shared else ["2d","3d"]):
            game=root/("game-"+kind)
            run(["cargo","run","-q","--offline","--locked","-p","kestrel-cli","--","new",str(game),kind],ROOT)
            run(["cargo","generate-lockfile","--offline"],game,env)
            target=game/"target"
            src=game/"src/main.rs"
            template=src.read_text(encoding="utf8")
            token="22_f32" if kind=="2d" else "0.34,"
            assert token in template
            builder=["cargo","build","--offline","--locked","--target-dir",str(target)]
            record(kind+" clean",[run(builder+["--timings"],game,env)])
            record(kind+" no-op",[run(builder,game,env) for _ in range(args.repeats)])
            def edit(i):
                val=str(23+i)+"_f32" if kind=="2d" else f"0.{45+i},"
                src.write_text(template.replace(token,val,1),encoding="utf8")
            edits=[]
            for i in range(args.repeats):
                edit(i)
                edits.append(run(builder,game,env))
            record(kind+" edit + link",edits)
            checker=builder.copy()
            checker[1]="check"
            run(checker,game,env)
            checks=[]
            for i in range(args.repeats):
                edit(args.repeats+i)
                checks.append(run(checker,game,env))
            record(kind+" edit + check",checks)
        if not args.only_templates:
            run(["cargo","build","--offline","--locked","-p","kestrel-cli"],ROOT)
            metadata=json.loads(subprocess.check_output(
                ["cargo","metadata","--locked","--offline","--format-version","1","--no-deps"],cwd=ROOT))
            exe=Path(metadata["target_directory"])/"debug"/("kestrel.exe" if os.name=="nt" else "kestrel")
            env["KESTREL_CACHE"]=str(root/"shared")
            env["CARGO_NET_OFFLINE"]="true"
            record("warm both templates",[run([exe,"warm"],ROOT,env)])
            for kind in ["2d","3d"]:
                times=[]
                for i in range(args.repeats):
                    game=root/f"fresh-{kind}-{i}"
                    run([exe,"new",str(game),kind],ROOT,env)
                    times.append(run([exe,"dev",str(game),"--build"],ROOT,env))
                record(kind+" fresh after warm",times)
        out=ROOT/args.output
        out.parent.mkdir(parents=True,exist_ok=True)
        out.write_text(json.dumps(meta,indent=2)+"\n",encoding="utf8")
        print("Saved",out)
    finally:
        if args.keep:
            print("Build timings",root)
        elif root.resolve().parent==base.resolve() and root.name.startswith("run-"):
            shutil.rmtree(root)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--repeats",type=int,choices=range(3,21),default=7)
    p.add_argument("--linker",help="Optional target linker. Use rust-lld.exe on Windows to compare.")
    modes=p.add_mutually_exclusive_group()
    modes.add_argument("--only-templates",action="store_true")
    modes.add_argument("--only-shared",action="store_true")
    p.add_argument("--keep",action="store_true",help="Keep the temporary build trees and Cargo timing reports.")
    p.add_argument("--output",default=".lab/build-times.json")
    measure(p.parse_args())
