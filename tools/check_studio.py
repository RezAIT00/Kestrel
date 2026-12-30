"""Drive the compiled Studio and a downloaded game. No web server is used."""
import argparse
import base64
import io
import os
import subprocess
import json
import re
import struct
import tempfile
import wave
from pathlib import Path

from PIL import Image
from playwright.sync_api import sync_playwright
from check_web import ROOT, CAPTURES, capture


def glb_triangle(skinned=False):
    """Small, valid binary glTF with one animated triangle and no dependencies."""
    positions = [-0.8, -0.6, 0, 0.8, -0.6, 0, 0, 1, 0]
    vertices = struct.pack("<17f", *positions, 0, 1, 0, 0, 0, 0, 0.4, 0)
    gltf = {
        "asset": {"version": "2.0"}, "buffers": [{"byteLength": len(vertices)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": start, "byteLength": size}
            for start, size in [(0, 36), (36, 8), (44, 24)]
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
             "min": [-0.8, -0.6, 0], "max": [0.8, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 2, "type": "SCALAR",
             "min": [0], "max": [1]},
            {"bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC3"}
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "nodes": [{"mesh": 0}], "scenes": [{"nodes": [0]}], "scene": 0,
        "animations": [{"name":name,"samplers": [{"input": 1, "output": 2, "interpolation":interp}],
                        "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]}
                       for name,interp in [("Lift","LINEAR"),("Hold <pose>","STEP")]],
    }
    if skinned:
        # Two static base vertices and one tip weighted to a translating joint.
        vertices += bytes([0,0,0,0, 0,0,0,0, 1,0,0,0])
        vertices += struct.pack("<12f", *([1,0,0,0]*3))
        gltf["buffers"][0]["byteLength"] = len(vertices)
        gltf["bufferViews"] += [
            {"buffer":0,"byteOffset":68,"byteLength":12},
            {"buffer":0,"byteOffset":80,"byteLength":48},
        ]
        gltf["accessors"] += [
            {"bufferView":3,"componentType":5121,"count":3,"type":"VEC4"},
            {"bufferView":4,"componentType":5126,"count":3,"type":"VEC4"},
        ]
        gltf["meshes"][0]["primitives"][0]["attributes"].update(JOINTS_0=3, WEIGHTS_0=4)
        gltf["nodes"] = [{"mesh":0,"skin":0},{"children":[2]},{}]
        gltf["skins"] = [{"joints":[1,2],"skeleton":1}]
        gltf["scenes"][0]["nodes"] = [0,1]
        for animation in gltf["animations"]:
            animation["channels"][0]["target"]["node"]=2
    description = json.dumps(gltf).encode()
    description += b" " * (-len(description) % 4)
    return (struct.pack("<4sII", b"glTF", 2, 28 + len(description) + len(vertices))
            + struct.pack("<I4s", len(description), b"JSON") + description
            + struct.pack("<I4s", len(vertices), b"BIN\0") + vertices)


def exercise(browser, html, tmp, player=None):
    errors = []
    context = browser.new_context(viewport={"width": 1440, "height": 900},
                                  device_scale_factor=1, accept_downloads=True)
    context.set_offline(True)
    context.add_init_script("""
        window.mixedPeak=0;
        const start=AudioBufferSourceNode.prototype.start;
        AudioBufferSourceNode.prototype.start=function(...args){
            if(this.buffer) {
                const samples=this.buffer.getChannelData(0);
                for(const v of samples) window.mixedPeak=Math.max(window.mixedPeak,Math.abs(v));
            }
            return start.apply(this,args);
        };
    """)

    def new_page():
        p = context.new_page()
        p.set_default_timeout(60000)
        p.on("pageerror", lambda err: errors.append(str(err)))
        p.on("console", lambda msg: errors.append(msg.text[:500]) if (
            msg.type == "error" or "panicked" in msg.text or "WebGL: INVALID" in msg.text) else None)
        p.on("dialog", lambda d: d.accept())
        p.on("request", lambda r: errors.append("Network request "+r.url) if r.url.startswith("http") else None)
        return p

    page = new_page()
    find = page.locator
    click = page.click
    wait = page.wait_for_function
    try:
        page.goto(html.as_uri())
        wait("window.Kestrel?.ready && document.querySelectorAll('#tiles .tile').length >= 20")
        page.evaluate("""() => {
          Kestrel.listen(e => {
            if(e.type === 'state') window.world = e;
            if(e.type === 'metrics') window.lastMetric = e;
            if(e.type === 'select') window.world.selected = e.id;
          });
          Kestrel.send({type:'state'});
        }""")
        wait("window.world && window.lastMetric && document.querySelector('#node-name')")
        assert not errors, errors
        wait("lastMetric.retained>0 && lastMetric.render_fps<lastMetric.fps && lastMetric.presentations>0")
        rendered = page.evaluate("lastMetric.presentations")
        capture(page, "studio-desktop")
        assert find("#node-name").input_value() == "North Light"
        assert page.evaluate("world.scene.nodes.length") >= 50
        assert page.evaluate("""[...document.querySelectorAll('.tile canvas')].every(c=>{
           const v=c.getContext('2d').getImageData(0,0,c.width,c.height).data;
           return v.some((b,i)=>i%4===3&&b>50);
        })""")
        print("PASS Studio loaded, every 3D thumbnail contains geometry", flush=True)
        click("[data-action=node-menu]")
        with page.expect_download() as subtree:
            find("#menu").get_by_text("Save prefab", exact=False).click()
        prefab = tmp/"north.prefab.json"
        subtree.value.save_as(prefab)
        saved_nodes = json.loads(prefab.read_text(encoding="utf-8"))["nodes"]
        assert len(saved_nodes) == 2 and saved_nodes[1]["parent"] == saved_nodes[0]["id"]
        click("#ai-button")
        click("#test-scene")
        wait("document.querySelector('#test-result').innerText.includes('Passed')")
        assert "5 / 5" in find("#test-result").inner_text()
        with page.expect_download() as plan:
            click("#save-replay")
        tape = tmp/"plan.replay.json"
        plan.value.save_as(tape)
        assert json.loads(tape.read_text())["expect"]["complete"]
        click("#train-policy")
        wait("document.querySelector('#test-result').innerText.includes('Policy passed')")
        assert "training agreement" in find("#test-result").inner_text()
        with page.expect_download() as model_file:
            click("#save-policy")
        model=tmp/"beacon.policy.json"
        model_file.value.save_as(model)
        controller=json.loads(model.read_text())
        assert len(controller["rules"])>1 and len(controller["actions"])>1
        assert "tick" not in controller and "replay" not in controller
        click("#challenge-policy")
        wait("document.querySelector('#test-result').innerText.includes('4 / 4 shifted starts')")
        assert page.evaluate("world.scene.revision===0 && world.mode==='edit'")
        capture(page, "studio-policies")
        find("#open-policy").set_input_files(model)
        wait("document.querySelector('#test-result').innerText.includes('Policy passed')")
        click("#play-policy")
        wait("world.mode==='play' && lastMetric.policy")
        wait(f"lastMetric.presentations>{rendered} && lastMetric.retained===0")
        wait("lastMetric.observation.complete",timeout=120000)
        click("#stop")
        wait("world.mode==='edit' && lastMetric.observation.tick===0")
        print("PASS browser policy training, stress trials, model export, reload and live control",flush=True)
        if player:
            startup=None
            if os.name=="nt":
                startup=subprocess.STARTUPINFO()
                startup.dwFlags|=subprocess.STARTF_USESHOWWINDOW
                startup.wShowWindow=subprocess.SW_HIDE
            process=subprocess.run([player,"beacon","--policy",model,"--bench","500"],
                startupinfo=startup,capture_output=True,text=True,timeout=90,check=True)
            measured=json.loads(process.stdout)
            assert measured["complete"] and not measured["errors"], measured
            print("PASS browser-trained policy completed Beacon Bay on native player",flush=True)
        click("#replays")
        find("#menu").get_by_text("Record from start").click()
        wait("world.recording && world.mode==='play'")
        page.keyboard.down("d")
        wait("lastMetric.observation.tick>=12")
        page.keyboard.up("d")
        click("#replays")
        find("#menu").get_by_text("Finish recording").click()
        wait("!world.recording && document.querySelector('#test-result').innerText.includes('Passed · replay')")
        click("#watch-replay")
        wait("world.mode==='pause' && !world.replaying")
        wait("document.querySelector('#messages').innerText.includes('Replay passed')")
        click("#stop")
        wait("world.mode==='edit'")
        find("#open-replay").set_input_files(tape)
        wait("document.querySelector('#test-result').innerText.includes('5 / 5')")
        print("PASS record, watch, save and regression-test input tapes", flush=True)
        click("[data-action=patch]")
        find("#modal-actions").get_by_text("Preview").click()
        wait("document.querySelector('#preview-info').innerText.includes('Validated')")
        assert page.evaluate("world.scene.revision") == 0
        find("#modal-actions").get_by_text("Apply").click()
        wait("world.scene.revision===1")
        assert abs(float(find('[aria-label="Position X"]').input_value()) + 2.1) < 0.001
        click("#undo")
        wait("world.scene.revision===2")
        assert abs(float(find('[aria-label="Position X"]').input_value()) + 2.6) < 0.001
        click("#redo")
        wait("world.scene.revision===3")
        click("#undo")
        wait("world.scene.revision===4")
        click("[data-action=patch]")
        find("#proposal").fill('{"base_revision":0,"ops":[]}')
        find("#modal-actions").get_by_text("Preview").click()
        find("#modal-error").wait_for()
        assert page.evaluate("world.scene.revision") == 4
        click("[data-action=close]")
        print("PASS isolated AI test, preview, patch, undo/redo, stale revision", flush=True)
        click("#autoplay")
        wait("world.mode==='play' && lastMetric.autoplay && lastMetric.observation.tick>5")
        click("#pause")
        wait("world.mode==='pause'")
        click("#step")
        click("#stop")
        wait("world.mode==='edit' && lastMetric.observation.tick===0")
        click("#tabs [data-tab=assets]")
        click("[data-shape=windmill]")
        wait("document.querySelector('#node-name').value==='Windmill'")
        initial_id = page.evaluate("world.selected")
        assert initial_id > 20
        find("#node-name").fill("Turbine & <tower>")
        find("#node-name").press("Enter")
        wait("world.scene.nodes.some(n=>n.name==='Turbine & <tower>')")
        find('[aria-label="Position X"]').fill("2.7")
        find('[aria-label="Position X"]').press("Enter")
        wait("world.scene.nodes.some(n=>n.id===world.selected&&n.translation[0]>2.69)")
        click("#add-component")
        find("#menu").get_by_text("Motion", exact=True).click()
        wait("!!world.scene.nodes.find(n=>n.id===world.selected).components.motion")
        click("#add-component")
        find("#menu").get_by_text("Particle emitter", exact=True).click()
        wait("lastMetric.particles>0")
        preset = find('select[data-key="particles"][data-prop="preset"]')
        assert preset.locator("option").count() == 6
        preset.select_option("snow")
        wait("world.scene.nodes.find(n=>n.id===world.selected).components.particles?.preset==='snow' && lastMetric.particles>200")
        assert find('input[data-key="particles"][data-prop="rate"]').input_value() == "96"
        click("#play")
        wait("world.mode==='play' && lastMetric.observation.tick>2 && lastMetric.particles>200")
        click("#pause")
        wait("world.mode==='pause'")
        page.wait_for_timeout(600)
        fx_count = page.evaluate("lastMetric.particles")
        page.wait_for_timeout(600)
        assert page.evaluate("lastMetric.particles") == fx_count
        click("#stop")
        wait("world.mode==='edit'")
        click("#undo")
        wait("!world.scene.nodes.find(n=>n.id===world.selected).components.particles.preset")
        click("#undo")
        wait("!world.scene.nodes.find(n=>n.id===world.selected).components.particles && lastMetric.particles===0")
        assert page.evaluate("gl.getError()")==0
        print("PASS live particle presets, pause, reset, undo and WebGL stream",flush=True)
        click("[data-action=duplicate]")
        wait("document.querySelector('#node-name').value.includes('copy')")
        click("[data-action=delete]")
        wait("!world.selected")
        click('.node[data-id="3"] .node-name')
        wait("world.selected===3")
        print("PASS play/pause/step/stop, model library, inspector and component changes", flush=True)
        # Select and translate the lighthouse directly via Rust picking and gizmos.
        click('.node[data-id="1"] .node-name')
        wait("world.selected===1")
        rect = find("#glcanvas").bounding_box()
        x = rect["x"] + rect["width"]*.5 - rect["height"]*.103
        y = rect["y"] + rect["height"]*.33
        page.mouse.click(x, y)
        wait("world.selected===3")
        before = page.evaluate("world.scene.revision")
        page.mouse.move(x, y)
        page.mouse.down()
        page.mouse.move(x+45, y+12, steps=7)
        page.mouse.up()
        wait(f"world.scene.revision>{before}")
        click("#undo")
        wait(f"world.scene.revision>{before+1}")
        print("PASS viewport hit testing and transform drag", flush=True)
        click('.node[data-id="9"] .node-name')
        wait("world.selected===9")
        click("#tabs [data-tab=timeline]")
        wait("document.querySelectorAll('.keydot').length===3")
        click("#next-key")
        wait("""Math.abs(+document.querySelector('[aria-label="Position Y"]').value+.48)<.001""")
        find("#frame-index").fill("30")
        find("#frame-index").press("Tab")
        wait("document.querySelector('#frame-index').value==='30'")
        click("#record-key")
        wait("document.querySelectorAll('.keydot').length===4")
        find('[aria-label="Position Y"]').fill("-0.25")
        find('[aria-label="Position Y"]').press("Enter")
        wait("world.scene.nodes.find(n=>n.id===9).components.animation.keys[1].translation[1]===-.25")
        capture(page, "studio-timeline")
        click("#delete-key")
        wait("document.querySelectorAll('.keydot').length===3")
        click("#tabs [data-tab=assets]")
        assert page.evaluate("lastMetric.observation.tick") == 0
        print("PASS timeline seek, record, inspector key edit and delete",flush=True)
        click('.node[data-id="8"] .node-name')
        find("#script-source").wait_for()
        old = page.evaluate("world.scene.revision")
        assert "use kestrel::script::Context;" in find("#script-source").input_value()
        find("#script-source").fill("pub fn update(ctx: &mut Context) { ctx.missing(); }")
        click("[data-edit=script]")
        wait("document.querySelector('#modal').open && document.querySelector('#rust-code')")
        assert "Unbuilt draft" in find("#rust-output").inner_text()
        assert page.evaluate("world.scene.revision") == old
        find("#modal-actions").get_by_text("Close",exact=True).click()
        click("[data-edit=rust-reset]")
        click("[data-edit=rust-presets]")
        find("#menu").get_by_text("Spin",exact=True).click()
        wait(f"world.scene.revision>{old}")
        assert "ctx.turn" in find("#script-source").input_value()
        (tmp/"flag.glb").write_bytes(glb_triangle())
        find("#import-file").set_input_files(tmp/"flag.glb")
        wait("document.querySelector('#node-name').value==='flag'")
        assert page.evaluate("world.scene.nodes.find(n=>n.id===world.selected).components.asset.format") == "glb"
        click('[data-edit="animator"]')
        wait("!!world.scene.nodes.find(n=>n.id===world.selected).components.animator")
        choices=find('select[data-key="animator"][data-prop="blend_clip"]')
        assert choices.locator("option").count()==3
        assert "Hold <pose>" in choices.inner_text()
        choices.select_option("1")
        wait("world.scene.nodes.find(n=>n.id===world.selected).components.animator.blend_clip===1")
        factor=find('input[data-key="animator"][data-prop="blend"]')
        factor.fill("0.35")
        factor.press("Enter")
        wait("world.scene.nodes.find(n=>n.id===world.selected).components.animator.blend===0.35")
        click('[data-section="animator"] [data-tab="timeline"]')
        wait("!document.querySelector('#preview-clip').disabled && document.querySelector('#clip-length').value==='60'")
        click("#preview-clip")
        wait("Number(document.querySelector('#frame-index').value)>1")
        click("#preview-clip")
        click("#tabs [data-tab=assets]")
        trial = page.evaluate("""async()=>{
            const patch={base_revision:world.scene.revision,ops:[
                {op:'set_component',id:world.selected,key:'animator',value:{clip:2}}]};
            try {await Kestrel.invoke("apply",{patch});return "accepted";}
            catch(error){return error.message;}
        }""")
        assert "out of range" in trial, trial
        print("PASS glTF clip metadata, blend, scrub and invalid index rejection",flush=True)
        (tmp/"tri.obj").write_text("v -1 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")
        find("#import-file").set_input_files(tmp/"tri.obj")
        wait("document.querySelector('#node-name').value==='tri'")
        assert not errors, errors
        print("PASS Rust draft protection, module swap, animated GLB and OBJ import", flush=True)
        # A single PCM impulse followed by silence, no external audio files.
        clip=tmp/"knock.wav"
        with wave.open(str(clip),"wb") as output:
            output.setparams((1,2,24000,0,"NONE","not compressed"))
            output.writeframes(struct.pack("<4h",16000,-9000,4000,-500)+bytes(24000))
        find("#import-file").set_input_files(clip)
        wait("document.querySelector('#node-name').value==='knock'")
        assert not page.evaluate("world.sound")
        redacted=page.evaluate("async()=> (await Kestrel.invoke('inspect')).nodes.find(n=>n.name==='knock').components.audio")
        assert "data" not in redacted and redacted["encoded_bytes"] > 32000
        find('select[data-key="audio"][data-prop="trigger"]').select_option("loop")
        wait("world.scene.nodes.find(n=>n.name==='knock').components.audio.trigger==='loop'")
        click('[data-edit="listen"]')
        wait("world.sound && window.mixedPeak > 0.1")
        click("#play")
        wait("world.mode==='play' && lastMetric.voices>0")
        click("#stop")
        wait("world.mode==='edit' && lastMetric.voices===0")
        click('[data-toggle="sound"]')
        wait("!world.sound")
        print("PASS WAV import, redacted inspection, Web Audio PCM output and playback lifecycle",flush=True)
        with page.expect_download() as download:
            click("#save")
        target = tmp/"saved.kestrel.json"
        download.value.save_as(target)
        scene = json.loads(target.read_text(encoding="utf-8"))
        track=next(n["components"]["audio"] for n in scene["nodes"] if n["name"]=="knock")
        assert base64.b64decode(track["data"])==clip.read_bytes()
        assert "Turbine & <tower>" in [n["name"] for n in scene["nodes"]]
        with page.expect_download() as download:
            click("#export")
        game = tmp/"from-studio.html"
        download.value.save_as(game)
        run = new_page()
        run.goto(game.as_uri())
        run.wait_for_function("window.Kestrel?.ready")
        run.evaluate("""() => {
            window.events=[];
            Kestrel.listen(e=>events.push(e));
            Kestrel.send({type:'invoke',name:'inspect',args:{},request:17});
        }""")
        run.wait_for_function("events.some(e=>e.request===17)")
        result = run.evaluate("events.find(e=>e.request===17).value")
        assert result["revision"] == scene["revision"] and len(result["nodes"]) == len(scene["nodes"])
        assert not run.locator("#workspace").count()
        assert "THIRD-PARTY NOTICES" in run.locator("#third-party").text_content()
        assert run.evaluate("gl.getError()") == 0
        capture(run, "studio-export")
        run.close()
        print("PASS offline exported game round-trip", flush=True)
        click("#project-menu")
        find("#menu").get_by_text("Starwake").click()
        wait("world.two && world.scene.name==='Starwake'")
        wait("lastMetric.post_passes===4")
        for width, height in [(1260, 750), (1440, 900)]:
            page.set_viewport_size({"width": width, "height": height})
            click("[data-action=display]")
            find("#menu").get_by_text("Post-processing", exact=True).click()
            wait("lastMetric.post_passes===" + ("0" if width == 1260 else "4"))
            assert page.evaluate("gl.getError()") == 0
        print("PASS bloom, bypass and framebuffer resize", flush=True)
        capture(page, "studio-2d")
        assert find("#tiles .tile").count() == 19
        badge=Image.new("RGBA", (16, 8))
        badge.putdata([(245,45,40,255) if x<8 else (24,236,85,255) for _ in range(8) for x in range(16)])
        badge.save(tmp/"badge.png")
        find("#import-file").set_input_files(tmp/"badge.png")
        wait("document.querySelector('#node-name').value==='badge'")
        assert page.evaluate("world.scene.nodes.find(n=>n.id===world.selected).scale[0]") == 2
        click('[data-edit="sheet"]')
        columns=find('input[data-key="sheet"][data-prop="columns"]')
        columns.fill("2")
        columns.press("Enter")
        wait("world.scene.nodes.find(n=>n.id===world.selected).components.sheet.columns===2")
        click('[data-edit="aspect"]')
        wait("world.scene.nodes.find(n=>n.id===world.selected).scale[0]===1")
        click('[data-section="sheet"] [data-tab="timeline"]')
        wait("document.querySelector('#clip-length').value==='12'")
        def center_pixel():
            page.evaluate("()=>new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done())) )")
            img=Image.open(io.BytesIO(find("#glcanvas").screenshot()))
            return img.getpixel((img.width//2+8,img.height//2+8))
        first=center_pixel()
        find("#frame-index").fill("8")
        find("#frame-index").press("Tab")
        second=center_pixel()
        assert first[0]>first[1] and second[1]>second[0],(first,second)
        click("#tabs [data-tab=assets]")
        print("PASS sprite-sheet aspect and sampled pixels on two different frames",flush=True)
        click("#ai-button")
        click("#test-scene")
        wait("document.querySelector('#test-result').innerText.includes('Passed')")
        assert "7 / 7" in find("#test-result").inner_text()
        find("#open-file").set_input_files(target)
        find("#modal-actions").get_by_text("Discard").click()
        wait("world.scene.name==='Beacon Bay' && !world.two")
        assert page.evaluate("world.scene.revision") == scene["revision"]
        click("#tabs [data-tab=assets]")
        print("PASS 2D test, PNG import and reopening saved scene", flush=True)
        click("#project-menu")
        find("#menu").get_by_text("Impact Yard").click()
        wait("world.scene.name==='Impact Yard'")
        click('[data-tab="profiler"]')
        stats = page.evaluate("""async () => {
            const k=window.Kestrel;
            await k.request("mode",{name:"pause"});
            const s=await k.invoke("observe");
            return (await k.invoke("step",{base_revision:s.revision,tick:s.tick,ticks:480})).physics;
        }""")
        assert stats["bodies"] == 17 and stats["contacts"] and stats["sleeping"] > 0, stats
        wait("lastMetric.observation.physics.sleeping>0 && document.querySelector('#numbers').innerText.includes('Bodies / asleep')")
        capture(page,"studio-islands")
        click("#stop")
        wait("world.mode==='edit' && lastMetric.observation.tick===0 && lastMetric.observation.physics.sleeping===0")
        print("PASS fixed-step 3D contacts, sleeping and profiler reset",flush=True)
        click("#project-menu")
        find("#menu").get_by_text("Relay Run").click()
        wait("world.scene.name==='Relay Run'")
        click('.node[data-id="1"] .node-name')
        field=find('[data-key="objective"][data-prop="limit_ticks"]')
        field.fill("120")
        field.press("Enter")
        wait("world.scene.revision===1")
        click("#ai-button")
        click("#test-scene")
        wait("document.querySelector('#test-result').innerText.includes('Check failed')")
        assert 'Level failed' in find("#test-result").inner_text()
        click("#undo")
        wait("world.scene.revision===2")
        click("#test-scene")
        wait("document.querySelector('#test-result').innerText.includes('Passed')")
        assert 'Channels 1, 2, 3' in find("#test-result").inner_text()
        capture(page, "studio-relay")
        click("#tabs [data-tab=assets]")
        find("#find-node").fill("Energy lock 1")
        click('.node[data-id="52"] .node-name')
        assert not find('[data-key="receiver"][data-prop="show_when_on"]').is_checked()
        assert find('[data-edit="block-shape"]').inner_text()=="Use circle"
        find("#find-node").fill("Relay 1")
        click('.node[data-id="51"] .node-name')
        assert find('[data-key="trigger"][data-prop="mode"]').input_value()=="latch"
        find("#find-node").fill("HUD")
        click('.node[data-id="3"] .node-name')
        field=find('textarea[data-key="label"]')
        field.fill("CHANNELS {active}")
        field.blur()
        wait("world.scene.revision===3")
        assert page.evaluate("world.scene.nodes.find(n=>n.id===3).components.label.text")=="CHANNELS {active}"
        print("PASS timer failure, undo, planned exit, trigger, barrier and label authoring", flush=True)
        click("#project-menu")
        find("#menu").get_by_text("Mosslight").click()
        find("#modal-actions").get_by_text("Discard").click()
        wait("world.scene.name==='Mosslight'")
        click('.node[data-id="2"] .node-name')
        click('[data-action="paint"]')
        wait("world.brush?.mode==='paint'")
        click('.swatch-tile[data-code="w"]')
        wait("world.brush.tile==='w'")
        rect=find("#glcanvas").bounding_box()
        x,y=rect["x"]+rect["width"]/2,rect["y"]+rect["height"]/2
        unit=min(rect["width"]/26,rect["height"]/16.2)
        page.mouse.move(x-8*unit,y-1*unit)
        page.mouse.down()
        page.mouse.move(x-7*unit,y-1*unit,steps=4)
        page.mouse.up()
        wait("world.scene.revision===1")
        assert page.evaluate("world.scene.nodes[1].components.tiles.rows[6].slice(4,6)")=="ww"
        capture(page,"studio-tiles")
        click("#undo")
        wait("world.scene.revision===2")
        assert page.evaluate("world.scene.nodes[1].components.tiles.rows[6].slice(4,6)")!="ww"
        click("[data-brush=off]")
        wait("!world.brush")
        print("PASS tile painting and grouped undo",flush=True)
        click("#project-menu")
        find("#menu").get_by_text("Ridgeline").click()
        find("#modal-actions").get_by_text("Discard").click()
        wait("world.scene.name==='Ridgeline'")
        click('.node[data-id="2"] .node-name')
        click('[data-action="sculpt"]')
        wait("world.sculpt?.tool==='raise'")
        count=page.evaluate("world.scene.nodes[1].components.terrain.edits.length")
        rect=find("#glcanvas").bounding_box()
        x,y=rect["x"]+rect["width"]*.28,rect["y"]+rect["height"]*.52
        page.mouse.move(x,y)
        page.mouse.down()
        page.mouse.move(x+92,y+40,steps=5)
        page.mouse.up()
        wait("world.scene.revision===1")
        assert page.evaluate("world.scene.nodes[1].components.terrain.edits.length") > count
        capture(page,"studio-terrain")
        click("#undo")
        wait("world.scene.revision===2")
        assert page.evaluate("world.scene.nodes[1].components.terrain.edits.length") == count
        find("#sculpt-tool").select_option("smooth")
        wait("world.sculpt?.tool==='smooth'")
        page.mouse.move(x,y)
        page.mouse.down()
        page.mouse.move(x+82,y+13,steps=4)
        page.keyboard.press("Escape")
        page.mouse.up()
        wait("!world.sculpt")
        assert page.evaluate("world.scene.revision===2")
        print("PASS live terrain brush, undo and Escape cancellation",flush=True)
        before = page.evaluate("world.scene.nodes.length")
        find("#load-prefab").set_input_files(prefab)
        click(".tile[data-prefab]")
        wait("world.scene.revision===3")
        assert page.evaluate("world.scene.nodes.length") == before+2
        assert page.evaluate("world.scene.nodes.some(n=>n.parent===world.selected&&n.name==='Lantern')")
        click("#undo")
        wait("world.scene.revision===4")
        assert page.evaluate("world.scene.nodes.length") == before
        print("PASS prefab across scenes, remapped child and grouped undo",flush=True)
        find("#open-file").set_input_files(target)
        find("#modal-actions").get_by_text("Discard").click()
        wait("world.scene.name==='Beacon Bay' && !world.two")
        for w,h in [(1120,700),(390,844),(812,375)]:
            page.set_viewport_size({"width":w,"height":h})
            wait("gl.canvas.width === gl.canvas.clientWidth && gl.canvas.height === gl.canvas.clientHeight")
            capture(page,f"studio-{w}")
            assert page.evaluate("gl.canvas.width>250&&gl.canvas.height>120")
            assert page.evaluate("document.body.scrollWidth<=innerWidth")
        page.set_viewport_size({"width":390,"height":844})
        click(".show-right")
        find("#properties").wait_for()
        click("#glcanvas", position={"x":32,"y":320}, force=True)
        click(".show-left")
        find("#find-node").wait_for()
        assert page.evaluate("gl.getError()")==0
        assert not errors,errors
        print("PASS responsive layouts, both mobile drawers, zero WebGL errors", flush=True)
        # Emulate the --studio packer embedding an initial document. Loading
        # that first document must never publish the fallback as a dirty edit.
        data = base64.b64encode((ROOT/"samples/starwake.kestrel.json").read_bytes()).decode()
        initial = tmp/"initial.html"
        initial.write_text(re.sub(r'(<script [^>]*id="project">)[^<]*(</script>)',
                                   lambda m: m[1]+data+m[2],html.read_text(encoding="utf-8"),count=1),encoding="utf-8")
        preview=new_page()
        preview.goto(initial.as_uri())
        preview.wait_for_function("document.querySelector('#scene-name').textContent==='Starwake'")
        assert not preview.locator("#scene-name.dirty").count()
        assert not errors, errors
        preview.close()
        print("PASS packaged initial Studio scene has no spurious edit",flush=True)
    except Exception:
        capture(page,"studio-failure")
        print("Current message",find("#message").text_content(),"Browser errors",errors,flush=True)
        raise
    finally:
        context.close()


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file",nargs="?",default="dist/Kestrel-Studio.html")
    parser.add_argument("--player",type=Path,help="Also test the downloaded policy in a native player")
    args=parser.parse_args()
    CAPTURES.mkdir(exist_ok=True,parents=True)
    with tempfile.TemporaryDirectory() as folder, sync_playwright() as p:
        with p.chromium.launch(headless=True, executable_path=p.chromium.executable_path,
                args=["--enable-unsafe-swiftshader","--use-angle=swiftshader","--mute-audio","--disable-background-networking","--renderer-process-limit=1"]) as chrome:
            exercise(chrome,(ROOT/args.file).resolve(),Path(folder),args.player.resolve() if args.player else None)
