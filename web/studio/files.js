// Local-only document and export workflow. Scene JSON is always data, and
// downloaded builds contain just the game canvas, runtime and encoded scene.
const samples=[["beacon","Beacon Bay","3D"],["starwake","Starwake","2D"],["mosslight","Mosslight","2D"],["sunstep","Sunstep","2D"],["ridgeline","Ridgeline","3D"],["relay","Relay Run","2D"],["vault","Flux Vault","3D"],["yard","Impact Yard","3D"],["pinfall","Pinfall","2D"]];
let loadingScene=false,backupTimer=0;
const backupKey="kestrel-studio.last-draft.v1";
function backup() {
  clearTimeout(backupTimer);
  if(!state||!dirty)return;
  const scene=gameDocument();
  backupTimer=setTimeout(()=>{
    try{
      const text=JSON.stringify(scene);
      if(text.length<=2000000)localStorage.setItem(backupKey,text);
    }catch{/* File URLs and private sessions can deny local storage. */}
  },350);
}
function filename(name) {
  return name.replace(/[^\p{L}\p{N}._ -]/gu,"").trim().replace(/\s+/g,"-").slice(0,110)||"Kestrel";
}
function download(data,name,type) {
  const url=URL.createObjectURL(new Blob([data],{type}));
  const a=document.createElement("a");a.href=url;a.download=name;
  document.body.append(a);a.click();a.remove();
  setTimeout(()=>URL.revokeObjectURL(url),15000);
}
function base64(bytes) {
  let binary="";
  for(let i=0;i<bytes.length;i+=24576)binary+=String.fromCharCode(...bytes.subarray(i,i+24576));
  return btoa(binary);
}
function saveOneScene(scene) {
  const prettyJSON=JSON.stringify(scene,null,2);
  const text=new TextEncoder().encode(prettyJSON).length<15*1024*1024?prettyJSON:JSON.stringify(scene);
  download(text+"\n",filename(scene.name)+".kestrel.json","application/json");
}
async function saveScene() {
  if(!state||loadingScene)return;
  const scene=state.scene,doc=gameDocument();
  if(doc.game===1){
    await checkBook(doc);
    download(JSON.stringify(doc)+"\n",filename(doc.title)+".game.json","application/json");
  }else saveOneScene(scene);
  if(state.scene.revision!==scene.revision||state.scene.name!==scene.name)return;
  dirty=false;$("scene-name").classList.remove("dirty");
  const label=doc.game===1?"Game":"Scene";
  log("Downloaded "+(doc.title||scene.name)+" · "+(doc.game===1?doc.levels.length+" levels":"r"+scene.revision));
  toast(label+" saved"+(drafts.size?" without uncompiled script drafts":""));
}
async function exportGame() {
  if(!state)return;
  const scene=gameDocument(),title=scene.title||scene.name;
  if(scene.game===1)await checkBook(scene);
  const target=document.implementation.createHTMLDocument(title);
  const head=target.head;
  for(const el of all("meta,style#base",document.head))head.append(target.importNode(el,true));
  const game=target.createElement("canvas");
  game.id="glcanvas";game.tabIndex=0;game.setAttribute("aria-label",title);
  const loading=target.createElement("div");
  loading.id="loading";loading.setAttribute("role","status");loading.textContent="Starting "+title+"…";
  const project=target.createElement("script");
  project.type="application/octet-stream";project.id="project";
  project.textContent=base64(new TextEncoder().encode(JSON.stringify(scene)));
  const clone=id=>target.importNode($(id),true);
  target.body.append(game,loading,clone("binary"),project,clone("third-party"),clone("platform"),clone("bootstrap"));
  download("<!doctype html>\n"+target.documentElement.outerHTML,filename(title)+".html","text/html;charset=utf-8");
  log("Exported "+title+" · "+(scene.game===1?scene.levels.length+" levels":"r"+scene.revision)+" · standalone WebAssembly");
  toast(drafts.size?"Game exported without uncompiled script drafts":"Playable HTML exported");
}
function renameScene() {askName("Rename scene",state.scene.name,name=>change([{op:"rename_scene",name}]));}
function requestReplace(type,data,onLoad) {
  const load=async()=>{
    loadingScene=true;
    try{
      await request(type,{...data,play:false});
      levelBook=null;activeLevel=0;
      if(onLoad)onLoad();
      updateLevels();
      log("Opened "+state.scene.name+" · "+state.scene.nodes.length+" nodes");
    }finally{loadingScene=false;}
  };
  if(dirty||drafts.size){
    modal("Switch projects?",'<p>Save your project before switching to keep your changes. Uncompiled script drafts will be discarded.</p>',[
      ["Cancel",()=>true],["Discard",load],["Save and switch",async()=>{await saveScene();await load();},"primary"]
    ]);
  } else return load();
}
function createScene(two){
  const scene={version:1,name:two?"Untitled 2D":"Untitled 3D",nodes:[
    {id:1,name:"World",components:{world:two?{mode:"2d",sky:"#162039",horizon:"#22223e",span:12,grid:true}:
      {mode:"3d",sky:"#55697e",horizon:"#a3b6cd",distance:12,grid:true,target:[0,.5,0]}}}
  ]};
  return requestReplace("load",{scene});
}
function projects(anchor) {
  let saved=null;
  try{saved=JSON.parse(localStorage.getItem(backupKey));}catch{}
  menu(anchor,[
    ["ai","Generate level…",generateLevel,"Local"],
    ["box","New 3D scene",()=>createScene(false)],["image","New 2D scene",()=>createScene(true)],
    ["folder","Open scene or game…",()=>$("open-file").click(),"Ctrl O"],
    ["layers","Organize levels…",levelManager,levelBook?String(levelBook.levels.length):""],
    ["save",levelBook?"Save game":"Save scene",saveScene,"Ctrl S"],["file","Rename scene",renameScene],
    ...(levelBook?[["file","Download this level",()=>saveOneScene(state.scene)]]:[]),
    ["export","Export game",exportGame,"HTML"],
    ...(saved?[["undo","Restore last draft",()=>openDocument(saved,true)]]:[]),
    null,"Sample scenes",
    ...samples.map(([id,label,mode])=>[mode==="3D"?"box":"image",label,()=>requestReplace("sample",{name:id}),mode]),
    null,["help","Controls and shortcuts",help,"?"]
  ]);
}
async function openFile(file) {
  if(!file)return;
  if(/\.policy\.json$/i.test(file.name))return readPolicy(file);
  if(/\.prefab\.json$/i.test(file.name))return importPrefab(file);
  if(/\.replay\.json$/i.test(file.name)){
    if(file.size>15*1024*1024)throw Error("Replay file exceeds 15 MiB");
    setTab("ai");return checkReplay(JSON.parse(await file.text()));
  }
  if(/\.json$/i.test(file.name)){
    if(file.size>16*1024*1024)throw Error("Scene files must be at most 16 MiB");
    return openDocument(JSON.parse(await file.text()));
  }
  if(file.size>9*1024*1024)throw Error("Embedded assets must be at most 9 MiB");
  const data=base64(new Uint8Array(await file.arrayBuffer()));
  await request("import",{name:file.name,data});
  toast(file.name+" imported");
}
for(const id of ["open-file","import-file"]){
  $(id).onchange=e=>{
    const f=e.target.files[0];e.target.value="";
    attempt(()=>openFile(f));
  };
}
function help(){
  const list=[
    "Viewport",["Select, move, rotate, scale","1 · 2 · 3 · 4"],["Orbit / pan","Right drag / middle drag"],
    ["Zoom / frame selection","Wheel / F"],["Reset camera / grid","Home / G"],["Maximize viewport","Shift Space"],
    "Scene",["Open / save JSON","Ctrl O / Ctrl S"],["Undo / redo","Ctrl Z / Ctrl Shift Z"],
    ["Duplicate / rename / remove","Ctrl D / F2 / Del"],["Reparent in the scene tree","Drag onto parent"],
    "Play",["Play or pause / stop","Space / Esc"],["Move / boost","WASD or arrows / Shift"],
    ["Move toward a point","Click or tap"],["Auto-play / restart","P / R"],["Sound / game overlay","M / F1"]
  ];
  modal("Kestrel Studio",list.map(r=>typeof r==="string"?`<h3>${r}</h3>`:`<div class="row"><span>${r[0]}</span><span class="key">${r[1]}</span></div>`).join("")+
    "<h3>Local files</h3><p>Drop a self-contained GLB, glTF or OBJ into a 3D scene. Drop a PNG or JPEG into a 2D scene, or a WAV into either. Save keeps scene data and embedded assets. Export makes an offline browser game.</p>"+
    "<p>Use Levels to add scenes, change the play order or edit a different level. Save downloads a complete game JSON. Export creates one HTML file. Press Enter to advance after a win.</p>"+
    "<p>Studio keeps the last edited project under 2 million characters in local browser storage when available. Save a copy before closing.</p>",
    [["Done",()=>true,"primary"]]);
}
