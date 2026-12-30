"""Exercise the first-person input paths in an offline WebGL build."""
import argparse
from pathlib import Path

from playwright.sync_api import sync_playwright
from check_web import browser_timeout, CAPTURES, ROOT, capture, wait_observation


def check(browser, path, touch):
    size = {"width": 390, "height": 844} if touch else {"width": 1080, "height": 676}
    page = browser.new_page(viewport=size, has_touch=touch, device_scale_factor=1)
    page.context.set_offline(True)
    page.set_default_timeout(browser_timeout(25000))
    errors = []
    page.on("pageerror", lambda exc: errors.append(str(exc)))
    page.on("console", lambda msg: errors.append(msg.text) if msg.type == "error" else None)
    try:
        page.goto(path.as_uri())
        page.wait_for_function("window.Kestrel?.ready && gl.canvas.width===" + str(size["width"]))
        page.evaluate("""()=>{
          window.finger=(type,id,x,y)=>{
            const canvas=gl.canvas;
            const point=new Touch({identifier:id,target:canvas,clientX:x,clientY:y,pageX:x,pageY:y});
            canvas.dispatchEvent(new TouchEvent(type,{changedTouches:[point],bubbles:true,cancelable:true}));
          };
          Kestrel.listen(e=>{
            if(e.type==='recorded')window.tape=e.replay;
            if(e.type==='replay_end')window.finished=e;
          });
        }""")
        page.evaluate("Kestrel.request('record')")
        wait_observation(page, "state.walk?.grounded && state.tick>=3")
        capture(page, "vault-touch" if touch else "vault-spawn")
        if touch:
            page.evaluate("""()=>{
              finger('touchstart',1,77,725);
              finger('touchmove',1,77,679);
              finger('touchstart',2,313,625);
              finger('touchstart',3,160,446);
              finger('touchmove',3,250,475);
            }""")
        else:
            page.mouse.move(540, 350)
            page.mouse.down(button="right")
            page.mouse.move(690, 378, steps=3)
            page.mouse.up(button="right")
            page.keyboard.down("w")
            page.keyboard.down("Space")
        air = wait_observation(page, "state.walk.yaw>12 && state.walk.pitch>3 && state.player.position[1]>.05")
        assert not air["walk"]["grounded"] and air["walk"]["camera"]["first_person"]
        if touch:
            page.evaluate("""()=>{
                finger('touchend',1,77,679);finger('touchend',2,313,625);finger('touchcancel',3,250,475);
            }""")
        else:
            page.keyboard.up("w")
            page.keyboard.up("Space")
        last = wait_observation(page, "state.walk.grounded && state.tick>" + str(air["tick"] + 4))
        assert last["player"]["position"][2] < 8.7, last["player"]
        page.evaluate("Kestrel.request('record')")
        page.wait_for_function("window.tape")
        assert page.evaluate("tape.actions.some(a=>a.input.jump) && tape.actions.some(a=>a.input.look)")
        assert page.evaluate("tape.actions.every(a=>a.input.target===null)")
        assert page.evaluate("Kestrel.invoke('test',{replay:tape})")["passed"]
        page.evaluate("Kestrel.request('replay',{replay:tape})")
        page.wait_for_function("window.finished")
        assert page.evaluate("finished.passed")
        if not touch:
            page.evaluate("Kestrel.request('mode',{name:'reset'})")
            wait_observation(page, "state.tick>2")
            page.mouse.click(660, 422)
            page.wait_for_function("document.pointerLockElement===gl.canvas")
            # Let the queued lock event reach Rust before the motion sample.
            locked = page.evaluate("Kestrel.invoke('observe')")
            wait_observation(page, "state.tick>" + str(locked["tick"] + 6))
            page.evaluate("gl.canvas.dispatchEvent(new MouseEvent('mousemove',{movementX:157,movementY:-28}))")
            wait_observation(page, "state.walk.yaw>10")
            page.keyboard.press("Enter")
            page.wait_for_function("!document.pointerLockElement")
            paused = page.evaluate("Kestrel.invoke('observe')")
            assert page.evaluate("Kestrel.invoke('observe')")["tick"] == paused["tick"]
        assert page.evaluate("gl.getError()") == 0
        assert not errors, errors
        print("PASS walk", "touch" if touch else "drag + pointer lock", "jump, look, movement and replay", flush=True)
    except Exception:
        print("Input errors", errors[:4], flush=True)
        capture(page, "walk-error")
        if page.evaluate("window.Kestrel?.ready"):
            state = page.evaluate("Kestrel.invoke('observe')")
            print(state.get("walk"), state.get("player"))
        raise
    finally:
        page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("html", type=Path, nargs="?", default=ROOT / "dist/vault.html")
    args = parser.parse_args()
    CAPTURES.mkdir(exist_ok=True, parents=True)
    with sync_playwright() as p:
        with p.chromium.launch(headless=True, executable_path=p.chromium.executable_path,
                               args=["--enable-unsafe-swiftshader", "--use-angle=swiftshader", "--mute-audio"]) as browser:
            for touch in [False, True]:
                check(browser, args.html.resolve(), touch)


if __name__ == "__main__":
    main()
