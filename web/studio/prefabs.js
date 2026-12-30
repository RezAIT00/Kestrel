// This library stays in memory when switching scenes. Save a prefab file to
// keep it across sessions. No imported script is run to produce a thumbnail.
const prefabs=new Map();
let prefabSerial=0;
function savePrefab(data) {
  download(JSON.stringify(data)+"\n",filename(data.name)+".prefab.json","application/json");
}
function pinPrefab(data) {
  if(data.nodes.length>1024)throw Error("Choose a subtree with up to 1,024 nodes");
  const size=new TextEncoder().encode(JSON.stringify(data)).length;
  if(size>15*1024*1024)throw Error("This prefab exceeds 15 MiB");
  let total=size;
  for(const entry of prefabs.values())total+=entry.size;
  if(total>48*1024*1024)throw Error("Save and remove some session prefabs before adding more");
  const key=String(++prefabSerial);
  prefabs.set(key,{data,size});
  if(state.brush)send("brush",{name:"off"});
  if(state.sculpt)send("sculpt",{name:"off"});
  $("workspace").classList.remove("left","right");
  setTab("assets");category="prefabs";$("find-asset").value="";
  renderAssets();
  log("Prefab added · "+data.name+" · "+data.nodes.length+" nodes");
  toast("Prefab in session library · right-click to save");
}
async function capturePrefab(node,save=false) {
  const prefab=await invoke("prefab",{id:node.id});
  if(save)savePrefab(prefab);
  else pinPrefab(prefab);
}
async function importPrefab(file) {
  if(file.size>15*1024*1024)throw Error("Prefab file exceeds 15 MiB");
  const data=JSON.parse(await file.text());
  pinPrefab(await invoke("read_prefab",{prefab:data}));
}
function instantiate(data,options={}) {
  const base_revision=state.scene.revision;
  return request("instantiate",{base_revision,prefab:data,...options});
}
function prefabMenu(anchor,key) {
  const entry=prefabs.get(key);
  if(!entry)return;
  const data=entry.data;
  menu(anchor,[data.name+" · "+data.nodes.length+" nodes",
    ["add","Add to scene",()=>instantiate(data)],
    ["tree","Add under selection",()=>instantiate(data,{parent:state.selected}),"",!current()],
    ["save","Save prefab",()=>savePrefab(data)],
    null,["trash","Remove from library",()=>{prefabs.delete(key);renderAssets();}]
  ]);
}
function drawPrefabs(query) {
  const list=$("tiles");list.replaceChildren();
  const load=document.createElement("button");
  load.className="tile prefab open-prefab";
  load.innerHTML=`<div class="preview">${icon("folder")}</div><span>Load prefab</span>`;
  load.onclick=()=>$("load-prefab").click();
  list.append(load);
  for(const [key,{data}] of [...prefabs].reverse()) {
    if(!data.name.toLowerCase().includes(query))continue;
    const tile=document.createElement("button");
    tile.className="tile prefab";tile.dataset.prefab=key;tile.draggable=true;
    tile.title=data.name+" · Click to place or right-click for options";
    tile.innerHTML=`<div class="preview">${icon("layers")}<small>${data.nodes.length}</small>
      <b title="Prefab options">${icon("more")}</b></div><span>${escapeText(data.name)}</span>`;
    const style=data.nodes.find(n=>n.components.mesh||n.components.sprite)?.components;
    const shape=style?.mesh?.shape||style?.sprite?.shape;
    const i=atlas?.keys.indexOf(shape)??-1;
    if(i>=0) {
      const c=document.createElement("canvas"),s=atlas.tile;
      c.width=s;c.height=s;
      c.getContext("2d").drawImage(atlas.sheet,i%atlas.cols*s,Math.floor(i/atlas.cols)*s,s,s,0,0,s,s);
      tile.querySelector(".preview").firstElementChild.replaceWith(c);
    }
    tile.onclick=e=>e.target.closest("b")?prefabMenu(tile,key):attempt(()=>instantiate(data));
    tile.oncontextmenu=e=>{e.preventDefault();prefabMenu(tile,key);};
    tile.ondragstart=e=>{
      e.dataTransfer.setData("application/x-kestrel-prefab",key);
      e.dataTransfer.effectAllowed="copy";
    };
    list.append(tile);
  }
  list.scrollLeft=0;
}
$("load-prefab").onchange=e=>{
  const file=e.target.files[0];e.target.value="";
  if(file)attempt(()=>importPrefab(file));
};
