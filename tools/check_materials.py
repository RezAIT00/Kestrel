"""Exercise actual material inputs, map sharing and exported pixels in offline Studio."""
import argparse
import base64
import io
import json
from pathlib import Path
import struct
import tempfile
import zlib
from PIL import Image
from playwright.sync_api import sync_playwright
from check_web import browser_timeout, ROOT,CAPTURES,capture
from check_studio import glb_triangle


def fixture():
    return {"version":1,"name":"Surface tests","nodes":[
        {"id":1,"name":"World","components":{"world":{"mode":"3d","target":[0,0,0],"pitch":12,
            "yaw":16,"distance":7,"sky":"#26314d","horizon":"#697899","shadows":False,"grid":False}}},
        {"id":2,"name":"Block","scale":[2.8,2.8,2.8],"components":{"mesh":{"shape":"cube"}}},
        {"id":3,"name":"Orb","translation":[3.1,0,0],"scale":[2.2,2.2,2.2],"components":{"mesh":{"shape":"sphere"}}},
        {"id":4,"name":"Flag","translation":[-3.3,-0.3,0],"components":{"asset":{"format":"glb",
            "data":base64.b64encode(glb_triangle(True)).decode()},"animator":{"clip":0}}}
    ]}


def png():
    # Synthetic 3 by 2 test texture, verifying the non-power-of-two path.
    def chunk(tag,data):
        return struct.pack(">I",len(data))+tag+data+struct.pack(">I",zlib.crc32(tag+data))
    return (b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">IIBBBBB",3,2,8,6,0,0,0))+
        chunk(b"IDAT",zlib.compress((b"\0"+bytes([249,26,157,255])*3)*2))+chunk(b"IEND",b""))


def check(browser,html,temp):
    page=browser.new_page(viewport={"width":1512,"height":950},device_scale_factor=1,accept_downloads=True)
    errors=[]
    page.context.set_offline(True)
    page.set_default_timeout(browser_timeout(15000))
    page.on("pageerror",lambda e:errors.append(str(e)))
    page.on("console",lambda m:errors.append(m.text) if m.type=="error" else None)
    wait,click,find=page.wait_for_function,page.click,page.locator
    def select(node):
        click(f'.node[data-id="{node}"] .node-name')
        wait(f"world.selected==={node}")
    def maps(n):
        wait("window.metric && metric.material_maps==="+str(n))
    def swatch():
        wait("document.querySelector('#mat-info')?.innerText.includes('MiB')")
    def upload(button,file):
        with page.expect_file_chooser() as chooser:
            click(button)
        chooser.value.set_files(file)
    try:
        page.goto(html.as_uri())
        wait("window.Kestrel?.ready && document.querySelectorAll('#tiles .tile').length>15")
        page.evaluate("""async scene=>{
            Kestrel.listen(e=>{if(e.type==='state')window.world=e;if(e.type==='metrics')window.metric=e;});
            await Kestrel.request('load',{scene});
            await new Promise(requestAnimationFrame);
            const report=window.gpu={create:0,remove:0};
            const create=gl.createTexture.bind(gl),del=gl.deleteTexture.bind(gl);
            gl.createTexture=(...args)=>{report.create++;return create(...args);};
            gl.deleteTexture=(...args)=>{report.remove++;return del(...args);};
        }""",fixture())
        wait("window.world && world.scene.name==='Surface tests'")
        select(2)
        click('[data-edit="material"]')
        wait("world.scene.revision===1")
        find("#mat-pattern").select_option("panel")
        maps(5)
        swatch()
        capture(page,"studio-material")
        assert page.evaluate("gpu.create>=5")
        initial=page.evaluate("({...gpu})")
        field=find('[data-key="material"][data-prop="roughness"]')
        field.fill("0.45")
        field.press("Enter")
        wait("world.scene.revision===3")
        swatch()
        assert page.evaluate("({...gpu})")==initial
        click('[data-edit="mat-copy"]')
        select(3)
        click('[data-edit="mat-paste"]')
        wait("world.scene.revision===4")
        swatch()
        maps(5)
        assert page.evaluate("({...gpu})")==initial
        select(4)
        click('[data-edit="mat-paste"]')
        wait("world.scene.revision===5")
        swatch()
        assert page.evaluate("({...gpu})")==initial
        click('[data-section="material"] [data-edit="remove"]')
        wait("world.scene.revision===6")
        assert page.evaluate("world.scene.nodes[3].components.animator.clip===0")
        print("PASS three mesh instances, one set of five GPU maps and no re-upload on scalar edits",flush=True)
        select(2)
        find("#mat-pattern").select_option("none")
        wait("world.scene.revision===7")
        click('[data-key="material"][data-prop="unlit"]')
        wait("world.scene.revision===8")
        texture=temp/"ink.png"
        texture.write_bytes(png())
        upload('[data-edit="mat-assign"][data-slot="albedo"]',texture)
        wait("world.scene.revision===9")
        swatch()
        maps(6)
        wait("!document.querySelector('#map-warning').hidden")
        info=page.evaluate("Kestrel.invoke('inspect')")
        albedo=info["nodes"][1]["components"]["material"]["maps"]["albedo"]
        assert albedo["encoded_bytes"]>20 and "data" not in albedo
        with page.expect_download() as job:click('[data-edit="mat-save"]')
        material=temp/"ink.material.json"
        job.value.save_as(material)
        saved=json.loads(material.read_text(encoding="utf8"))
        assert saved["material"]["maps"]["albedo"]["data"]==base64.b64encode(png()).decode()
        select(3)
        upload('[data-edit="mat-open"]',material)
        wait("world.scene.revision===10")
        maps(1)
        assert page.evaluate("gpu.remove>=5")
        click("#undo")
        wait("world.scene.revision===11")
        maps(6)
        click("#redo")
        wait("world.scene.revision===12")
        maps(1)
        with page.expect_download() as job:click("#export")
        game=temp/"material.html"
        job.value.save_as(game)
        other=browser.new_page()
        try:
            other.set_viewport_size({"width":900,"height":600})
            other.goto(game.as_uri())
            other.wait_for_function("window.Kestrel?.ready")
            other.evaluate("Kestrel.invoke('observe')")
            image=Image.open(io.BytesIO(capture(other,"material-export"))).convert("RGB")
            rgb=image.getpixel((450,300))
            assert rgb[0]>200 and rgb[1]<80 and rgb[2]>110,rgb
            assert other.evaluate("gl.getError()")==0
        finally:other.close()
        assert page.evaluate("gl.getError()")==0
        assert not errors,errors
        print("PASS custom map, redaction, file transfer, undo, GPU cleanup and exported color",rgb,flush=True)
    except Exception:
        capture(page,"materials-failed")
        print("Errors",errors[:3],page.evaluate("({revision:window.world?.scene?.revision,selected:window.world?.selected,gpu:window.gpu,maps:window.metric?.material_maps})"))
        raise
    finally:
        page.close()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("html",type=Path,nargs="?",default=ROOT/"dist/Kestrel-Studio.html")
    args=parser.parse_args()
    CAPTURES.mkdir(exist_ok=True,parents=True)
    with tempfile.TemporaryDirectory(dir=ROOT/".lab") as temp,sync_playwright() as p:
        with p.chromium.launch(headless=True,executable_path=p.chromium.executable_path,
                args=["--enable-unsafe-swiftshader","--use-angle=swiftshader","--mute-audio"]) as browser:
            check(browser,args.html.resolve(),Path(temp))


if __name__=="__main__":
    main()
