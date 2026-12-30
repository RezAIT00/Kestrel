// All icons are drawn on a 24-unit grid. User-provided strings pass through
// escapeText or textContent, never through the icon or action dispatch tables.
const paths = {
  terrain:"M2 19 9 5l5 9 3-6 5 11H2ZM6 11l3 1 2-2",
  down:"m6 9 6 6 6-6", right:"m9 6 6 6-6 6", close:"m6 6 12 12M6 18 18 6",
  add:"M5 12h14M12 5v14", minus:"M5 12h14", check:"m4 12 5 5L20 6",
  more:"M5 12h.1M12 12h.1M19 12h.1",
  eye:"M2 12q10-15 20 0-10 15-20 0ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
  hidden:"M3 3l18 18M10 5q7-1 12 7l-2 3M5 7q-2 2-3 5 6 10 16 5M9 10a3 3 0 0 0 5 5",
  search:"M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0m-2 5 6 6",
  tree:"M4 3h6v5H4zm10 7h6v4h-6zm0 7h6v4h-6zM7 8v11h7m-7-7h7",
  layers:"m2 7 10-5 10 5-10 5L2 7Zm0 5 10 5 10-5M2 17l10 5 10-5",
  save:"M4 3h12l5 5v13H3V3Zm3 0v6h9V3M7 21v-8h10v8",
  undo:"M9 5 3 11l6 6M3 11h11q7 0 7 8", redo:"m15 5 6 6-6 6m6-6H10q-7 0-7 8",
  play:"M6 4q0-1 1 0l13 8-13 8q-1 1-1 0Z",pause:"M6 4h4v16H6zM14 4h4v16h-4z",
  stop:"M5 5h14v14H5Z",step:"M5 5v14l11-7Z M18 5h1v14h-1Z",
  help:"M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M9 9c0-5 8-4 6 0-.5 2-3 2-3 5m0 3v.3",
  ai:"m10 3 2.4 7 6.6 2-6.6 2.4L10 21l-2.4-6.6L1 12l6.6-2L10 3Zm9-2v6m-3-3h6m-2 13v4m-2-2h4",
  export:"M12 15V2m-5 5 5-5 5 5M4 11v9h16v-9",
  import:"M12 2v13m-5-5 5 5 5-5M4 14v6h16v-6",
  duplicate:"M3 15V3h12v4M8 8h13v13H8Zm6.5 4v5m-2.5-2.5h5",
  trash:"M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15m-9 4v7m4-7v7",
  box:"M12 2 3 7v10l9 5 9-5V7L12 2ZM3 7l9 5 9-5m-9 5v10",
  image:"M3 4h18v16H3ZM3 17l6-6 5 5 3-3 4 4M17 8a1.5 1.5 0 1 1-3 0 1.5 1.5 0 1 1 3 0",
  sun:"M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0M12 1v3m0 16v3M1 12h3m16 0h3M4 4l2 2m12 12 2 2M4 20l2-2M18 6l2-2",
  lamp:"M9 17c0-4-4-4-4-9a7 7 0 0 1 14 0c0 5-4 5-4 9H9Zm1 4h4",
  user:"M17 7a5 5 0 1 1-10 0 5 5 0 1 1 10 0M4 21c0-10 16-10 16 0",
  bot:"M12 2v5M5 7h14l2 2v10H3V9ZM8 12v2m8-2v2M1 11v4m22-4v4",
  diamond:"m2 12 10-10 10 10-10 10L2 12Z", warning:"m12 2 10 18H2ZM12 9v5m0 3v.1",
  home:"M2 11 12 3l10 8M5 9v12h14V9M10 21v-7h4v7",
  focus:"M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0",
  grid:"M3 3h18v18H3Zm6 0v18m6-18v18M3 9h18M3 15h18",
  magnet:"M4 4h5v10a3 3 0 0 0 6 0V4h5v10a8 8 0 0 1-16 0ZM4 9h5m6 0h5",
  mute:"M3 9h4l6-5v16l-6-5H3Zm14 1 5 5m-5 0 5-5",
  volume:"M3 9h4l6-5v16l-6-5H3Zm13-1q4 4 0 8m3-11q7 7 0 14",
  shade:"M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 2v20m3-5V7m3 7v-4",
  expand:"M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6",
  collapse:"M9 3v6H3m12-6v6h6m0 6h-6v6m-6 0v-6H3",
  pointer:"M4 3l5 17 3-7 8-3L4 3Zm8 10 7 8",
  move:"M2 12h20M12 2v20M9 5l3-3 3 3M9 19l3 3 3-3M5 9l-3 3 3 3m14-6 3 3-3 3",
  rotate:"M4 10a8.5 8.5 0 1 1 1 7M4 4v6h6",
  scale:"M12 3h9v9m0-9L11 13M9 6H3v15h15v-6M3 13h8v8",
  hand:"M8 12V5a1.6 1.6 0 0 1 3.2 0v5-7a1.6 1.6 0 0 1 3.2 0v7-5a1.6 1.6 0 0 1 3.2 0v6-3a1.6 1.6 0 0 1 3.2 0v6a8 8 0 0 1-14 5l-4-6c-1-2 1-3 2-2L8 14Z",
  library:"M3 4h7v7H3Zm11 0h7v7h-7zM3 14h7v7H3Zm11 0h7v7h-7z",
  folder:"M3 6V4h7l2 3h9v13H3ZM3 10h18",
  terminal:"M4 5l7 7-7 7m9 0h8", pulse:"M2 13h5l3-10 4 18 3-10 2 2h3",
  inspector:"M3 7h5m4 0h9M3 17h9m4 0h5M8 4h4v6H8Zm4 10h4v6h-4Z",
  code:"m7 6-6 6 6 6m10-12 6 6-6 6M14 3l-4 18",
  copy:"M8 8h13v13H8ZM3 15V3h12", path:"M7 6a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0M7 6h8a3 3 0 0 1 0 6H8a3 3 0 0 0 0 6h12m-3-3 3 3-3 3",
  bolt:"M14 2 4 14h7l-1 8 10-12h-7Z",
  link:"M9 15l6-6m-5 0 4-4a4 4 0 1 1 5 6l-4 4m-6-6-4 4a4 4 0 1 0 5 6l4-4",
  file:"M5 3h9l5 5v13H5ZM14 3v6h5M9 13h6m-6 4h6"
};
const $ = id => document.getElementById(id);
const all = (selector, root=document) => [...root.querySelectorAll(selector)];
function icon(name, cls="") {
  const glyph=name==="search"?"magnifier":name;
  return `<svg viewBox="0 0 24 24" class="icon ${glyph} ${cls}" aria-hidden="true"><path d="${paths[name] || paths.box}" ${name==="more"?'style="stroke-width:3.5"':""}/></svg>`;
}
for (const item of all("[data-icon]")) {
  item.innerHTML = icon(item.dataset.icon);
  if (item.title) item.setAttribute("aria-label",item.title);
}
const escapeText = v => String(v).replace(/[&<>"']/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
const pretty = k => String(k).replaceAll("_"," ").replace(/^\w/,c=>c.toUpperCase());
const num = v => Number(v.toFixed(4));
const clamp = (v,lo,hi) => Math.min(hi,Math.max(lo,v));
const screenCanvas = $("glcanvas");
const focusGame = () => screenCanvas.focus({preventScroll:true});
let state = null, schema = null, metric = null, atlas = null, tab = "assets", dirty = false;
let byId = new Map(), children = new Map(), requestId = 0, errorCount = 0, toastTimer = 0;
const pending = new Map();
const current = () => byId.get(state?.selected);
const world = () => state.scene.nodes.find(n=>n.components.world)?.components.world || {};
function toast(message, bad=false) {
  const e = $("toast");
  e.textContent=message;
  e.classList.toggle("bad",bad);
  e.hidden=false;
  clearTimeout(toastTimer);
  toastTimer=setTimeout(()=>e.hidden=true,bad?5800:2450);
}
function log(message,bad=false) {
  const list=$("messages");
  const row=document.createElement("div");
  row.className="log"+(bad?" bad":"");
  const time = new Date().toTimeString().slice(0,8);
  row.innerHTML=`<time>${time}</time><span>${escapeText(message)}</span>`;
  list.append(row);
  if(list.childElementCount>400)list.firstElementChild.remove();
  list.scrollTop=list.scrollHeight;
  $("message").textContent=message;
  $("message").classList.toggle("bad",bad);
  if(bad){
    $("error-count").textContent=String(++errorCount);
    $("error-count").hidden=false;
  }
}
function report(err) {
  const message=err?.message||String(err);
  log(message,true);
  if ($("modal").open) {
    let out=$("modal-error");
    if(!out) {
      out=document.createElement("p");out.id="modal-error";out.className="bad";
      $("modal-content").append(out);
    }
    out.textContent=message;
  } else toast(message,true);
}
function attempt(fn) {
  try { Promise.resolve(fn()).catch(report); } catch(err) {report(err);}
}
function request(type,props={}) {
  return new Promise((resolve,reject)=>{
    const request=++requestId;
    Kestrel.send({...props,type,request});
    pending.set(request,{resolve,reject});
  });
}
const invoke = (name,args={}) => request("invoke",{name,args});
const send = (type,props) => attempt(()=>request(type,props));
const applyPatch = (patch,select) => request("apply",{patch,select});
const change = (ops,select) => applyPatch({base_revision:state.scene.revision,ops},select);
const selectNode = id => send("select",{id});
const toggle = name => send("toggle",{name});
const camera = name => send("camera",{name});
const nodeOp = (id,op,properties={}) => change([{op,id,...properties}]);
const component = (id,key,value) => nodeOp(id,"set_component",{key,value});
function closeMenu() { $("menu").hidden=true; }
function menu(anchor, entries) {
  const pop=$("menu");
  pop.replaceChildren();
  for (const entry of entries) {
    if(!entry){pop.append(document.createElement("hr"));continue;}
    if(typeof entry==="string"){
      const title=document.createElement("div");title.className="label";title.textContent=entry;pop.append(title);continue;
    }
    const [symbol,label,fn,key,disabled]=entry;
    const b=document.createElement("button");
    b.setAttribute("role","menuitem");
    b.disabled=!!disabled;
    b.innerHTML=icon(symbol)+escapeText(label)+(key?`<kbd>${escapeText(key)}</kbd>`:"");
    b.onclick=()=>{closeMenu();attempt(fn);};
    pop.append(b);
  }
  pop.hidden=false;
  const r=anchor instanceof Element ? anchor.getBoundingClientRect() : anchor;
  pop.style.left=clamp(r.left,6,innerWidth-pop.offsetWidth-6)+"px";
  const below=r.bottom+5;
  const y=below+pop.offsetHeight>innerHeight && r.top>pop.offsetHeight ? r.top-pop.offsetHeight-5 : below;
  pop.style.top=clamp(y,5,innerHeight-pop.offsetHeight-5)+"px";
  pop.querySelector("button:not(:disabled)")?.focus({preventScroll:true});
}
function modal(title,html,buttons=[]) {
  const d=$("modal");
  $("modal-title").textContent=title;
  $("modal-content").innerHTML=html;
  const actions=$("modal-actions");
  actions.replaceChildren();
  for(const [text,fn,cls=""] of buttons) {
    const b=document.createElement("button");
    b.textContent=text;b.className=cls;
    b.onclick=()=>attempt(async()=>{
      $("modal-error")?.remove();
      b.disabled=true;
      try {if(await fn()!==false)d.close();} finally {b.disabled=false;}
    });
    actions.append(b);
  }
  if(!d.open)d.showModal();
}
function textDialog(title,value) {
  modal(title,'<textarea id="copy-area" aria-label="Copy contents" readonly spellcheck="false"></textarea>',[["Close",()=>true,"subtle"]]);
  $("copy-area").value=value;$("copy-area").select();
}
function askName(title,initial,done) {
  modal(title,'<input id="new-name" aria-label="Name" maxlength="160" autocomplete="off">',[
    ["Cancel",()=>true],["Rename",()=>done($("new-name").value.trim()),"primary"]
  ]);
  const input=$("new-name");
  input.value=initial;input.select();
  input.onkeydown=e=>{if(e.key==="Enter") $("modal-actions").lastElementChild.click();};
}
