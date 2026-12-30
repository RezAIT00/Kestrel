// The editor can import already compiled modules offline. A linked directory
// is an explicit opt-in to sending trusted Rust source to the local toolchain.
let rustFolder=null,activeRustBuild=null,rustFileTarget=null;
const cleanRust=source=>source.replace(/^\uFEFF/,"").replace(/\r\n/g,"\n");
const rustSource=n=>drafts.get(n.id)??n.components.script.source;
const rustName=n=>filename(n.name||"behavior")+"-"+n.id+".rs";
// Piggyback on Studio's normal metrics stream. Never execute extra simulation
// ticks or poll a module from JavaScript while the inspector is open.
let rustMonitorOpen=false;
function updateRustMonitor(m){
  const panel=$("rust-monitor"),debug=m?.script;
  if(!panel?.open||!debug||debug.id!==current()?.id)return;
  const status=$("rust-runtime");
  const label=debug.last_tick===null?"Waiting for first update":"Last update · tick "+debug.last_tick;
  status.textContent=debug.fault?label+" · "+debug.fault:label;
  status.classList.toggle("bad",!!debug.fault);
  const fuel=$("rust-fuel");
  fuel.max=debug.fuel_budget;fuel.value=debug.fuel_used??0;
  $("rust-cost").textContent=debug.fuel_used===null?"No fuel used":
    debug.fuel_used.toLocaleString()+" / "+debug.fuel_budget.toLocaleString()+" fuel";
  const grid=$("rust-slots");
  if(grid.childElementCount!==debug.state.length){
    grid.replaceChildren(...debug.state.map((_,i)=>{
      const slot=document.createElement("span"),index=document.createElement("small");
      index.textContent=i;slot.append(index,document.createElement("b"));
      return slot;
    }));
  }
  debug.state.forEach((value,i)=>{
    const slot=grid.children[i],item=slot.lastChild;
    const display=String(Number(value.toPrecision(5)));
    if(item.textContent!==display){
      item.textContent=display;
      slot.classList.toggle("active",value!==0);
    }
    slot.title="ctx.state["+i+"] = "+value;
  });
}
$("properties").addEventListener("toggle",e=>{
  if(e.target.id!=="rust-monitor"||!e.target.isConnected)return;
  rustMonitorOpen=e.target.open;
  if(rustMonitorOpen)updateRustMonitor(metric);
},true);
function rustFields(n,c){
  const params=c.params??defaults.script.params;
  return `<div class="rust-header"><span>Rust 2024</span><small>${Math.ceil(c.wasm.length*.75/1024)} KiB · WebAssembly</small>
    <button data-edit="rust-open" title="Open Rust editor">${icon("expand")}</button></div>
    <textarea id="script-source" spellcheck="false" autocapitalize="off" aria-label="Rust source">${escapeText(rustSource(n))}</textarea>
    <div class="rust-actions"><button class="subtle" data-edit="script">${icon("bolt")}Build &amp; apply</button>
    <button data-edit="rust-presets">Presets ${icon("down")}</button></div>
    <div class="rust-actions"><button data-edit="rust-save">Save .rs</button>
    <button data-edit="rust-import">Import</button>
    <button data-edit="rust-reset" title="Discard unbuilt changes">Revert</button></div>
    <span id="rust-status" class="help" role="status"></span>
    <button data-edit="rust-open" class="rust-link">${rustFolder?"Compiler linked · "+escapeText(rustFolder.name):"Link compiler or build manually"}</button>
    <details id="rust-monitor" class="rust-params" ${rustMonitorOpen?"open":""}>
      <summary>Runtime state</summary>
      <p id="rust-runtime">Reading script…</p>
      <meter id="rust-fuel" min="0" max="65536" value="0" aria-label="Interpreter fuel used"></meter>
      <span id="rust-cost"></span>
      <div id="rust-slots" aria-label="Rust state slots"></div>
    </details>
    <details class="rust-params"><summary>Parameters · 8</summary><div>
    ${params.map((p,i)=>`<label>${i}<input type="number" step="any" value="${Number(p)}" data-key="script" data-prop="params" data-axis="${i}" aria-label="Rust parameter ${i}"></label>`).join("")}
    </div></details>`;
}
function rustStatus(text,error=false){
  if($("modal").open)$("rust-code")?.showDiagnostic?.(text,error);
  for(const id of ["rust-status","rust-output"]) {
    const el=$(id);
    if(el){el.textContent=text;el.classList.toggle("bad",error);}
  }
}
function editRust(n,text){
  if(cleanRust(text)===cleanRust(n.components.script.source))drafts.delete(n.id);
  else drafts.set(n.id,text);
  for(const id of ["rust-code","script-source"]){
    const area=$(id);
    if(area&&area.value!==text)area.value=text;
  }
  rustStatus(drafts.has(n.id)?"Draft · build to update the game":"Using compiled Rust");
}
function saveRust(n){
  download(rustSource(n),rustName(n),"text/plain;charset=utf-8");
}
function openRustFile(n){
  rustFileTarget={id:n.id,revision:state.scene.revision,name:state.scene.name};
  $("open-rust").click();
}
function validateRustTarget(target) {
  const n=current();
  if(loadingScene||target.id!==n?.id||state.scene.revision!==target.revision||
    state.scene.name!==target.name||!n.components.script)throw Error("Selection or scene changed. Reopen the Rust script");
  return n;
}
async function applyRust(target,compiled,expected=null,keepParams=true) {
  const n=validateRustTarget(target);
  if(expected!==null&&(cleanRust(rustSource(n))!==expected||cleanRust(compiled.source)!==expected))
    throw Error("The Rust source changed. Build the current draft before applying");
  if(keepParams&&n.components.script.params)compiled.params=n.components.script.params;
  await component(n.id,"script",compiled);
  drafts.delete(n.id);
  if(current()?.id===n.id)renderInspector();
  if($("modal").open&&$("rust-code"))$("modal").close();
  toast("Rust module applied");
}
async function readRustModule(file){
  if(!file.size||file.size>256*1024)throw Error("A Rust module must fit in 256 KiB");
  return invoke("script_info",{wasm:base64(new Uint8Array(await file.arrayBuffer()))});
}
$("open-rust").onchange=e=>attempt(async()=>{
  const file=e.target.files[0],target=rustFileTarget;e.target.value="";
  if(!file||!target)return;
  const n=validateRustTarget(target);
  if(file.name.toLowerCase().endsWith(".rs")){
    if(file.size>32771)throw Error("Rust source is limited to 32 KiB");
    const text=cleanRust(await file.text());
    validateRustTarget(target);
    if(drafts.has(n.id)&&rustSource(n)!==text)throw Error("Save or revert the current draft before importing another source");
    editRust(n,text);return;
  }
  const expected=drafts.has(n.id)?cleanRust(rustSource(n)):null;
  await applyRust(target,await readRustModule(file),expected);
});

async function directoryFile(dir,name,max){
  const file=await(await dir.getFileHandle(name)).getFile();
  if(file.size>max)throw Error("Unexpected compiler file size");
  return file;
}
async function linkRustCompiler(){
  if(!window.showDirectoryPicker)throw Error("Choose Save .rs and Import .wasm in this browser");
  const dir=await window.showDirectoryPicker({mode:"readwrite",id:"kestrel-rust"});
  let marker;
  try{marker=JSON.parse(await(await directoryFile(dir,"kestrel-compiler.json",1024)).text());}catch{}
  if(marker?.engine!=="kestrel"||marker?.rust_bridge!==1)throw Error("Start kestrel script studio in a dedicated folder and choose that folder");
  rustFolder=dir;
  const b=$("rust-connect");
  if(b)b.textContent="Unlink "+dir.name;
  rustStatus("Linked "+dir.name+". Build with Ctrl Enter.");
  renderInspector();
}
async function buildRust(n){
  if(!rustFolder)return rustEditor(n);
  if(activeRustBuild)throw Error("Wait for the current Rust build to finish");
  const dir=rustFolder,source=cleanRust(rustSource(n));
  if(!source.trim()||new TextEncoder().encode(source).length>32768)throw Error("Use between 1 byte and 32 KiB of Rust source");
  const name=Array.from(crypto.getRandomValues(new Uint8Array(12)),x=>x.toString(16).padStart(2,"0")).join("");
  const stem="studio-"+name;
  const target={id:n.id,revision:state.scene.revision,name:state.scene.name};
  activeRustBuild=target;
  rustStatus("Building Rust locally…");
  try{
    const handle=await dir.getFileHandle(stem+".rs",{create:true});
    if((await handle.getFile()).size)throw Error("Build name collision. Try again");
    const writer=await handle.createWritable();
    await writer.write(source);await writer.close();
    const until=performance.now()+45000;
    while(performance.now()<until){
      await new Promise(resolve=>setTimeout(resolve,350));
      if(rustFolder!==dir||activeRustBuild!==target)throw Error("Rust build unlinked");
      let file;
      try{file=await directoryFile(dir,stem+".build.json",256*1024);}
      catch(error){if(error.name==="NotFoundError")continue;throw error;}
      const status=JSON.parse(await file.text());
      if(status.ok!==true)throw Error(status.error||"Rust compilation failed");
      const wasm=await directoryFile(dir,stem+".wasm",256*1024);
      const compiled=await readRustModule(wasm);
      if(activeRustBuild!==target)throw Error("Build cancelled");
      await applyRust(target,compiled,source);
      return true;
    }
    throw Error("No compiler response. Check that kestrel script studio is running in "+dir.name);
  }catch(error){
    if(current()?.id===n.id){
      const diagnostic=error.message.replace(/^([ \t]*-->[ \t]+).*studio-[0-9a-f]{24}\.rs(?=:\d+:\d+)/gm,
        (_,prefix)=>prefix+rustName(n));
      rustStatus(diagnostic,true);
    }
    log("Rust build · "+error.message,true);
    return false;
  }finally{if(activeRustBuild===target)activeRustBuild=null;}
}
function rustEditor(n){
  if($("modal").open&&$("rust-code")){
    rustStatus("Link a local compiler or import a compiled module.",true);
    return false;
  }
  modal("Rust · "+n.name,`<div class="rust-work">
    <div class="rust-toolbar"><span class="rust-kind">.rs</span><span id="rust-filename"></span><span class="grow"></span>
    <span id="rust-caret"></span><button id="rust-jump" hidden></button>
    <button id="rust-connect" class="subtle"></button></div>
    <div class="rust-buffer" id="rust-buffer">
      <div id="rust-line" aria-hidden="true"></div>
      <div class="rust-gutter" aria-hidden="true"><div id="rust-lines"></div></div>
      <div class="rust-paper" aria-hidden="true"><div id="rust-ink"></div></div>
      <textarea id="rust-code" autocapitalize="off" autocomplete="off" autocorrect="off" spellcheck="false" wrap="off" aria-label="Edit Rust source"></textarea>
    </div>
    <pre id="rust-output" role="status"></pre>
    <details id="rust-setup"><summary>Build a Rust script</summary>
      <p>From the Windows SDK, run these commands with the Rust toolchain installed.</p>
      <pre>rustup target add wasm32-unknown-unknown\n.\\tools\\quiet.ps1 .\\kestrel.exe script studio RustBuilds</pre>
      <p>Link the RustBuilds directory. Build &amp; apply writes the source there and waits for rustc. Only compile code you trust.</p>
      <p>Or save this .rs file, run <code>kestrel script build filename.rs</code>, then import the neighboring .wasm file.</p>
    </details>
    <details><summary>Context reference</summary>
    <p><code>ctx.dt</code> and <code>ctx.time</code> are seconds. Set <code>ctx.position</code> and <code>ctx.tint</code> with three floats. Use <code>ctx.offset(x, y, z)</code> to move relative to the authored pose and <code>ctx.turn(x, y, z)</code> to rotate in radians.</p>
    <p><code>ctx.state[0..32]</code> persists across builds. <code>ctx.params[0..8]</code> comes from the inspector. Read <code>ctx.axis</code>, <code>ctx.action</code>, <code>ctx.player</code> and <code>ctx.entered</code>. Use <code>ctx.set_signal(1, true)</code> to activate a channel. Run <code>kestrel script api</code> for all fields.</p></details></div>`,[
      ["Close",()=>true],["Save .rs",()=>{saveRust(n);return false;}],
      ["Import .rs or .wasm",()=>{openRustFile(n);return false;}],
      ["Build & apply",()=>buildRust(n),"primary"]
    ]);
  const area=$("rust-code"),link=$("rust-connect");
  $("modal").addEventListener("close",()=>{
    if(activeRustBuild?.id===n.id)activeRustBuild=null;
  },{once:true});
  $("rust-filename").textContent=rustName(n);
  $("rust-setup").open=!rustFolder;
  link.textContent=rustFolder?"Unlink "+rustFolder.name:"Link compiler";
  link.hidden=!window.showDirectoryPicker;
  link.onclick=()=>attempt(async()=>{
    if(rustFolder){rustFolder=null;activeRustBuild=null;link.textContent="Link compiler";rustStatus("Compiler unlinked");renderInspector();}
    else try{await linkRustCompiler();$("rust-setup").open=false;}catch(err){if(err.name!=="AbortError")throw err;}
  });
  area.value=rustSource(n);
  area.showDiagnostic=trackRustBuffer(area);
  area.oninput=()=>editRust(n,area.value);
  area.onkeydown=e=>{
    if(indentRust(area,e)){editRust(n,area.value);return;}
    if(e.ctrlKey||e.metaKey){
      if(e.key==="Enter"){e.preventDefault();$("modal-actions").lastElementChild.click();}
      if(e.key.toLowerCase()==="s"){e.preventDefault();saveRust(n);}
    }
  };
  rustStatus(drafts.has(n.id)?"Unbuilt draft":"Compiled · "+Math.ceil(n.components.script.wasm.length*.75/1024)+" KiB");
  area.focus();
}
function rustAction(n,button) {
  switch(button.dataset.edit){
    case "script":return buildRust(n);
    case "rust-open":return rustEditor(n);
    case "rust-import":return openRustFile(n);
    case "rust-save":return saveRust(n);
    case "rust-reset":return editRust(n,n.components.script.source);
    case "rust-presets":{
      const target={id:n.id,revision:state.scene.revision,name:state.scene.name};
      const choices=schema?.rust_scripting?.presets||["float","spin","pulse","plate","signal","patrol","switch"];
      return menu(button,["Compiled Rust",...choices.map(key=>["code",pretty(key),async()=>{
        if(drafts.has(n.id))throw Error("Save or revert this draft before choosing a preset");
        await applyRust(target,await invoke("script_preset",{name:key}),null,false);
      }])]);
    }
  }
}
