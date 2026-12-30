"""Exercise real WebGL mesh streaming with a two-joint animated glTF."""
import argparse
import base64
import json
from pathlib import Path

from playwright.sync_api import sync_playwright
from check_web import browser_timeout, CAPTURES, ROOT, capture
from check_studio import glb_triangle


def scene():
    return {"version":1,"name":"Skin validation","nodes":[
        {"id":1,"name":"World","components":{"world":{"sky":"#132036","horizon":"#334460","mode":"3d",
          "distance":4,"yaw":0,"pitch":0,"shadows":False}}},
        {"id":2,"name":"Flag","components":{"asset":{"format":"glb","data":base64.b64encode(glb_triangle(True)).decode()},
                                          "animator":{"clip":0,"speed":1.5}}}
    ]}


def run(browser, path):
    page=browser.new_page(viewport={"width":1024,"height":640},device_scale_factor=1)
    errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    page.on("console",lambda m:errors.append(m.text) if m.type=="error" else None)
    page.set_default_timeout(browser_timeout(18000))
    page.context.set_offline(True)
    doc=scene()
    (CAPTURES/"two-joints.kestrel.json").write_text(json.dumps(doc),encoding="utf-8")
    try:
        page.goto(path.as_uri())
        page.wait_for_function("window.Kestrel?.ready && window.gl")
        page.evaluate("""async scene=>{
          Kestrel.listen(e=>{if(e.type==='error')window.failReason=e.message;});
          await Kestrel.request('load',{scene,play:true});
          for(let i=0;i<6;i++)await new Promise(requestAnimationFrame);
          const log=window.uploads={creates:0,deletes:0,updates:0,lo:Infinity,hi:-Infinity,frames:0};
          const create=gl.createBuffer.bind(gl),del=gl.deleteBuffer.bind(gl),sub=gl.bufferSubData.bind(gl);
          gl.createBuffer=(...a)=>{log.creates++;return create(...a);};
          gl.deleteBuffer=(...a)=>{log.deletes++;return del(...a);};
          gl.bufferSubData=(target,offset,bytes,...rest)=>{
            if(target===gl.ARRAY_BUFFER && bytes.byteLength===3*16*4){
              const vertices=new Float32Array(bytes.buffer,bytes.byteOffset,48);
              if(Math.abs(vertices[0]+0.8)<0.0001 && Math.abs(vertices[16]-0.8)<0.0001){
                const tip=vertices[33];
                log.lo=Math.min(log.lo,tip);log.hi=Math.max(log.hi,tip);log.updates++;
              }
            }
            return sub(target,offset,bytes,...rest);
          };
          for(let i=0;i<32;i++){
            await new Promise(requestAnimationFrame);
            log.frames++;
          }
        }""",doc)
        report=page.evaluate("({...window.uploads, error:window.failReason, glError:gl.getError()})")
        capture(page,"studio-skin")
        assert not errors and not report.get("error") and report["glError"]==0, (errors,report)
        assert report["creates"]==report["deletes"]==0,report
        assert report["updates"]>=4 and report["hi"]-report["lo"]>0.04,report
        assert 0.999<=report["lo"]<=report["hi"]<=1.401,report
        print("PASS joint motion without GPU buffer churn",json.dumps(report),flush=True)
    finally:
        page.close()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("html",nargs="?",default="dist/Kestrel-Studio.html",type=Path)
    args=parser.parse_args()
    CAPTURES.mkdir(exist_ok=True,parents=True)
    with sync_playwright() as p:
        with p.chromium.launch(headless=True,executable_path=p.chromium.executable_path,
                               args=["--enable-unsafe-swiftshader","--use-angle=swiftshader","--mute-audio"]) as browser:
            run(browser,(ROOT/args.html).resolve())


if __name__=="__main__":
    main()
