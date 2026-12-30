"""Offline smoke test for Studio's organizer, AI sensors and playable game export."""
import argparse
import base64
import json
from pathlib import Path
import re
import tempfile

from playwright.sync_api import sync_playwright
from check_web import ROOT, CAPTURES, capture


def inspect_studio(page, initial, folder):
    page.set_viewport_size({"width": 1152, "height": 686})
    page.goto(initial.as_uri())
    page.wait_for_function('window.Kestrel?.ready && document.querySelector("#scene-name").textContent==="Beacon Bay"')
    assert page.evaluate("Kestrel.invoke('frame_limit')")["fps"] == 30
    preset = json.loads((ROOT/"samples/patches/patrol.json").read_text(encoding="utf8"))
    result = page.evaluate("patch=>Kestrel.invoke('preview',{patch})", preset)
    behavior = next(n["components"]["script"] for n in result["nodes"] if n["id"]==8)
    assert "let wave" in behavior["source"] and "wasm" not in behavior
    assert abs(behavior["params"][2]-0.6)<0.0001
    assert page.evaluate("Kestrel.invoke('observe')")["revision"] == 0
    print("PASS browser Rust preset preview with no binary data in the proposal",flush=True)
    page.evaluate("Kestrel.request('frame_limit',{fps:24})")
    assert page.evaluate("Kestrel.invoke('frame_limit')")["fps"] == 24
    page.locator("#ai-button").click()
    page.locator("#sense").click()
    page.wait_for_function('document.querySelector("#sense-tick")?.textContent.startsWith("Tick ")')
    assert page.locator("#sense-list button").count() >= 1
    page.select_option("#sense-range", "32")
    page.get_by_role("button", name="Scan again", exact=True).click()
    page.wait_for_function('!document.querySelector("#modal-actions button.primary").disabled')
    capture(page, "studio-sensors")
    page.get_by_role("button", name="Close", exact=True).last.click()
    page.locator("#test-scene").click()
    page.locator("#inspect-replay").click()
    page.wait_for_function('document.querySelector("#scrub-info")?.textContent.startsWith("Start")')
    assert page.evaluate("Kestrel.invoke('observe')")["tick"] == 0
    page.locator("#scrub-next").click()
    page.wait_for_function('document.querySelector("#scrub-tick").textContent.startsWith("Tick 1 /")')
    page.locator("#scrub-back").click()
    page.wait_for_function('document.querySelector("#scrub-tick").textContent.startsWith("Tick 0 /")')
    first = page.locator("#scrub-event option").nth(1).get_attribute("value")
    page.select_option("#scrub-event", first)
    page.wait_for_function('t=>document.querySelector("#scrub-range").value===t',arg=first)
    assert page.evaluate("Kestrel.invoke('observe')")["tick"] == int(first)
    capture(page, "studio-inspector")
    page.locator("#scrub-details").click()
    page.wait_for_function('document.querySelector("#modal-title").textContent.startsWith("Replay")')
    page.keyboard.press("Escape")
    page.wait_for_selector("#modal",state="hidden")
    page.locator("#scrub-close").click()
    page.wait_for_selector("#replay-inspector",state="detached")
    assert page.evaluate("Kestrel.invoke('observe')")["tick"] == 0
    print("PASS replay inspection, forward and reverse stepping, event seeking and frame data",flush=True)
    page.locator("[data-action=patch]").click()
    model=page.evaluate("Kestrel.invoke('inspect')")
    pickup=next(n["id"] for n in model["nodes"] if "pickup" in n["components"])
    patch={"base_revision":model["revision"],"ops":[
        {"op":"rename_scene","name":"Pilot & <em>stars</em>"},{"op":"remove","id":pickup}]}
    page.fill("#proposal",json.dumps(patch))
    page.get_by_role("button",name="Preview",exact=True).click()
    page.locator("#compare-patch").click()
    page.wait_for_selector("#patch-result table")
    assert "Regression" in page.locator("#comparison-status").inner_text()
    assert page.locator("#patch-changes em").count()==0
    assert "<em>stars</em>" in page.locator("#patch-changes").inner_text()
    assert "Removed" in page.locator("#patch-changes").inner_text()
    assert page.get_by_role("button",name="Apply anyway").is_enabled()
    capture(page,"studio-review")
    with page.expect_download() as report:
        page.locator("#save-review").click()
    dest=folder/"report.json"
    report.value.save_as(dest)
    audit=json.loads(dest.read_text(encoding="utf8"))
    assert audit["base_revision"]==model["revision"] and audit["comparison"]["summary"]=="Regression"
    assert audit["comparison"]["failures"]["after"]
    page.fill("#proposal",json.dumps(dict(patch,ops=[])))
    assert page.locator("#patch-review").is_hidden()
    assert page.locator("#modal-actions button.primary").is_disabled()
    page.get_by_role("button",name="Cancel",exact=True).click()
    assert page.evaluate("Kestrel.invoke('inspect')")==model
    print("PASS proposed edit comparison caught a broken solution and preserved the live scene",flush=True)
    page.locator("#levels").click()
    page.fill("#game-title", "Voyage & Home")
    page.locator(".level-name input").first.fill("port")
    page.select_option("#level-sample", "starwake")
    page.locator("#level-append").click()
    page.locator(".level-entry").nth(1).wait_for()
    page.locator('[data-level="up"]').nth(1).click()
    assert page.locator(".level-name b").first.inner_text() == "Starwake"
    page.locator('[data-level="copy"]').first.click()
    assert page.locator(".level-entry").count() == 3
    page.locator('[data-level="remove"]').last.click()
    assert page.locator(".level-entry").count() == 2
    page.locator(".level-name input").first.fill("PORT")
    page.locator("#modal-actions button.primary").click()
    page.wait_for_selector("#modal-error")
    assert "different key" in page.locator("#modal-error").inner_text()
    page.locator(".level-name input").first.fill("launch")
    page.locator("#check-levels").click()
    page.wait_for_function('document.querySelector("#level-note").textContent.includes("checked")')
    assert "2 / 2 passed" in page.locator("#level-note").inner_text()
    assert page.locator(".level-entry small.good").count() == 2
    capture(page, "studio-levels")
    page.locator('[data-level="open"]').first.click()
    page.wait_for_selector("#modal", state="hidden")
    assert page.locator("#scene-name").inner_text() == "Starwake"
    assert page.locator("#level-count").inner_text() == "1 / 2"
    with page.expect_download() as d:
        page.locator("#save").click()
    bundle = folder / "draft.game.json"
    d.value.save_as(bundle)
    game = json.loads(bundle.read_text(encoding="utf8"))
    assert game["title"] == "Voyage & Home" and [l["key"] for l in game["levels"]] == ["launch", "port"]
    assert [l["scene"]["name"] for l in game["levels"]] == ["Starwake", "Beacon Bay"]
    page.locator("#levels").click()
    page.locator('[data-level="open"]').last.click()
    page.wait_for_selector("#modal", state="hidden")
    assert page.locator("#scene-name").inner_text() == "Beacon Bay"
    assert page.locator("#level-count").inner_text() == "2 / 2"
    page.set_input_files("#open-file", bundle)
    page.wait_for_function('document.querySelector("#level-count").textContent==="1 / 2"')
    assert page.locator("#scene-name").inner_text() == "Starwake"
    with page.expect_download() as d:
        page.locator("#export").click()
    html = folder / "Voyage.html"
    d.value.save_as(html)
    content = html.read_text(encoding="utf8")
    doc = json.loads(base64.b64decode(re.search(r'id="project">([^<]+)</script>', content)[1]))
    assert doc == game, "Studio export dropped levels or modified the document"
    assert 'id="level-editor"' not in content
    assert page.evaluate("gl.getError()") == 0
    print("PASS Studio sensors, authoring, validation, reordering, save, reopen and export", flush=True)
    return html


def play(page, html):
    page.set_viewport_size({"width": 620, "height": 410})
    page.goto(html.as_uri() + "?fps=24")
    page.wait_for_function("window.Kestrel?.ready")
    assert page.evaluate("Kestrel.invoke('frame_limit')")["fps"] == 24
    result = page.evaluate("""async () => {
      const k=Kestrel, campaign=await k.invoke('campaign');
      await k.request('mode',{name:'pause'});
      const head=await k.invoke('observe'), base_revision=head.revision;
      let early=false;
      try{await k.request('next_level');}catch(e){early=e.message.includes('finish');}
      let state=await k.invoke('reset',{base_revision,tick:head.tick});
      const demo=await k.invoke('autoplay',{record:true});
      for(const action of demo.replay.actions){
        let left=action.ticks;
        while(left>0) {
          const ticks=Math.min(600,left);
          state=await k.invoke('step',{base_revision,tick:state.tick,ticks,input:action.input||{}});
          left-=ticks;
        }
      }
      return {campaign,early,complete:state.complete,checkpoint:await k.invoke('checkpoint')};
    }""")
    assert result["early"] and result["complete"] and result["campaign"]["key"] == "launch", result
    assert result["checkpoint"]["best"][0]["ticks"] > 0, result
    capture(page, "game-transition")
    page.locator("#glcanvas").focus()
    page.keyboard.press("Enter")
    page.wait_for_function("async()=> (await Kestrel.invoke('campaign')).key==='port'")
    page.wait_for_function("async()=> (await Kestrel.invoke('inspect')).name==='Beacon Bay'")
    saved = page.evaluate("Kestrel.invoke('checkpoint')")
    assert saved["level"] == 1
    page.reload()
    page.wait_for_function("window.Kestrel?.ready")
    assert page.evaluate("Kestrel.invoke('checkpoint')") == saved
    invalid = dict(saved, level=50)
    rejected = page.evaluate("""async checkpoint=>{
        try{await Kestrel.request("restore_checkpoint",{checkpoint});return false;}
        catch(e){return e.message.includes("invalid");}
    }""", invalid)
    assert rejected and page.evaluate("Kestrel.invoke('checkpoint')") == saved
    page.evaluate("Kestrel.request('restart_game')")
    assert page.evaluate("Kestrel.invoke('campaign')")["level"] == 0
    page.evaluate("checkpoint=>Kestrel.request('restore_checkpoint',{checkpoint})", saved)
    assert page.evaluate("Kestrel.invoke('checkpoint')") == saved
    page.set_viewport_size({"width": 376, "height": 660})
    page.wait_for_function("gl.canvas.width===376 && gl.canvas.height===660")
    capture(page, "game-resume")
    assert page.evaluate("gl.getError()") == 0
    print("PASS playable 2D to 3D transition, resume, invalid save isolation and restart", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("studio", nargs="?", type=Path, default=ROOT / "dist/Kestrel-Studio.html")
    args = parser.parse_args()
    CAPTURES.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(prefix="Game test ", dir=ROOT / ".lab") as temp, sync_playwright() as p:
        opts=["--enable-unsafe-swiftshader", "--use-angle=swiftshader", "--mute-audio",
              "--disable-background-networking", "--renderer-process-limit=1", "--disable-extensions"]
        with p.chromium.launch(headless=True, executable_path=p.chromium.executable_path, args=opts) as browser:
            page=browser.new_page(accept_downloads=True)
            page.context.set_offline(True)
            page.set_default_timeout(60000)
            errors=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("console",lambda m:errors.append(m.text[:512]) if m.type=="error" or "panicked" in m.text else None)
            try:
                html=inspect_studio(page,args.studio.resolve(),Path(temp))
                play(page,html)
                assert not errors,errors
            except Exception:
                print("Console errors:",errors,flush=True)
                page.screenshot(path=str(CAPTURES/"check-game-failure.png"))
                raise
            finally:
                page.close(run_before_unload=False)


if __name__ == "__main__":
    main()
