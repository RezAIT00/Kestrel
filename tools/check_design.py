"""Exercise the offline level generator, unsaved scene guard and solution replay."""
import argparse
from pathlib import Path
from playwright.sync_api import sync_playwright
from check_web import ROOT, CAPTURES, capture


def run(browser,path):
    page=browser.new_page(viewport={"width":1440,"height":900},device_scale_factor=1)
    page.context.set_offline(True)
    page.set_default_timeout(60000)
    errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    page.on("console",lambda m:errors.append(m.text) if m.type=="error" else None)
    try:
        page.goto(path.as_uri())
        wait,click,find=page.wait_for_function,page.click,page.locator
        wait("window.Kestrel?.ready && document.querySelectorAll('#tiles .tile').length>20")
        page.evaluate("""()=>Kestrel.listen(e=>{
          if(e.type==='state')window.world=e;
          if(e.type==='replay_end')window.finished=e;
        })""")
        page.evaluate("Kestrel.send({type:'state'})")
        wait("window.world")
        click("#ai-button")
        click("#generate-level")
        generate=find("#modal-actions").get_by_text("Generate",exact=True)
        open_level=find("#modal-actions").get_by_text("Open level",exact=True)
        assert open_level.is_disabled()
        find("#level-prompt").fill("Small 3D ruins with 4 crystals and 1 patrol")
        generate.click()
        wait("!document.querySelector('#level-preview').hidden")
        assert "4 pickups" in find("#level-report").inner_text()
        assert "1 patrol" in find("#level-report").inner_text()
        assert page.evaluate("world.scene.name==='Beacon Bay' && world.scene.revision===0")
        capture(page,"studio-generate")
        find("#level-seed").fill("77")
        assert open_level.is_disabled()
        click('[data-recipe="0"]')
        generate.click()
        wait("!document.querySelector('#level-preview').hidden")
        assert "garden" in find("#level-report").inner_text()
        open_level.click()
        wait("world.scene.name.startsWith('Fernwalk 77-') && world.two")
        assert "Verified" in find("#test-result").inner_text()
        assert "dirty" in find("#scene-name").get_attribute("class")
        assert page.evaluate("document.querySelectorAll('#tiles .tile').length")>=18
        capture(page,"studio-generated-level")
        click("#watch-replay")
        wait("window.finished",timeout=150000)
        assert page.evaluate("finished.passed"), page.evaluate("window.finished")
        click("#stop")
        click("#project-menu")
        find("#menu").get_by_text("Generate level",exact=False).click()
        click('[data-recipe="3"]')
        generate.click()
        wait("!document.querySelector('#level-preview').hidden")
        open_level.click()
        wait("document.querySelector('#modal-title').innerText.includes('Switch projects')")
        find("#modal-actions").get_by_text("Cancel").click()
        assert page.evaluate("world.scene.name.startsWith('Fernwalk 77-')")
        click("#generate-level")
        click('[data-recipe="1"]')
        generate.click()
        wait("!document.querySelector('#level-preview').hidden")
        find("#modal-actions").get_by_text("Add to game",exact=True).click()
        wait("document.querySelector('#level-count').textContent==='1 / 2'")
        assert page.evaluate("world.scene.name.startsWith('Fernwalk 77-')")
        click("#levels")
        assert find(".level-entry").count()==2
        assert find(".level-name input").last.input_value()=="forge-77"
        assert page.evaluate("gl.getError()")==0
        assert not errors,errors
        print("PASS generator preview, constraints, verified playback, unsaved changes guard and adding a level to a game",flush=True)
    except Exception:
        capture(page,"design-failed")
        raise
    finally:
        page.close()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("html",nargs="?",default="dist/Kestrel-Studio.html",type=Path)
    args=parser.parse_args()
    CAPTURES.mkdir(exist_ok=True,parents=True)
    with sync_playwright() as p:
        with p.chromium.launch(headless=True,executable_path=p.chromium.executable_path,
                args=["--enable-unsafe-swiftshader","--use-angle=swiftshader","--mute-audio","--disable-background-networking","--renderer-process-limit=1"]) as browser:
            run(browser,(ROOT/args.html).resolve())


if __name__=="__main__":
    main()
