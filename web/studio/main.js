const shortScreen=matchMedia("(max-height:450px)");
shortScreen.addEventListener("change",()=> {
  $("center").classList.remove("raised");
  $("center").classList.toggle("folded",shortScreen.matches);
});
function setTab(name) {
  if(state?.brush && name!=="assets")send("brush",{name:"off"});
  if(state?.sculpt && name==="timeline")send("sculpt",{name:"off"});
  if(tab==="timeline"&&name!=="timeline")leaveTimeline();
  const center=$("center");
  center.classList.remove("folded");center.classList.toggle("raised",shortScreen.matches);
  document.body.classList.remove("full");
  $("expand").innerHTML=icon("expand");
  tab=name;
  for(const b of all("#tabs [data-tab]"))b.setAttribute("aria-selected",b.dataset.tab===name);
  for(const p of all("#dock .tab"))p.hidden=p.id!==name;
  if(name==="profiler")profile();
  if(name==="ai")aiStatus();
  if(name==="timeline")renderTimeline(true);
  if(name==="console")$("messages").scrollTop=$("messages").scrollHeight;
}
function displayMenu(b){
  const opts=state.two?[["grid","Grid"],["gizmos","Gizmos"],["bounds","Bounds"],["hud","Game overlay"]]:
    [["grid","Grid"],["snap","Snap"],["gizmos","Gizmos"],["bounds","Bounds"],["unlit","Unlit"],["shadows","Shadows"],["hud","Game overlay"]];
  opts.push(["effects","Post-processing"]);
  menu(b,[...opts.map(([id,name])=>[state[id]?"check":"minus",name,()=>toggle(id)]),
    null,[state.frame_limit===30?"check":"minus","Limit to 30 fps",()=>request("frame_limit",{fps:state.frame_limit===30?0:30})]]);
}
function viewMenu(b){
  const choices=[["home","Reset camera","Home"],["focus","Frame selection","F"],["add","Zoom in"],["minus","Zoom out"]];
  const entries=choices.map(([sym,name,key],i)=>[sym,name,()=>i===1?send("focus"):camera(["home","","in","out"][i]),key]);
  if(!state.two)entries.push(null,[state.ortho?"box":"layers",state.ortho?"Perspective":"Orthographic",()=>toggle("ortho")],
    ...["front","side","top"].map(k=>["box",pretty(k),()=>camera(k)]));
  menu(b,entries);
}
function updateSelection(reset=false) {
  const n=current();
  if(n)revealSelection();
  else for(const row of all("#tree .node.active")){row.classList.remove("active");row.setAttribute("aria-selected","false");}
  renderInspector(reset);
  $("view-status").innerHTML=n?`<i>${icon(symbols[kind(n)])}</i>${escapeText(n.name)}`:"";
  for(const btn of all('[data-action="duplicate"],[data-action="delete"],[data-action="raw"],[data-action="focus"]'))btn.disabled=!n;
}
function setState(next) {
  const prev=state,reset=!prev||loadingScene;
  const changed=reset || prev.scene.revision!==next.scene.revision || prev.scene.name!==next.scene.name;
  const selection=prev?.selected!==next.selected;
  state=next;
  if(prev?.scrubbing&&!next.scrubbing)$("replay-inspector")?.remove();
  document.body.classList.toggle("brushing",!!(state.brush||state.sculpt));
  document.body.classList.toggle("sculpting",!!state.sculpt);
  $("sculpt-bar").hidden=!state.sculpt;
  if(reset){
    activeRustBuild=null;rustFileTarget=null;
    lastReplay=null;
    resetPolicy();
    dirty=false;drafts.clear();collapsed.clear();category="all";$("find-asset").value="";
    $("test-result").textContent="Run an isolated playtest, or watch the route planner solve a level. Copy scene context and review patches with your preferred AI assistant.";
    historyMs.length=0;
  }else if(changed){
    dirty=true;backup();
    log("Scene revision "+next.scene.revision+" · "+next.scene.nodes.length+" nodes");
  }
  document.body.dataset.mode=next.mode;
  document.title=next.scene.name+" — Kestrel Studio";
  $("scene-name").textContent=next.scene.name;
  updateLevels();
  $("scene-name").classList.toggle("dirty",dirty);
  $("revision").textContent="r"+next.scene.revision;
  $("play").disabled=next.mode==="play";$("pause").disabled=next.mode!=="play";
  $("play").classList.toggle("active",next.mode==="play");$("pause").classList.toggle("active",next.mode==="pause");
  $("stop").disabled=next.mode==="edit";$("step").disabled=next.mode==="play";
  $("undo").disabled=!next.undo;$("redo").disabled=!next.redo;
  $("mode-label").textContent=next.scrubbing?"Replay":{edit:"Editing",play:"Playing",pause:"Paused"}[next.mode];
  $("view-label").textContent=next.two?"2D view":next.ortho?"Orthographic":"Perspective";
  $("view-mode").firstElementChild.innerHTML=icon(next.two?"image":"box");
  $("compass").hidden=next.two;
  for(const b of all("[data-toggle],[data-tool]")){
    const pressed=b.dataset.tool?next.tool===b.dataset.tool:next[b.dataset.toggle];
    b.classList.toggle("active",pressed);b.setAttribute("aria-pressed",String(pressed));
    if(b.dataset.toggle==="sound")b.innerHTML=icon(next.sound?"volume":"mute");
  }
  if(changed)rebuildTree(reset);
  if(changed||selection||prev?.mode!==next.mode)updateSelection(reset||selection);
  if(changed||selection||prev?.mode!==next.mode)renderTimeline(reset||selection||prev?.mode!==next.mode);
  if(reset||prev?.two!==next.two){category="all";renderAssets();}
  if(category==="tiles")updateBrush();
  if(tab==="ai")aiStatus();
}
Kestrel.listen(e=>{
  switch(e.type){
    case "ready":
      log("WebAssembly ready · WebGL renderer");
      attempt(async()=>{schema=await invoke("describe");renderAssets();if(state)renderInspector();});break;
    case "state":setState(e);break;
    case "atlas":atlasReady(e);break;
    case "swatches":loadSwatches(e);break;
    case "pose":showPose(e);break;
    case "metrics":updateMetrics(e);break;
    case "recorded":
      lastReplay=e.replay;
      log("Captured "+tapeLength(lastReplay)+" ticks");
      attempt(()=>checkReplay(e.replay));
      break;
    case "replay_end":
      log("Replay "+(e.passed?"passed":"failed")+" at tick "+e.tick,!e.passed);
      toast(e.passed?"Replay passed":"Replay failed",!e.passed);
      break;
    case "error":report(e.message);break;
    case "select":
      if(state&&state.selected!==e.id){state.selected=e.id;updateSelection(true);renderTimeline(true);}
      break;
    case "complete":log("Level complete · "+e.tick+" ticks");break;
    case "failed":log("Level failed · "+e.tick+" ticks",true);break;
    case "result":case "rejected":{
      const p=pending.get(e.request);
      if(p){pending.delete(e.request);if(e.type==="result")p.resolve(e.value);else p.reject(Error(e.message));}
      break;
    }
  }
});
function mode(name){
  if(name==="step"&&state.scrubbing&&$("scrub-next"))return $("scrub-next").click();
  if(name==="play"&&shortScreen.matches){
    $("center").classList.remove("raised");$("center").classList.add("folded");
  }
  focusGame();send("mode",{name});
}
function maximize(){
  const full=document.body.classList.toggle("full");
  $("expand").innerHTML=icon(full?"collapse":"expand");
  $("expand").title=full?"Restore workspace (Shift Space)":"Maximize viewport (Shift Space)";
  focusGame();
}
function side(name){
  $("workspace").classList.remove(name==="left"?"right":"left");
  $("workspace").classList.toggle(name);
}
const commands={
  projects,levels:levelManager,generate:generateLevel,save:saveScene,export:exportGame,help,
  undo:()=>send("undo"),redo:()=>send("redo"),play:()=>mode("play"),pause:()=>mode("pause"),stop:()=>mode("stop"),step:()=>mode("step"),
  add:addMenu,duplicate:()=>duplicateNode(),delete:()=>removeNode(),component:componentMenu,raw:()=>rawNode(),
  "tree-menu":treeMenu,"node-menu":b=>nodeMenu(b),display:displayMenu,view:viewMenu,
  left:()=>side("left"),right:()=>side("right"),full:maximize,home:()=>camera("home"),focus:()=>send("focus"),
  category:categoryMenu,import:()=>$("import-file").click(),paint:openTiles,
  dock:()=>{const c=$("center");c.classList.toggle("folded");c.classList.toggle("raised",!c.classList.contains("folded"));},
  clear:()=>{$("messages").replaceChildren();errorCount=0;$("error-count").hidden=true;$("message").textContent="Console cleared";$("message").classList.remove("bad");},
  close:()=>$("modal").close(),test:playTest,sense:sensorPanel,context:copyContext,patch:reviewPatch,
  sculpt:openTerrain,replays:replayMenu,policies:policyMenu,autoplay:()=>{focusGame();send("autoplay");}
};
document.addEventListener("pointerdown",e=>{
  if(!e.target.closest("#menu")){
    closeMenu();
    if(!e.target.closest("#hierarchy,#inspector,[data-action=left],[data-action=right],dialog"))$("workspace").classList.remove("left","right");
  }
},true);
document.addEventListener("click",e=>{
  const axis=e.target.closest("[data-camera]");
  if(axis){camera(axis.dataset.camera);return;}
  const b=e.target.closest("button");
  if(!b||b.disabled)return;
  const {action,tab:target,tool,toggle:name}=b.dataset;
  if(action==="close"){$("modal").close();return;}
  if(!state)return;
  if(target)setTab(target);
  else if(tool){send("tool",{name:tool});focusGame();}
  else if(name)toggle(name);
  else if(action&&Object.hasOwn(commands,action))attempt(()=>commands[action](b));
});
document.addEventListener("keydown",e=>{
  if($("modal").open)return;
  if(!$("menu").hidden){
    if(e.key==="Escape"){closeMenu();e.preventDefault();focusGame();}
    if(["ArrowDown","ArrowUp"].includes(e.key)){
      e.preventDefault();
      const buttons=all("#menu button:not(:disabled)"),i=buttons.indexOf(document.activeElement);
      buttons[(i+buttons.length+(e.key==="ArrowDown"?1:-1))%buttons.length]?.focus();
    }
    return;
  }
  if(!state||e.isComposing)return;
  const key=e.key.toLowerCase(),ctrl=e.ctrlKey||e.metaKey;
  const input=e.target.matches("input,select,textarea,[contenteditable]");
  let fn;
  if(ctrl&&key==="s"&&e.target.id==="script-source")fn=()=>saveRust(current());
  else if(ctrl&&key==="s")fn=saveScene;
  else if(ctrl&&key==="o")fn=()=>$("open-file").click();
  else if(input)return;
  else if(ctrl&&key==="d")fn=()=>duplicateNode();
  else if(e.shiftKey&&key===" ")fn=maximize;
  else if(key==="f2"&&current())fn=()=>askName("Rename node",current().name,name=>nodeOp(state.selected,"rename",{name}));
  else if(key==="?")fn=help;
  else if(e.target===screenCanvas)return;
  else if(ctrl&&key==="z")fn=e.shiftKey?commands.redo:commands.undo;
  else if(ctrl&&key==="y")fn=commands.redo;
  else if(!ctrl){
    if(key==="delete")fn=commands.delete;
    else if(key==="escape"&&state.mode!=="edit")fn=commands.stop;
    else if(key===" ")fn=state.mode==="play"?commands.pause:commands.play;
    else if(key==="f")fn=commands.focus;
    else if(key==="home")fn=commands.home;
    else if(key==="g")fn=()=>toggle("grid");
    else if(key==="m")fn=()=>toggle("sound");
    else if(key==="p")fn=commands.autoplay;
    else if(key==="r"&&state.mode!=="edit")fn=()=>mode("reset");
    else if(["1","2","3","4"].includes(key))fn=()=>send("tool",{name:["select","move","rotate","scale"][+key-1]});
  }
  if(fn){e.preventDefault();e.stopPropagation();if(!e.repeat)attempt(fn);}
},true);
for(const handle of all("[data-resize]")){
  handle.onpointerdown=e=>{
    handle.setPointerCapture(e.pointerId);handle.classList.add("resizing");
    const edge=handle.dataset.resize,r=$("workspace").getBoundingClientRect();
    handle.onpointermove=ev=>{
      const size=edge==="left"?clamp(ev.clientX-r.left,180,Math.min(420,r.width*.31)):
        edge==="right"?clamp(r.right-ev.clientX,250,Math.min(480,r.width*.4)):
        clamp(r.bottom-ev.clientY,145,r.height*.66);
      if(edge==="dock")$("center").classList.remove("folded");
      document.documentElement.style.setProperty("--"+edge,Math.round(size)+"px");
    };
    handle.onlostpointercapture=()=>{handle.onpointermove=null;handle.classList.remove("resizing");};
  };
}
window.addEventListener("beforeunload",e=>{
  if(dirty||drafts.size){e.preventDefault();e.returnValue="";}
});
setTab("assets");
if(shortScreen.matches){$("center").classList.remove("raised");$("center").classList.add("folded");}
