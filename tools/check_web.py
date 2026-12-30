"""Offline WebGL smoke suite. Requires Python, playwright with Chromium, and Pillow."""
import argparse
import io
import os
from pathlib import Path
from PIL import Image
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]
CAPTURES = ROOT / ".lab" / "captures"


def browser_timeout(milliseconds):
    """Allow for software WebGL on one capped CPU. Game timing is unchanged."""
    if os.environ.get("KESTREL_QUIET_BUILD") == "1":
        return max(90000, milliseconds * 3)
    return milliseconds


def capture(page, name):
    image = page.screenshot(path=str(CAPTURES / (name + ".png")))
    pixels = Image.open(io.BytesIO(image)).convert("RGB")
    colors = pixels.getcolors(32)
    assert colors is None or len(colors) > 6, f"Empty image {name}"
    return image


def wait_observation(page, predicate, timeout=20000):
    return page.evaluate("""async timeout => {
        const end=performance.now()+timeout;
        let state;
        do {
            state=await Kestrel.invoke("observe");
            if (""" + predicate + """)return state;
        } while(performance.now()<end);
        throw Error("Timed out at tick "+state.tick);
    }""",browser_timeout(timeout))


def exercise_player(page, path):
    """Drive real simulation and presentation from the public player API."""
    page.set_viewport_size({"width": 390, "height": 844})
    page.wait_for_function("gl.canvas.width === 390 && gl.canvas.height === 844")
    capture(page, path.stem + "-phone")
    page.set_viewport_size({"width": 820, "height": 520})
    page.wait_for_function("gl.canvas.width === 820 && gl.canvas.height === 520")
    result = page.evaluate("""async () => {
        const k = window.Kestrel;
        await k.request("mode",{name:"pause"});
        const state = await k.invoke("observe");
        const base_revision = state.revision;
        await k.invoke("reset",{base_revision,tick:state.tick});
        const args = {base_revision,tick:0,ticks:8,input:{axis:[1,0]}};
        const after = await k.invoke("step",args);
        try { await k.invoke("step",args); throw Error("Accepted stale step"); }
        catch(e) { if(!e.message.includes("stale tick"))throw e; }
        const initial = await k.invoke("reset",{base_revision,tick:after.tick});
        if(!initial.has_goal) return {after};
        const solution = await k.invoke("autoplay",{record:true});
        const checked = await k.invoke("test",{replay:solution.replay});
        k.listen(e=>{if(e.type==="replay_end")window.endOfRun=e;});
        await k.request("replay",{replay:solution.replay});
        return {after,solved:checked.passed&&checked.complete,tick:checked.tick};
    }""")
    assert result["after"]["tick"] == 8 and not result["after"]["faults"], result
    if "solved" in result:
        assert result["solved"], result
        page.wait_for_function("window.endOfRun", timeout=browser_timeout(60000))
        end = page.evaluate("endOfRun")
        assert end["passed"] and end["tick"] == result["tick"], end
        capture(page, path.stem + "-won")
        page.mouse.click(410, 265)
        wait_observation(page,"!state.complete && state.tick<"+str(result["tick"]))
    print("PASS mobile, live agent controls and replay", path.stem, flush=True)


def check(browser, path, exercise=False):
    page = browser.new_page(viewport={"width": 1120, "height": 700}, device_scale_factor=1)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    def log(msg):
        if msg.type in ("error", "warning") or "panicked" in msg.text:
            print(msg.type, msg.text[:1500])
        if msg.type == "error" or "panicked" in msg.text or "WebGL: INVALID" in msg.text:
            errors.append(msg.text)
    page.on("console", log)
    page.on("dialog", lambda dlg: (errors.append(dlg.message), dlg.dismiss()))
    page.set_default_timeout(browser_timeout(15000))
    page.context.set_offline(True)
    try:
        page.goto(path.as_uri())
        page.wait_for_function("window.Kestrel?.ready || document.querySelector('#loading').textContent.includes('could not run')")
        assert page.evaluate("window.Kestrel.ready"), page.locator("#loading").text_content()
        page.wait_for_function("window.gl && gl.canvas.width > 0")
        page.evaluate("() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))")
        initial = capture(page, path.stem)
        if path.stem in ("orbit", "bounce"):
            page.mouse.click(400, 125)
            page.wait_for_timeout(250)
            assert capture(page, path.stem + "-later") != initial, "No visible animation"
            page.set_viewport_size({"width":750, "height":500})
            page.wait_for_function("gl.canvas.width == 750 && gl.canvas.height == 500")
        elif exercise:
            exercise_player(page, path)
        assert page.evaluate("gl.getError()") == 0, "WebGL error"
        assert not errors, errors
        print("PASS", path.name)
    finally:
        page.close()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", nargs="*", default=["dist/orbit.html", "dist/bounce.html"])
    parser.add_argument("--exercise", action="store_true", help="Drive the scene player and verify a full game replay")
    args=parser.parse_args()
    CAPTURES.mkdir(exist_ok=True, parents=True)
    with sync_playwright() as p:
        with p.chromium.launch(headless=True, executable_path=p.chromium.executable_path,
                               args=["--enable-unsafe-swiftshader", "--use-angle=swiftshader", "--mute-audio",
                                     "--disable-background-networking", "--renderer-process-limit=1"]) as browser:
            for path in args.files:
                check(browser, (ROOT / path).resolve(), args.exercise)


if __name__ == "__main__":
    main()
