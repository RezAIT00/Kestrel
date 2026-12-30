"""Offline touch input and simultaneous button regression checks in Chromium."""
import argparse
from pathlib import Path

from playwright.sync_api import sync_playwright
from check_web import browser_timeout, CAPTURES, ROOT, capture, wait_observation


def check(browser, path):
    page = browser.new_page(viewport={"width": 390, "height": 844}, has_touch=True, device_scale_factor=1)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.on("console", lambda msg: errors.append(msg.text) if msg.type == "error" else None)
    page.set_default_timeout(browser_timeout(20000))
    page.context.set_offline(True)
    try:
        page.goto(path.as_uri())
        page.wait_for_function("window.Kestrel?.ready && gl.canvas.width===390")
        assert page.evaluate("navigator.maxTouchPoints > 0")
        page.evaluate("""() => {
            window.finger = (type,id,x,y) => {
                const canvas = document.getElementById('glcanvas');
                const item = new Touch({identifier:id, target:canvas, clientX:x, clientY:y, pageX:x, pageY:y});
                canvas.dispatchEvent(new TouchEvent(type,{changedTouches:[item],bubbles:true,cancelable:true}));
            };
            Kestrel.listen(e => { if(e.type==='recorded') window.recording=e.replay; });
        }""")
        page.evaluate("Kestrel.request('record')")
        wait_observation(page,"state.tick>=6")
        capture(page, path.stem+"-touch")
        page.evaluate("""() => {
            finger('touchstart',1,77,725);
            finger('touchmove',1,125,725);
            finger('touchstart',2,313,725);
        }""")
        page.evaluate("async()=>{window.startTick=(await Kestrel.invoke('observe')).tick}")
        wait_observation(page,"state.tick>=window.startTick+7")
        page.evaluate("finger('touchcancel', 2,313,725)")
        page.evaluate("async()=>{window.startTick=(await Kestrel.invoke('observe')).tick}")
        wait_observation(page,"state.tick>=window.startTick+5")
        page.evaluate("finger('touchend',1,125,725)")
        page.evaluate("async()=>{window.startTick=(await Kestrel.invoke('observe')).tick}")
        wait_observation(page,"state.tick>=window.startTick+6")
        page.evaluate("Kestrel.request('record')")
        page.wait_for_function("window.recording")
        tape = page.evaluate("window.recording")
        moves = [a["input"] for a in tape["actions"]]
        moving = lambda m: sum(x*x for x in m["axis"]) > 0.8
        assert any(moving(m) and m["action"] for m in moves), moves
        assert any(moving(m) and not m["action"] for m in moves), moves
        assert moves[-1] == {"axis":[0.0,0.0],"action":False,"target":None}, moves
        assert all(m["target"] is None for m in moves), moves
        result = page.evaluate("Kestrel.invoke('test',{replay:recording})")
        assert result["passed"], result
        page.set_viewport_size({"width":812,"height":375})
        page.wait_for_function("gl.canvas.width===812 && gl.canvas.height===375")
        page.evaluate("Kestrel.request('mode',{name:'reset'})")
        page.evaluate("window.recording=null")
        page.evaluate("Kestrel.request('record')")
        page.touchscreen.tap(576,121)
        page.evaluate("async()=>{window.startTick=(await Kestrel.invoke('observe')).tick}")
        wait_observation(page,"state.tick>=window.startTick+12")
        page.evaluate("Kestrel.request('record')")
        page.wait_for_function("window.recording")
        assert page.evaluate("recording.actions.some(a=>a.input.target!==null)"), page.evaluate("recording.actions")
        assert page.evaluate("gl.getError()") == 0
        assert not errors, errors
        print("PASS",path.name,"multitouch, cancelled action, replay, rotation and tap-to-move",flush=True)
    finally:
        page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", nargs="*", default=["dist/relay.html","dist/sunstep.html","dist/beacon.html"])
    args = parser.parse_args()
    CAPTURES.mkdir(exist_ok=True, parents=True)
    with sync_playwright() as p:
        with p.chromium.launch(headless=True, executable_path=p.chromium.executable_path,
                               args=["--enable-unsafe-swiftshader","--use-angle=swiftshader","--mute-audio"]) as browser:
            for name in args.files:
                check(browser, (ROOT/Path(name)).resolve())


if __name__ == "__main__":
    main()
