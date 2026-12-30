let swatches=[],paintCode="g";
const boardNode=()=>state.scene.nodes.find(n=>n.components.tiles);
function loadSwatches(e){
  const bytes=atob(e.data),size=e.tile*e.tile*4;
  swatches=e.names.map((name,i)=>{
    const data=new Uint8ClampedArray(size);
    for(let j=0;j<size;j++)data[j]=bytes.charCodeAt(i*size+j);
    return {name,code:e.codes[i],image:new ImageData(data,e.tile,e.tile)};
  });
  if(category==="tiles")drawSwatches();
}
function drawSwatches(){
  const list=$("tiles");
  list.replaceChildren();
  for(const {name,code,image} of swatches){
    const tile=document.createElement("button");
    tile.className="tile swatch-tile";
    tile.dataset.code=code;tile.title=name+("wstl".includes(code)?" · solid":" · walkable");
    tile.innerHTML=`<div class="preview"><canvas></canvas></div><span>${escapeText(name)}</span>`;
    const imageCanvas=tile.querySelector("canvas");
    imageCanvas.width=image.width;imageCanvas.height=image.height;
    imageCanvas.getContext("2d").putImageData(image,0,0);
    tile.onclick=()=>{
      paintCode=code;
      brush(state.brush?.mode==="fill"?"fill":"paint");
    };
    list.append(tile);
  }
  updateBrush();
}
function updateBrush(){
  for(const b of all("[data-brush]"))b.classList.toggle("active",b.dataset.brush===state.brush?.mode);
  for(const b of all(".swatch-tile"))b.classList.toggle("selected",b.dataset.code===state.brush?.tile&&state.brush?.mode!=="erase");
  if(state.brush){
    $("view-status").textContent=pretty(state.brush.mode)+" · "+(state.brush.mode==="erase"?"Empty":swatches.find(s=>s.code===paintCode)?.name||paintCode)+" · Esc to exit";
  }else if(current())$("view-status").textContent=current().name;
}
function brush(name) {
  if(name!=="off"&&!boardNode()){openTiles();return;}
  send("brush",{name,tile:paintCode});
  focusGame();
}
for(const b of all("[data-brush]"))b.onclick=()=>brush(b.dataset.brush);
function openTiles() {
  if(!state.two)throw Error("Open a 2D scene first");
  if(state.mode!=="edit")throw Error("Stop gameplay to edit a tile map");
  const board=boardNode();
  if(!board) {
    modal("New tile layer",`<p>Create a centered map in world units. Water, stone, hedges and lava block movement.</p><br>
      <label class="row">Columns<input type="number" id="new-cols" value="15" min="1" max="256"></label>
      <label class="row">Rows<input type="number" id="new-rows" value="11" min="1" max="256"></label>
      <label class="row">Tile size<input type="number" id="new-size" value="1" step=".1" min=".05" max="256"></label>
      <label class="row">Base<select id="new-base"><option value="g">Grass</option><option value="r">Trail</option><option value=".">Empty</option></select></label>`,
      [["Cancel",()=>true],["Create layer",async()=>{
        const w=+$("new-cols").value,h=+$("new-rows").value,s=+$("new-size").value;
        if(![w,h].every(n=>Number.isInteger(n)&&n>0&&n<=256))throw Error("Choose dimensions from 1 to 256");
        const rows=Array(h).fill($("new-base").value.repeat(w));
        const t=world().target||[0,0,0];
        const node={id:state.scene.next_id,name:"Tile layer",translation:[t[0]-s*w/2,t[1]-s*h/2,0],components:{tiles:{rows,tile_size:s}}};
        await change([{op:"add",node}],node.id);
        openTiles();
      },"primary"]]);
    return;
  }
  if(!board.visible)throw Error("Enable visibility on the tile layer first");
  $("workspace").classList.remove("left","right");
  setTab("assets");category="tiles";renderAssets();
  brush("paint");
}
