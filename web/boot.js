// The game and its dependencies are embedded. No fetch, server, or eval.
(() => {
  "use strict";
  const encoder = new TextEncoder(), decoder = new TextDecoder();
  const queue = [], listeners = new Set();
  let sequence=0;
  const status = document.getElementById("loading");
  const runtime = window.Kestrel = {
    ready: false,
    send(command) {
      if (queue.length >= 128) throw Error("Command queue full");
      const bytes = encoder.encode(JSON.stringify(command));
      if (bytes.length > 16777216) throw Error("Command exceeds 16 MiB");
      queue.push(bytes);
    },
    // Structured calls are available when the loaded game uses the scene player.
    request(type, fields={}, timeout=30000) {
      return new Promise((resolve,reject)=>{
        const request="browser."+(++sequence);
        const finish=(fn,value)=>{clearTimeout(timer);remove();fn(value);};
        const remove=runtime.listen(e=>{
          if(e.request!==request)return;
          if(e.type==="result")finish(resolve,e.value);
          if(e.type==="rejected")finish(reject,Error(e.message));
        });
        const timer=setTimeout(()=>finish(reject,Error("Player request timed out")),timeout);
        try {runtime.send({...fields,type,request});}
        catch(error){finish(reject,error);}
      });
    },
    invoke(name,args={}) {return runtime.request("invoke",{name,args});},
    listen(fn) { listeners.add(fn); return () => listeners.delete(fn); },
    emit(payload) {
      for (const fn of listeners) {
        try { fn(payload); } catch (err) { console.error("Kestrel listener", err); }
      }
    }
  };
  const fail = error => {
    console.error(error);
    status.hidden = false;
    status.textContent = "Kestrel could not run this project. " + (error.message || error);
  };
  const unpack = base64 => {
    const raw = atob(base64), bytes = new Uint8Array(raw.length);
    for (let i = 0; i < raw.length; ++i) bytes[i] = raw.charCodeAt(i);
    return bytes;
  };
  const env = importObject.env;
  env.now = () => performance.now() / 1000;
  env.kestrel_is_editor = () => Number(document.body.hasAttribute("data-studio"));
  env.kestrel_next = () => queue[0]?.length ?? 0;
  env.kestrel_read = (ptr, len) => {
    const bytes = queue[0];
    if (!bytes || len !== bytes.length) return 0;
    new Uint8Array(wasm_memory.buffer, ptr >>> 0, len).set(bytes);
    queue.shift();
    return len;
  };
  env.kestrel_emit = (ptr, len) => {
    const data = new Uint8Array(wasm_memory.buffer, ptr >>> 0, len);
    runtime.emit(JSON.parse(decoder.decode(data)));
  };
  // Rust games may opt into a real input field for mobile keyboards, IMEs
  // and clipboard access. Treat all game-provided strings as plain text.
  runtime.listen(e=>{
    if(e?.type!=="text_request" || typeof e.id!=="string" || document.getElementById("kestrel-text-dialog"))return;
    const dialog=document.createElement("dialog"),form=document.createElement("form");
    dialog.id="kestrel-text-dialog";
    const label=document.createElement("label"),input=document.createElement("input");
    const cancel=document.createElement("button"),submit=document.createElement("button");
    form.method="dialog";
    label.textContent=String(e.label||"Enter text").slice(0,128);
    input.value=String(e.initial||"").slice(0,2048);
    input.type="text";input.maxLength=2048;input.autocapitalize="off";
    input.autocomplete="off";input.spellcheck=false;input.autofocus=true;
    cancel.type="button";cancel.textContent="Cancel";cancel.onclick=()=>dialog.close();
    submit.type="submit";submit.value="ok";submit.textContent=String(e.submit||"OK").slice(0,32);
    label.append(input);form.append(label,cancel,submit);dialog.append(form);document.body.append(dialog);
    dialog.addEventListener("close",()=>{
      dialog.remove();canvas.focus({preventScroll:true});
      runtime.send({type:"text_result",id:e.id,value:dialog.returnValue==="ok"?input.value:null});
    },{once:true});
    dialog.showModal();input.focus();input.select();
  });
  const data = id => document.getElementById(id)?.textContent.trim();
  const initial = data("project");
  if(initial){
    const doc=JSON.parse(decoder.decode(unpack(initial))),studio=document.body.hasAttribute("data-studio");
    if(doc.game===1 && !studio){
      // A checkpoint is just an ordered list of keys, a chapter and bests.
      // Storage is optional. File viewers and private tabs may deny access.
      const title=doc.title,levelKeys=doc.levels.map(l=>l.key),keys=JSON.stringify(levelKeys);
      const key="kestrel.progress.1/"+JSON.stringify([title,levelKeys]);
      runtime.listen(e=>{
        if(e.type==="progress" && e.checkpoint.title===title &&
          JSON.stringify(e.checkpoint.keys)===keys){
          try{localStorage.setItem(key,JSON.stringify(e.checkpoint));}catch{}
        }
      });
      runtime.send({type:"load_game",game:doc,play:true});
      try{
        const value=localStorage.getItem(key);
        if(value && value.length<=16384){
          const checkpoint=JSON.parse(value);
          runtime.request("restore_checkpoint",{checkpoint}).catch(()=>{});
        }
      }catch{}
    }else{
      if(doc.game===1)runtime.initialGame=doc;
      runtime.send({type:"load",scene:runtime.initialGame?.levels?.[0]?.scene??doc,play:!studio});
    }
  }
  const fps=Number(new URLSearchParams(location.search).get("fps"));
  if (Number.isInteger(fps) && fps>=10 && fps<=360)runtime.send({type:"frame_limit",fps});
  if (navigator.maxTouchPoints>0 || window.matchMedia?.("(pointer: coarse)").matches)
    runtime.send({type:"touch_controls",enabled:true});
  canvas.style.touchAction="none";
  // Pointer lock requires a trusted mouse gesture. Keep drag and touch look
  // available in file viewers or frames that prohibit pointer lock.
  let lookEnabled=false;
  const releaseCursor=()=>{
    if (document.pointerLockElement===canvas) document.exitPointerLock?.();
  };
  runtime.listen(e=>{
    if(e.type==="mouse_look"){
      lookEnabled=e.enabled;
      if(!lookEnabled)releaseCursor();
    }else if(e.type==="release_cursor")releaseCursor();
  });
  document.addEventListener("pointerlockchange",()=>{
    const locked=document.pointerLockElement===canvas;
    if(locked&&!lookEnabled){releaseCursor();return;}
    runtime.send({type:"cursor_lock",enabled:locked});
  });
  window.addEventListener("blur",releaseCursor);
  canvas.addEventListener("contextmenu", e => e.preventDefault());
  canvas.addEventListener("pointerdown", e => {
    canvas.focus({preventScroll:true});
    if(lookEnabled && e.pointerType==="mouse" && e.button===0 && !document.pointerLockElement && canvas.requestPointerLock){
      try { canvas.requestPointerLock()?.catch(()=>{}); } catch {}
      return;
    }
    try { canvas.setPointerCapture(e.pointerId); } catch {}
  });
  canvas.addEventListener("webglcontextlost", e => {
    e.preventDefault();
    fail(Error("Graphics context lost. Reload to restore it."));
  });
  async function start() {
    if (!canvas.getContext("webgl", {alpha:false, antialias:true, powerPreference:"high-performance"})) {
      throw Error("WebGL is unavailable. Enable hardware acceleration and reload.");
    }
    register_plugins(plugins);
    const mod = await WebAssembly.compile(unpack(data("binary")));
    for (const e of WebAssembly.Module.imports(mod)) {
      if (!(e.name in (importObject[e.module] ?? {}))) throw Error("Missing WebAssembly binding " + e.name);
    }
    const instance = await WebAssembly.instantiate(mod, importObject);
    wasm_exports = instance.exports;
    wasm_memory = wasm_exports.memory;
    if (version !== wasm_exports.crate_version()) throw Error("Mismatched graphics bridge");
    init_plugins(plugins.filter(p => wasm_exports[p.name + "_crate_version"]));
    wasm_exports.main();
    new ResizeObserver(() => {
      if (canvas.clientWidth > 0 && canvas.clientHeight > 0) resize(canvas, wasm_exports.resize);
    }).observe(canvas);
    canvas.addEventListener("blur", () => wasm_exports.focus(0));
    canvas.addEventListener("focus", () => wasm_exports.focus(1));
    runtime.ready = true;
    runtime.emit({type:"ready"});
    status.hidden = true;
  }
  start().catch(fail);
})();
