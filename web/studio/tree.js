// Tree rows are rebuilt on document changes, never on a frame tick.
const folded=new Set();
let rootClosed=false, treeDrag=0;
const symbols={world:"sun",mesh:"box",sprite:"image",asset:"file",light:"lamp",player:"user",agent:"bot",tiles:"grid",terrain:"terrain",ground:"magnet",audio:"volume",
  trigger:"bolt",receiver:"magnet",objective:"diamond",label:"file",pickup:"diamond",hazard:"warning",group:"folder",script:"code",body:"box",motion:"rotate",blocker:"magnet",animation:"diamond",particles:"bolt",animator:"play",sheet:"image"};
function kind(n){
  return ["world","light","player","agent","trigger","receiver","pickup","hazard","label","objective","tiles","terrain","asset","sprite","mesh","body","script","particles","audio"]
    .find(k=>n.components[k])||"group";
}
function rebuildTree(reset=false) {
  const tree=$("tree"), old=tree.scrollTop;
  byId=new Map();children=new Map();
  for(const n of state.scene.nodes) {
    byId.set(n.id,n);
    if(!children.has(n.parent))children.set(n.parent,[]);
    children.get(n.parent).push(n);
  }
  if(reset) {
    folded.clear();rootClosed=false;
    for(const [id,kids] of children)if(id && kids.length>2)folded.add(id);
    $("find-node").value="";
  }
  $("count").textContent=String(byId.size);
  const q=$("find-node").value.trim().toLowerCase();
  const root=`<div class="node root" role="treeitem" aria-expanded="${!rootClosed}" data-id="0" style="--depth:0">
    <button class="fold" title="Toggle scene">${icon(rootClosed?"right":"down")}</button>
    ${icon("layers")}<span class="node-name">${escapeText(state.scene.name)}</span></div>`;
  const rows=[];
  function row(n,depth) {
    const k=kind(n),hidden=folded.has(n.id),kids=children.get(n.id);
    const active=state.selected===n.id;
    rows.push(`<div draggable="true" role="treeitem" tabindex="0" aria-selected="${active}" ${kids?'aria-expanded="'+!hidden+'"':""}
      class="node${active?" active":""}${n.visible?"":" off"}" data-id="${n.id}" style="--depth:${Math.min(depth,8)}">
      <button tabindex="-1" class="fold" ${!kids||q?"disabled":""} title="Toggle children">${icon(hidden?"right":"down")}</button>
      ${icon(symbols[k],"kind-"+k)}<span class="node-name" title="${escapeText(n.name)} · #${n.id}">${escapeText(n.name||"Untitled")}</span>
      <button class="eye" title="${n.visible?"Hide":"Show"} ${escapeText(n.name)}">${icon(n.visible?"eye":"hidden")}</button></div>`);
    if(!q && !hidden && kids)for(const child of kids)row(child,depth+1);
  }
  if(q) {
    for(const n of byId.values())if((n.name+" "+Object.keys(n.components).join(" ")+" "+(n.components.mesh?.shape||n.components.sprite?.shape||"")+" #"+n.id).toLowerCase().includes(q))row(n,0);
    if(!rows.length)rows.push('<p class="empty">No matching nodes</p>');
  } else if(!rootClosed) {
    for(const n of children.get(null)||[])row(n,1);
  }
  tree.innerHTML=root+rows.join("");
  tree.scrollTop=reset?0:old;
}
function revealSelection() {
  let n=current(), redraw=false;
  if(!n)return;
  if(rootClosed){rootClosed=false;redraw=true;}
  while(n?.parent){redraw=folded.delete(n.parent)||redraw;n=byId.get(n.parent);}
  const query=`.node[data-id="${state.selected}"]`;
  if($("find-node").value&&!$("tree").querySelector(query)){$("find-node").value="";redraw=true;}
  if(redraw)rebuildTree();
  for (const row of all(".node.active",$("tree"))){row.classList.remove("active");row.setAttribute("aria-selected","false");}
  const row=$("tree").querySelector(query);
  if(row){row.classList.add("active");row.setAttribute("aria-selected","true");row.scrollIntoView({block:"nearest"});}
}
function duplicateNode(n=current()){
  if(!n)return;
  let next=state.scene.next_id;
  const ops=[];
  function copy(source,parent,root){
    const node=structuredClone(source);
    node.id=next++;node.parent=parent;
    if(root){node.name+=" copy";node.translation[0]+=0.75;}
    ops.push({op:"add",node});
    for(const child of children.get(source.id)||[])copy(child,node.id,false);
  }
  copy(n,n.parent,true);
  return change(ops,ops[0].node.id);
}
function removeNode(n=current()){if(n)return nodeOp(n.id,"remove");}
function addEmpty(parent=null, name="Empty", components={}) {
  const node={id:state.scene.next_id,name,parent,components};
  if(!parent && components.light)node.translation=[0,3,0];
  return change([{op:"add",node}],node.id);
}
function addMenu(anchor) {
  const choices=[
    ["folder","Empty node",()=>addEmpty()],
    ["tree","Child of selection",()=>addEmpty(state.selected),null,!current()],
    ["bolt","Particle emitter",()=>addEmpty(null,"Particle emitter",{particles:{preset:"flame"}})],
    ["volume","Audio source",()=>addEmpty(null,"Audio source",{audio:{}})],
    !state.two?["lamp","Point light",()=>addEmpty(null,"Point light",{light:{}})]:["grid",boardNode()?"Paint tiles":"Tile layer",openTiles],
    ["library",state.two?"Sprite library":"Model library",()=>{setTab("assets");$("find-asset").focus();}],
    ["import","Import asset",()=>$("import-file").click()],
    null,"Quick add"
  ];
  if(!state.two)choices.splice(3,0,["terrain",terrainNode()?"Sculpt terrain":"New terrain",openTerrain]);
  for(const key of (state.two?["rect","disc","star","ship"]:["cube","sphere","plane","cylinder","cone","capsule"]))
    choices.push([state.two?"image":"box",pretty(key),()=>spawn(key)]);
  menu(anchor,choices);
}
function nodeMenu(anchor,n=current()) {
  if(!n){addMenu(anchor);return;}
  menu(anchor,[
    ["focus","Frame selection",()=>send("focus",{id:n.id}),"F"],
    ["file","Rename",()=>askName("Rename node",n.name,name=>nodeOp(n.id,"rename",{name})),"F2"],
    ["duplicate","Duplicate",()=>duplicateNode(n),"Ctrl D"],
    ["layers","Create prefab",()=>capturePrefab(n)],
    ["save","Save prefab…",()=>capturePrefab(n,true)],
    ["tree","Add child",()=>addEmpty(n.id)],
    ["layers","Move to scene root",()=>nodeOp(n.id,"reparent",{parent:null}),null,!n.parent],
    [n.visible?"hidden":"eye",n.visible?"Hide":"Show",()=>nodeOp(n.id,"set_visible",{visible:!n.visible})],
    ["code","Node JSON",()=>rawNode(n)],null,
    ["trash","Delete subtree",()=>removeNode(n),"Del"]
  ]);
}
function treeMenu(anchor) {
  menu(anchor,[
    ["add","Add a node",()=>addMenu(anchor)],
    ["down","Expand all",()=>{folded.clear();rootClosed=false;rebuildTree();}],
    ["right","Collapse groups",()=>{for(const id of children.keys())if(id)folded.add(id);rebuildTree();}],
    ["file","Rename scene",renameScene],["save",levelBook?"Save game":"Save scene",saveScene,"Ctrl S"]
  ]);
}
$("find-node").oninput=()=>rebuildTree();
$("tree").onclick=e=>{
  const row=e.target.closest(".node");
  if(!row)return;
  const id=+row.dataset.id;
  if(e.target.closest(".fold")){
    if(!id)rootClosed=!rootClosed;
    else if(!folded.delete(id))folded.add(id);
    rebuildTree();
  } else if(e.target.closest(".eye")){
    attempt(()=>nodeOp(id,"set_visible",{visible:!byId.get(id).visible}));
  } else {
    selectNode(id||null);
    if(id && innerWidth<=980)$("workspace").classList.remove("left");
  }
};
$("tree").ondblclick=e=>{
  const row=e.target.closest(".node");
  if(row&&!e.target.closest("button")) {
    if(+row.dataset.id)send("focus",{id:+row.dataset.id});
    else camera("home");
  }
};
$("tree").oncontextmenu=e=>{
  e.preventDefault();
  const id=+e.target.closest(".node")?.dataset.id;
  const anchor={left:e.clientX,top:e.clientY,bottom:e.clientY};
  if(id){selectNode(id);nodeMenu(anchor,byId.get(id));}
  else treeMenu(anchor);
};
$("tree").onkeydown=e=>{
  const row=e.target.closest(".node");
  if(!row||e.target!==row)return;
  if(e.key==="Enter"){selectNode(+row.dataset.id);e.preventDefault();}
  if(["ArrowDown","ArrowUp"].includes(e.key)){
    const target=e.key==="ArrowUp"?row.previousElementSibling:row.nextElementSibling;
    if(target?.dataset.id){target.focus();selectNode(+target.dataset.id);}
    e.preventDefault();
  }
};
$("tree").ondragstart=e=>{
  treeDrag=+e.target.closest(".node")?.dataset.id||0;
  if(!treeDrag){e.preventDefault();return;}
  e.dataTransfer.effectAllowed="move";e.dataTransfer.setData("application/x-kestrel-node",String(treeDrag));
};
$("tree").ondragover=e=>{
  if(!treeDrag)return;
  e.preventDefault();
  $("tree").querySelector(".target")?.classList.remove("target");
  e.target.closest(".node")?.classList.add("target");
};
$("tree").ondragend=()=>{treeDrag=0;$("tree").querySelector(".target")?.classList.remove("target");};
$("tree").ondrop=e=>{
  if(!treeDrag)return;
  e.preventDefault();e.stopPropagation();
  const id=treeDrag,parent=+e.target.closest(".node")?.dataset.id||null;
  $("tree").ondragend();
  if(parent!==id)attempt(()=>nodeOp(id,"reparent",{parent}));
};
