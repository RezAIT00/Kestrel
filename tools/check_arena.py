"""Play Arc Rally offline, then connect Chromium and a native client to a real Rust room."""
import argparse
import json
import os
from pathlib import Path
import subprocess

from playwright.sync_api import sync_playwright
from check_web import browser_timeout, CAPTURES, ROOT, capture

SUFFIX = ".exe" if os.name == "nt" else ""


def start(executable, *args):
    startup=None
    if os.name=="nt":
        startup=subprocess.STARTUPINFO()
        startup.dwFlags|=subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow=subprocess.SW_HIDE
    return subprocess.Popen([str(executable),*args],cwd=ROOT,stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,encoding="utf-8",
        startupinfo=startup,
        creationflags=getattr(subprocess,"CREATE_NO_WINDOW",0))


def stop(process):
    if process.poll() is None:
        process.terminate()
    try:
        process.communicate(timeout=4)
    except subprocess.TimeoutExpired:
        process.kill()
        process.communicate()


def state(page):
    return page.evaluate("Kestrel.request('arena')")


def wait_state(page, predicate, timeout=20000):
    # Each request is fulfilled during a presentation frame. Await its result
    # explicitly so a pending promise cannot itself count as a truthy state.
    return page.evaluate("""async timeout => {
        const end=performance.now()+timeout;
        let s;
        do {
            s=await Kestrel.request('arena');
            if (""" + predicate + """) return s;
        } while (performance.now()<end);
        throw Error("Timed out, last state "+JSON.stringify(s));
    }""",browser_timeout(timeout))


def local(browser,html):
    page=browser.new_page(viewport={"width":1280,"height":760})
    page.context.set_offline(True)
    errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    page.on("websocket",lambda s:errors.append("Unexpected network connection "+s.url))
    try:
        page.goto(html.as_uri())
        page.wait_for_function("window.Kestrel?.ready")
        assert state(page)["mode"]=="menu"
        capture(page,"arena")
        page.mouse.click(362,703)
        wait_state(page,"s.mode==='solo' && s.phase==='Live'")
        page.keyboard.down("d")
        wait_state(page,"s.players[0][0]>-238")
        page.keyboard.press("Space")
        wait_state(page,"s.dash[0]>0")
        page.keyboard.up("d")
        capture(page,"arena-play")
        page.keyboard.press("p")
        paused=wait_state(page,"s.paused")
        assert state(page)["tick"]==paused["tick"]
        page.keyboard.press("Escape")
        wait_state(page,"s.mode==='menu'")
        page.keyboard.press("2")
        wait_state(page,"s.mode==='local' && s.phase==='Live'")
        page.keyboard.down("s")
        page.keyboard.down("ArrowUp")
        wait_state(page,"s.players[0][1]>40 && s.players[1][1]<-40")
        page.keyboard.up("s")
        page.keyboard.up("ArrowUp")
        page.keyboard.press("Escape")
        wait_state(page,"s.mode==='menu'")
        page.set_viewport_size({"width":390,"height":844})
        page.wait_for_function("gl.canvas.width===390 && gl.canvas.height===844")
        capture(page,"arena-phone")
        page.set_viewport_size({"width":844,"height":390})
        page.wait_for_function("gl.canvas.width===844 && gl.canvas.height===390")
        capture(page,"arena-landscape")
        assert page.evaluate("gl.getError()")==0
        assert not errors, errors
        print("PASS offline menu, keyboard, mouse, dash, pause, local versus and rotations",flush=True)
    except Exception:
        capture(page,"arena-offline-failed")
        raise
    finally:
        page.close()


def touch(browser,html):
    page=browser.new_page(viewport={"width":390,"height":844},has_touch=True)
    page.context.set_offline(True)
    page.set_default_timeout(browser_timeout(15000))
    try:
        page.goto(html.as_uri())
        page.wait_for_function("window.Kestrel?.ready")
        page.touchscreen.tap(317,793)
        field=page.locator("#kestrel-text-dialog input")
        field.wait_for()
        assert field.input_value().startswith("ws://127.0.0.1")
        field.fill("ws://127.0.0.1:11")
        page.get_by_role("button",name="Cancel").click()
        wait_state(page,"s.mode==='menu'")
        page.touchscreen.tap(195,793)
        wait_state(page,"s.mode==='local' && s.phase==='Live'")
        page.evaluate("""() => {
            window.finger=(type,id,x,y)=>{
                const target=document.querySelector("#glcanvas");
                const point=new Touch({identifier:id,target,clientX:x,clientY:y,pageX:x,pageY:y});
                target.dispatchEvent(new TouchEvent(type,{changedTouches:[point],cancelable:true,bubbles:true}));
            };
            finger("touchstart",1,300,595);
            finger("touchstart",2,80,252);
        }""")
        wait_state(page,"s.players[0][1]>50 && s.players[1][1]<-50")
        page.evaluate("""()=>{
            finger("touchstart",3,71,793);
            finger("touchstart",4,318,793);
        }""")
        wait_state(page,"s.dash[0]>0&&s.dash[1]>0")
        page.evaluate("""()=>{
            finger("touchend",1,300,595);finger("touchend",2,80,252);
            finger("touchcancel",3,71,793);finger("touchcancel",4,318,793);
        }""")
        capture(page,"arena-four-touch")
        page.touchscreen.tap(195,793)
        wait_state(page,"s.mode==='menu'")
        assert page.evaluate("gl.getError()")==0
        print("PASS portrait join dialog, local versus, four simultaneous touches",flush=True)
    except Exception:
        capture(page,"arena-touch-failed")
        raise
    finally:
        page.close()


def online(browser,html,exe):
    host=start(exe,"--serve","127.0.0.1:0","--ticks","2400")
    probe=None
    page=browser.new_page(viewport={"width":1280,"height":760})
    errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    try:
        first=host.stdout.readline().strip()
        assert first.startswith("Listening on ws://127.0.0.1:"),first
        endpoint=first.split()[-1]
        page.goto(html.as_uri())
        page.wait_for_function("window.Kestrel?.ready")
        page.keyboard.press("j")
        wait_state(page,"s.mode==='address'")
        page.keyboard.type(endpoint,delay=14)
        capture(page,"arena-join")
        page.keyboard.press("Enter")
        a=wait_state(page,"s.mode==='online' && s.seat===0 && s.snapshots>=3")
        probe=start(exe,"--probe",endpoint,"--ticks","260")
        b=wait_state(page,"s.connected===3 && s.phase==='Live' && s.ack>10")
        page.keyboard.down("s")
        observed=wait_state(page,"s.players[0][1]>64 && s.ack>"+str(b["ack"]+3))
        page.keyboard.up("s")
        capture(page,"arena-network")
        out,err=probe.communicate(timeout=12)
        assert probe.returncode==0, (out,err)
        result=json.loads(out.strip().splitlines()[-1])
        assert result["seat"]==1 and result["peak"]==2 and result["snapshots"]>65 and result["ack"]>150,result
        assert result["tick"]>=observed["tick"]>a["tick"]
        wait_state(page,"s.connected===1")
        replacement=browser.new_page(viewport={"width":880,"height":530})
        try:
            replacement.goto(html.as_uri())
            replacement.wait_for_function("window.Kestrel?.ready")
            replacement.evaluate("endpoint=>Kestrel.request('join',{endpoint})",endpoint)
            c=wait_state(replacement,"s.connected===3 && s.seat===1 && s.snapshots>=4")
            now=wait_state(page,"s.connected===3 && s.seat===0")
            assert c["tick"]>observed["tick"] and abs(c["tick"]-now["tick"])<60,(c,now)
            assert c["round"]==now["round"]
            assert not errors,errors
            assert page.evaluate("gl.getError()")==replacement.evaluate("gl.getError()")==0
        finally:
            replacement.close()
        wait_state(page,"s.connected===1")
        native=start(exe,"--connect",endpoint,"--frames","180")
        try:
            wait_state(page,"s.connected===3")
            native_out,native_err=native.communicate(timeout=15)
            assert native.returncode==0,(native_out,native_err)
            session=json.loads(native_out.strip().splitlines()[-1])
            assert session["mode"]=="online" and session["seat"]==1 and session["ack"]>0,session
            print("PASS graphical native player",session["snapshots"],"snapshots",flush=True)
        finally:
            stop(native)
        stop(host)
        wait_state(page,"s.mode==='menu' && !!s.error")
        print("PASS native and browser multiplayer, peer handoff, host loss",result,flush=True)
    except Exception:
        capture(page,"arena-online-failed")
        print("Arena state",state(page),flush=True)
        raise
    finally:
        page.close()
        if probe:stop(probe)
        stop(host)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arena",type=Path,default=Path("dist/kestrel-arena"+SUFFIX))
    parser.add_argument("--html",type=Path,default=Path("dist/arena.html"))
    parser.add_argument("--local",action="store_true")
    parser.add_argument("--network",action="store_true")
    args=parser.parse_args()
    CAPTURES.mkdir(exist_ok=True,parents=True)
    with sync_playwright() as p:
        with p.chromium.launch(headless=True,executable_path=p.chromium.executable_path,
            args=["--enable-unsafe-swiftshader","--use-angle=swiftshader","--mute-audio",
                  "--disable-renderer-backgrounding","--disable-background-timer-throttling"]) as browser:
            if not args.network:
                local(browser,args.html.resolve())
                touch(browser,args.html.resolve())
            if not args.local:online(browser,args.html.resolve(),args.arena.resolve())


if __name__=="__main__":
    main()
