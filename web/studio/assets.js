// The GPU generates one atlas on startup. The 2D canvases only crop it.
let category="all";
const groups={
  all:[], scenery:["lighthouse","cabin","pine","rock","dock","sailboat","cloud","bridge","windmill","crate","flower","buoy"],
  actors:["pilot","drone","crystal"],terrain:["island","sea","meadow","archipelago"],
  industrial:["iris","halo","pylon","conduit","cell","cradle","chevrons"],
  primitives:["cube","sphere","cylinder","cone","plane","torus","capsule"],
  station:["rover","relay","airlock","sentry","cargo","field","bulkhead","deck"],
  space:["ship","orb","asteroid","planet","gate","comet"], shapes:["star","disc","hexagon","rect","scout"]
};
const assetNames={pine:"Pine tree",rect:"Rectangle",pilot:"Pilot",sea:"Ocean",archipelago:"Islets"};
const assetName=shape=>assetNames[shape]||pretty(shape);
const groupName=k=>k==="all"?(state.two?"All sprites":"All models"):pretty(k);
function atlasReady(v) {
  const sheet=document.createElement("canvas");
  sheet.width=v.width;sheet.height=v.height;
  const rgba=new Uint8ClampedArray(v.width*v.height*4),raw=atob(v.data);
  if(rgba.length!==raw.length)throw Error("Invalid library atlas");
  for(let i=0;i<raw.length;i++)rgba[i]=raw.charCodeAt(i);
  sheet.getContext("2d").putImageData(new ImageData(rgba,v.width,v.height),0,0);
  atlas={sheet,keys:v.keys,tile:v.tile,cols:v.width/v.tile};
  renderAssets();
}
function categoryMenu(b) {
  const options=state.two?["all","space","station","shapes","tiles"]:["all","scenery","actors","industrial","terrain","primitives"];
  options.push("prefabs");
  menu(b,options.map(k=>[k===category?"check":"folder",groupName(k),()=>{
    if(k==="tiles")return openTiles();
    if(state.brush)send("brush",{name:"off"});
    category=k;$("find-asset").value="";renderAssets();
  }]));
}
function renderAssets() {
  if(!state || !schema)return;
  const list=$("tiles");
  const q=$("find-asset").value.trim().toLowerCase();
  $("collection").textContent=groupName(category);
  $("assets").classList.toggle("painting",category==="tiles");
  $("brush-controls").hidden=category!=="tiles";
  if(category==="tiles"){drawSwatches();return;}
  if(category==="prefabs"){drawPrefabs(q);return;}
  const keys=state.two?schema.sprites:schema.shapes;
  const order=state.two?[...groups.space,...groups.station,...groups.shapes]:
    ["lighthouse","cabin","pine","sailboat","windmill","rock","crate","pilot","crystal","drone","bridge","dock","flower","buoy","cloud",...groups.primitives,...groups.terrain];
  const items=(category==="all"?[...new Set([...order,...keys])]:groups[category])
    .filter(k=>keys.includes(k)&&(assetName(k).toLowerCase().includes(q)||k.includes(q)));
  list.replaceChildren();
  if(!items.length){list.innerHTML='<div class="empty" style="width:225px">No matching assets</div>';return;}
  for(const shape of items) {
    const tile=document.createElement("button");
    tile.className="tile";tile.draggable=true;tile.dataset.shape=shape;
    tile.title="Add "+assetName(shape)+" · Click or drag into the viewport";
    tile.innerHTML=`<div class="preview"><canvas></canvas></div><span>${assetName(shape)}</span>`;
    if(atlas){
      const i=atlas.keys.indexOf(shape),s=atlas.tile,c=tile.querySelector("canvas");
      c.width=s;c.height=s;
      if(i>=0)c.getContext("2d").drawImage(atlas.sheet,i%atlas.cols*s,Math.floor(i/atlas.cols)*s,s,s,0,0,s,s);
    }
    tile.ondragstart=e=>{
      e.dataTransfer.setData("application/x-kestrel-shape",shape);
      e.dataTransfer.effectAllowed="copy";
    };
    tile.onclick=()=>attempt(()=>spawn(shape));
    list.append(tile);
  }
  list.scrollLeft=0;
}
function spawn(shape,pixel) {
  if(shortScreen.matches){$("center").classList.remove("raised");$("center").classList.add("folded");}
  if(!(state.two?schema.sprites:schema.shapes).includes(shape))throw Error("This model belongs to another scene type");
  const center=world().target||[0,0,0];
  const tints={crystal:"#ff9328",ship:"#68e4df",planet:"#bd9dff",asteroid:"#a396d8",orb:"#65dadd",star:"#ffce49",gate:"#8e7dff",comet:"#ff88a6",scout:"#ff7347"};
  const style={shape,color:tints[shape]||"#ffffff"};
  const node={id:state.scene.next_id,name:assetName(shape),components:{},translation:[center[0],center[1],0]};
  if(state.two)node.components.sprite={...style,layer:5};
  else {
    node.components.mesh=style;
    if(terrainNode()?.visible&&!groups.terrain.includes(shape))node.components.ground={};
    const y=groups.primitives.includes(shape)&&shape!=="plane"?.5:({crystal:.7,cloud:3,drone:1.2,crate:.5,sea:-.6}[shape]||0);
    node.translation=[center[0],y,center[2]];
  }
  if(pixel)return request("place",{pixel,node});
  return change([{op:"add",node}],node.id);
}
$("find-asset").oninput=renderAssets;
$("tiles").onwheel=e=>{
  const row=$("tiles");
  if(row.scrollWidth>row.clientWidth && Math.abs(e.deltaY)>Math.abs(e.deltaX)){
    row.scrollLeft+=e.deltaY;e.preventDefault();
  }
};
window.addEventListener("dragover",e=>{
  if(!e.dataTransfer)return;
  const files=e.dataTransfer.types.includes("Files");
  const asset=e.dataTransfer.types.includes("application/x-kestrel-shape")||e.dataTransfer.types.includes("application/x-kestrel-prefab");
  if(files || (asset && $("screen").contains(e.target))) {
    e.preventDefault();e.stopPropagation();e.dataTransfer.dropEffect="copy";
    $("drop-hint").textContent=files?"Drop to import":"Drop to place";
    $("drop-hint").hidden=false;
  }
},true);
window.addEventListener("dragleave",e=>{if(!e.relatedTarget||!$("screen").contains(e.relatedTarget))$("drop-hint").hidden=true;});
window.addEventListener("dragend",()=>$("drop-hint").hidden=true);
window.addEventListener("drop",e=>{
  $("drop-hint").hidden=true;
  if(treeDrag)return;
  e.preventDefault();e.stopPropagation();
  const files=e.dataTransfer.files;
  if(files.length){attempt(()=>openFile(files[0]));return;}
  const shape=e.dataTransfer.getData("application/x-kestrel-shape");
  const prefab=prefabs.get(e.dataTransfer.getData("application/x-kestrel-prefab"));
  if(prefab&&$("screen").contains(e.target)) {
    const r=screenCanvas.getBoundingClientRect();
    attempt(()=>instantiate(prefab.data,{pixel:[(e.clientX-r.left)*screenCanvas.width/r.width,(e.clientY-r.top)*screenCanvas.height/r.height]}));
    return;
  }
  if(shape&&$("screen").contains(e.target)) {
    const r=screenCanvas.getBoundingClientRect();
    attempt(()=>spawn(shape,[(e.clientX-r.left)*screenCanvas.width/r.width,(e.clientY-r.top)*screenCanvas.height/r.height]));
  }
},true);
