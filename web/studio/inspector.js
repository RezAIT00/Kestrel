// Defaults mirror kestrel-project. Materializing a control leaves unspecified
// fields alone, so changing one setting doesn't overwrite other component data.
const defaults={
  animator:{clip:0,playback:"loop",speed:1,offset:0,playing:true,blend_clip:null,blend:0},
  sheet:{columns:1,rows:1,first:0,frames:0,fps:10,playback:"loop",flip_x:false,flip_y:false,pixel_art:true},
  audio:{clip:"click",trigger:"start",volume:.65,pitch:1,pan:0,spatial:false,near:1,far:18,own_events:false,enabled:true},
  particles:{preset:"flame",rate:46,lifetime:1.1,speed:1.25,radius:.12,size:.42,gravity:-.5,spread:14,seed:42,offset:[0,0,0],color:"#ffd676",fade:"#f05021",opacity:.82,local:false,additive:true,enabled:true},
  terrain:{preset:"meadow",seed:42,cells:64,spacing:1,frequency:2.4,height_scale:.65,erosion:1,skirt:5,water:true,water_level:0,foliage:.25},
  ground:{align:false},
  mesh:{shape:"cube",color:"#ffffff",metallic:0,roughness:.72,opacity:1,glow:0,unlit:false,cast:true,receive:true},
  sprite:{shape:"rect",color:"#ffffff",opacity:1,layer:0},
  light:{color:"#ffffff",intensity:12,range:8},
  motion:{spin:[0,0,0],bob:0,rate:2,phase:0},
  body:{kind:"dynamic",shape:"box",mass:1,friction:.6,restitution:.32,velocity:[0,0,0],angular_velocity:[0,0,0],gravity_scale:1,sensor:false},
  player:{movement:"free",speed:4,radius:.3,bounds:[-10,-10,10,10],face_direction:true,jump_speed:10,acceleration:48,fall_speed:21,height:1.8,eye_height:1.59,step_height:.32,ground_snap:.26,max_slope:46,view_yaw:0,view_pitch:0,view_fov:69,view_distance:0,respawn_y:-12},
  agent:{behavior:"follow",speed:2.6,radius:2,distance:1.3},
  pickup:{radius:.55,value:1},hazard:{radius:.5,penalty:1},blocker:{radius:.55,half_extents:[0,0]},
  trigger:{channel:1,mode:"latch",radius:.72,requires:0,min_collected:0,action:false},
  receiver:{channel:1,show_when_on:true},
  objective:{channel:0,collect_all:true,max_hits:0,limit_ticks:0,survive:false,win:"ALL SIGNALS FOUND",lose:"TRY AGAIN",show_counter:true,show_hints:true},
  label:{text:"SCORE {score}",anchor:"top",offset:[0,0],size:2,color:"#ffffff",panel:true},
  world:{mode:"3d",sky:"#7ab7e2",horizon:"#e6f3f1",ambient:"#8795ac",sun:"#ffebcb",strength:3.4,
    sun_direction:[.52,-1,-.47],shadows:true,fog:0,target:[0,0,0],yaw:32,pitch:30,distance:21,span:0,width:0,portrait_width:0,gravity:9.81,stars:false,grid:false,
    follow:false,follow_offset:[0,0,0],damping:8,radar:false,mountains:false,
    bloom:0,threshold:.68,exposure:0,saturation:1,contrast:1,vignette:0,fringe:0,pixel_size:1},
  script:{params:Array(8).fill(0)}
};
const titles={world:"Environment",mesh:"Mesh renderer",sprite:"Sprite renderer",light:"Point light",motion:"Motion",particles:"Particle emitter",audio:"Audio source",
  body:"Rigid body",player:"Player controller",agent:"AI agent",pickup:"Pickup",hazard:"Hazard",blocker:"Obstacle",terrain:"Terrain",ground:"Follow terrain",animator:"Model animation",sheet:"Sprite sheet",
  trigger:"Trigger zone",receiver:"Signal receiver",objective:"Level objective",label:"Text label",
  script:"Rust script",asset:"Imported asset",transform:"Transform",animation:"Animation",tiles:"Tile layer"};
const labels={half_extents:"Box half size",show_when_on:"Show if active",min_collected:"Min pickups",action:"Needs action",collect_all:"All pickups",max_hits:"Hit limit",limit_ticks:"Time (ticks)",show_counter:"Counter",show_hints:"Controls",cast:"Cast shadows",receive:"Receive shadows",angular_velocity:"Spin",translation:"Position",rotation:"Rotation",scale:"Scale",
  gravity_scale:"Gravity scale",face_direction:"Face motion",sun_direction:"Sun direction",spin:"Spin (rad/s)",layer:"Layer",span:"Ortho span"};
const collapsed=new Set(), drafts=new Map();
const deg=180/Math.PI;
function euler([x,y,z,w]){
  const s=clamp(2*(x*z+w*y),-1,1);
  const regular=Math.abs(s)<.9999999;
  return [(regular?Math.atan2(2*(w*x-y*z),1-2*(x*x+y*y)):Math.atan2(2*(x*w+y*z),1-2*(x*x+z*z)))*deg,
    Math.asin(s)*deg, regular? Math.atan2(2*(w*z-x*y),1-2*(y*y+z*z))*deg:0];
}
function quaternion(angles){
  const [a,b,c]=angles.map(x=>Math.cos(x/deg/2)),[d,e,f]=angles.map(x=>Math.sin(x/deg/2));
  return [d*b*c+a*e*f,a*e*c-d*b*f,a*b*f+d*e*c,a*b*c-d*e*f];
}
function choices(key,prop){
  if(key==="material"&&prop==="alpha")return ["opaque","mask","blend"];
  if(key==="trigger"&&prop==="mode")return ["latch","toggle","hold"];
  if(key==="label"&&prop==="anchor")return ["top","top_left","top_right","bottom","bottom_left","bottom_right","center","world"];
  if(prop==="playback")return ["loop","once","ping_pong"];
  if(key==="audio" && prop==="clip")return ["click","impact","laser"];
  if(key==="audio" && prop==="trigger")return ["start","loop","pickup","hurt","ping","activate","failed","complete"];
  if(prop==="preset"&&key==="particles")return Object.keys(schema?.particle_presets||{flame:{}});
  if(prop==="preset"&&key==="terrain")return ["meadow","alpine","archipelago","badlands"];
  if(prop==="movement")return state.two?["free","platform"]:["free","walk"];
  if(prop==="shape")return key==="body"?(state.two?["box","sphere"]:["box","sphere","capsule","plane"]):
    key==="mesh"?schema?.shapes:schema?.sprites;
  return {kind:["fixed","dynamic","kinematic"],behavior:["follow","flee","patrol","hunt"],mode:["2d","3d"]}[prop];
}
function field(key,prop,value) {
  const label=labels[prop]||pretty(prop);
  const attrs=`data-key="${key}" data-prop="${prop}"`;
  const list=choices(key,prop);
  let control;
  if(key==="label"&&prop==="text"){
    return '<textarea aria-label="Label text" rows="3" maxlength="256" '+attrs+'>'+escapeText(value)+'</textarea>';
  } else if(key==="animator"&&(prop==="clip"||prop==="blend_clip")){
    const clips=state.media?.[state.selected]?.clips||[];
    const rest=prop==="blend_clip"?'<option value="">Bind pose</option>':"";
    const names=clips.map((c,i)=>`<option value="${i}" ${value===i?"selected":""}>${escapeText(c.name||"Clip "+(i+1))} · ${num(c.duration)} s</option>`).join("");
    control=`<select aria-label="${label}" ${attrs}>${rest}${names}</select>`;
  } else if(Array.isArray(value)){
    const vector=value.map((v,i)=>`<label class="axis"><b>${"XYZW"[i]}</b><input type="number" ${attrs} data-axis="${i}" step="${prop==="rotation"?1:.1}" value="${num(v)}" aria-label="${label} ${"XYZW"[i]}"></label>`).join("");
    control=`<div class="axes">${vector}</div>`;
  } else if(typeof value==="boolean"){
    control=`<input aria-label="${label}" type="checkbox" ${attrs} ${value?"checked":""}>`;
  } else if(typeof value==="number"){
    control=`<input aria-label="${label}" type="number" ${attrs} step="${["value","layer","penalty","pixel_size","seed","cells","erosion","columns","rows","first","frames","channel","requires","min_collected","max_hits","limit_ticks"].includes(prop)?1:.05}" value="${num(value)}">`;
  } else if(list) {
    control=`<select aria-label="${label}" ${attrs}>${list.map(k=>`<option value="${k}" ${value===k?"selected":""}>${pretty(k)}</option>`).join("")}</select>`;
  } else if(!["text","win","lose"].includes(prop)&&/^#?[\da-f]{6}$/i.test(value)) {
    const color="#"+value.replace(/^#/,"");
    control=`<div class="swatch"><input aria-label="${label} picker" type="color" ${attrs} value="${color}"><input aria-label="${label}" type="text" ${attrs} value="${color}" maxlength="7" spellcheck="false"></div>`;
  } else {
    control=`<input aria-label="${label}" type="text" ${attrs} value="${escapeText(value)}">`;
  }
  return `<div class="field"><span title="${label}${prop==="rotation"?" · XYZ degrees":""}">${label}</span>${control}</div>`;
}
function section(key,fields){
  const sym=key==="transform"?"move":symbols[key]||"code";
  const reset=key==="transform";
  const title=Object.hasOwn(titles,key)?titles[key]:pretty(key);
  return `<details data-section="${escapeText(key)}" ${collapsed.has(key)?"":"open"}>
    <summary>${icon("right")}${icon(typeof sym==="string"?sym:"code")}<h3>${escapeText(title)}</h3><span class="grow"></span>
    <button title="${reset?"Reset transform":"Remove component"}" data-edit="${reset?"reset":"remove"}">${icon(reset?"rotate":"minus")}</button></summary>
    <div class="fields">${fields}</div></details>`;
}
function renderInspector(reset=false) {
  const props=$("properties"),n=current();
  const scroll=reset?0:props.scrollTop;
  const active=document.activeElement;
  const restore=!reset && props.contains(active) ? {key:active.dataset.key,prop:active.dataset.prop,axis:active.dataset.axis,type:active.type,id:active.id}:null;
  if(!n){
    props.innerHTML='<p class="empty">Select a node in the scene or viewport to edit its properties.</p><button data-action="add" class="add-component">'+icon("add")+'Add node</button>';
    return;
  }
  const k=kind(n);
  let html=`<div class="node-title row"><i class="kind-${k}">${icon(symbols[k])}</i>
    <input id="node-name" aria-label="Node name" type="text" value="${escapeText(n.name)}" spellcheck="false">
    <input type="checkbox" title="Visible" aria-label="Visible" id="node-visible" ${n.visible?"checked":""}></div>`;
  html+=section("transform",field("transform","translation",n.translation)+field("transform","rotation",euler(n.rotation))+field("transform","scale",n.scale));
  const order=["world","mesh","asset","material","animator","sprite","sheet","light","particles","audio","animation","motion","body","player","agent","pickup","hazard","blocker","trigger","receiver","objective","label","script"];
  const keys=Object.keys(n.components).sort((a,b)=>order.indexOf(a)-order.indexOf(b));
  for(const key of keys){
    const c=n.components[key];
    let fields;
    if(key==="material"){
      fields=materialPanel(n);
    } else if(key==="mesh"&&n.components.material){
      fields=field("mesh","shape",c.shape||"cube");
    } else if(key==="script"){
      fields=rustFields(n,c);
    } else if(key==="animation"){
      fields=`<span class="file-note">${c.keys.length} keys · ${c.frames||120} frames · ${pretty(c.playback||"loop")}</span><button class="subtle" data-tab="timeline">${icon("diamond")}Open timeline</button>`;
    } else if(key==="tiles"){
      fields=`<span class="file-note">${c.rows[0].length} × ${c.rows.length} cells · ${c.tile_size??1} units each</span>
        <button class="subtle" data-action="paint">${icon("grid")}Paint tiles</button><button data-edit="custom">Edit map data</button>`;
    } else if(key==="asset"){
      fields=`<span class="file-note">${escapeText(c.format.toUpperCase())} · ${Math.ceil(c.data.length*.75/1024)} KiB embedded</span>`;
      const info=state.media?.[n.id];
      if(info?.kind==="model"){
        fields+=`<span class="help">${info.triangles.toLocaleString()} triangles · ${info.skins} skins · ${info.clips.length} clips</span>`;
        if(info.clips.length&&!n.components.animator)fields+='<button class="subtle" data-edit="animator">Edit model animation</button>';
      }else if(info?.kind==="image"){
        fields+=`<span class="help">${info.width} × ${info.height} pixels</span>`;
        if(!n.components.sheet)fields+='<button class="subtle" data-edit="sheet">Set up sprite sheet</button>';
      }
    } else if(Object.hasOwn(defaults,key)){
      const base=key==="particles"?schema?.particle_presets?.[c.preset||"flame"]||defaults[key]:defaults[key];
      const isWalk=key==="player"&&c.movement==="walk";
      const walkProps=["height","eye_height","step_height","ground_snap","max_slope","view_yaw","view_pitch","view_fov","view_distance","respawn_y"];
      fields=Object.keys(defaults[key]).filter(prop=>!(key==="player"&&!isWalk&&walkProps.includes(prop))&& !(prop==="portrait_width"&&!state.two)&&!(key==="sprite"&&prop==="shape"&&n.components.asset) && !(key==="audio"&&prop==="clip"&&c.clip==="wav"))
        .map(prop=>(isWalk&&prop==="height"?'<h3 style="margin-block:8px 3px">Walking capsule</h3>':isWalk&&prop==="view_yaw"?'<h3 style="margin-block:8px 3px">Play camera</h3>':prop==="bloom"?'<h3 style="margin-block:8px 3px">Post-processing</h3>':"")+field(key,prop,c[prop]??base[prop])).join("");
      if(isWalk)fields+='<span class="help">Place the origin at the feet. Use fixed rigid bodies for stairs and walls. Set View distance to zero for first person. Click or drag to look, Space to jump, Enter to pause.</span>';
      if(key==="trigger")fields+='<span class="help">Channels 1–32. Latch stays on, toggle flips on each press and hold follows overlap. Requires 0 means no prerequisite.</span>';
      if(key==="receiver")fields+='<span class="help">Controls visibility and interaction for this whole branch. Clear Show if active for a door that disappears when unlocked.</span>';
      if(key==="objective")fields+='<span class="help">Zero disables an exit channel or limit. The game runs at 60 ticks per second. Enable Survive to require reaching the time limit.</span>';
      if(key==="label")fields+='<span class="help">Use {time}, {remaining}, {lives}, {hits}, {score}, {collected}, {total}, {active} or {signal:1}. World labels follow the node.</span>';
      if(key==="blocker")fields='<button class="subtle" data-edit="block-shape">'+(c.half_extents?.[0]?"Use circle":"Fit box to scale")+'</button>'+fields+'<span class="help">Two positive half sizes select a box in world axes. Use zeros for a circle.</span>';
      if(key==="particles")fields+='<span class="help">Switching presets resets the look. Offset, seed and enabled state are kept.</span>';
      if(key==="animator"||key==="sheet")fields+='<button class="subtle" data-tab="timeline">'+icon("play")+'Preview on timeline</button>';
      if(key==="sheet")fields+='<button class="subtle" data-edit="aspect">Fit frame aspect</button><span class="help">Zero frames plays all remaining cells in row-major order.</span>';
      if(key==="audio"){
        const note=c.clip==="wav"?'<span class="file-note">WAV · '+Math.ceil(c.data.length*.75/1024)+' KiB embedded</span>':"";
        fields=note+'<button class="subtle" data-edit="listen">'+icon("volume")+'Preview sound</button>'+fields+
          '<span class="help">Own events limits a cue to this node. Drop a WAV file to add a new source.</span>';
      }
      if(key==="body"&&state.mode!=="edit"&&(c.kind||"dynamic")==="dynamic")
        fields+=' <button class="subtle" data-edit="impulse">Apply impulse</button>';
      if(key==="terrain")fields='<button data-action="sculpt" class="subtle">'+icon("terrain")+'Sculpt terrain</button>'+fields+
        '<span class="help">'+(c.edits?.length||0)+' brush stamps · one undo step per stroke</span>';
    } else {
      fields=`<pre>${escapeText(JSON.stringify(c,null,2))}</pre><button class="subtle" data-edit="custom">Edit JSON</button>`;
    }
    if((key==="mesh"||key==="asset")&&!n.components.material&&canShade(n))fields=materialButtons(n)+fields;
    html+=section(key,fields);
  }
  props.innerHTML=html+`<button id="add-component" class="add-component" data-action="component">${icon("add")}Add component</button>`;
  if(n.components.material)showSwatch(n);
  for(const d of all("details",props))d.ontoggle=()=>{if(d.open)collapsed.delete(d.dataset.section);else collapsed.add(d.dataset.section);};
  props.scrollTop=scroll;
  if(restore) {
    const match=all("input,select,textarea",props).find(e=>e.type===restore.type&&e.id===restore.id&&e.dataset.key===restore.key&&e.dataset.prop===restore.prop&&e.dataset.axis===restore.axis);
    if(match)match.focus({preventScroll:true});
  }
}
function changeControl(input) {
  const n=current();
  if(!n)return;
  if(input.id==="node-name")return nodeOp(n.id,"rename",{name:input.value.trim()});
  if(input.id==="node-visible")return nodeOp(n.id,"set_visible",{visible:input.checked});
  const {key,prop,axis}=input.dataset;
  if(!key||!prop)return;
  let value=input.type==="checkbox"?input.checked:input.type==="number"?input.valueAsNumber:input.value;
  if(key==="animator"&&["clip","blend_clip"].includes(prop))value=value===""?null:Number(value);
  if(input.type==="number"&&!Number.isFinite(value))throw Error("Enter a finite number");
  if(key==="map")return updateMap(n,prop,value);
  if(key==="objective" && prop==="survive"&&value&&!n.components.objective.limit_ticks){
    return component(n.id,key,{...n.components.objective,survive:true,limit_ticks:1800});
  }
  if(key==="blocker" && prop==="half_extents" && axis!==undefined && value>=0){
    const next=(n.components.blocker.half_extents??[0,0]).slice();
    next[+axis]=value;
    if(!next[1-Number(axis)]||!value)next[1-Number(axis)]=value;
    return component(n.id,key,{...n.components.blocker,half_extents:next});
  }
  if(key==="particles" && prop==="preset"){
    const {offset,seed,enabled}=n.components.particles;
    return component(n.id,key,{preset:value,offset,seed,enabled});
  }
  if(axis!==undefined){
    const source=recording()&&posed?.id===n.id?posed:n;
    const vector=key==="transform"?(prop==="rotation"?euler(source.rotation):source[prop]):n.components[key][prop]??defaults[key][prop];
    const v=vector.slice();v[+axis]=value;value=prop==="rotation"?quaternion(v):v;
  }
  if(key==="transform")return recording()?recordPose({[prop]:value}):nodeOp(n.id,"set_transform",{[prop]:value});
  return component(n.id,key,{...n.components[key],[prop]:value});
}
$("properties").onchange=e=>{
  if(e.target.id==="script-source")return;
  attempt(async()=>{
    try {await changeControl(e.target);}
    catch(err) {renderInspector();throw err;}
  });
};
$("properties").oninput=e=>{
  if(e.target.id==="script-source")editRust(current(),e.target.value);
  if(e.target.type==="color")e.target.nextElementSibling.value=e.target.value;
};
$("properties").onkeydown=e=>{
  if(e.target.id==="script-source"){
    if(e.key==="Enter"&&(e.ctrlKey||e.metaKey)){e.preventDefault();$("properties").querySelector("[data-edit=script]").click();}
    if(e.key==="Tab"){e.preventDefault();const a=e.target;a.setRangeText("    ",a.selectionStart,a.selectionEnd,"end");editRust(current(),a.value);}
  } else if(e.key==="Enter"&&e.target.tagName==="INPUT"){e.preventDefault();e.target.blur();}
  else if(e.key==="Escape"){e.preventDefault();renderInspector(true);focusGame();}
};
$("properties").onclick=e=>{
  const b=e.target.closest("button[data-edit]"),n=current();
  if(!b||!n)return;
  e.preventDefault();
  const key=b.closest("details").dataset.section;
  attempt(async()=>{
    if(b.dataset.edit==="material"||b.dataset.edit.startsWith("mat-"))return materialAction(n,b);
    if(b.dataset.edit==="script"||b.dataset.edit.startsWith("rust-"))return rustAction(n,b);
    switch(b.dataset.edit) {
      case "reset":{
        const values={translation:[0,0,0],rotation:[0,0,0,1],scale:[1,1,1]};
        return recording()?recordPose(values):nodeOp(n.id,"set_transform",values);
      }
      case "block-shape":{
        const shape=n.components.blocker;
        const size=shape.half_extents?.[0]?[0,0]:[Math.abs(n.scale[0])/2,Math.abs(n.scale[state.two?1:2])/2];
        await component(n.id,"blocker",{...shape,half_extents:size});return;
      }
      case "remove":{
        const keys=[key];
        if((key==="mesh"&&!n.components.asset||key==="asset"&&!n.components.mesh)&&n.components.material)keys.push("material");
        if(key==="asset")for(const extra of ["sheet","animator"])if(n.components[extra])keys.push(extra);
        await change(keys.map(key=>({op:"remove_component",id:n.id,key})));
        if(key==="script")drafts.delete(n.id);return;
      }
      case "custom":return customEditor(n,key);
      case "sheet":case "animator":return component(n.id,b.dataset.edit,{});
      case "aspect":{
        const s=n.components.sheet,info=state.media[n.id],scale=n.scale.slice();
        scale[0]=Math.sign(scale[0])*Math.abs(scale[1])*info.width*(s.rows||1)/(info.height*(s.columns||1));
        return nodeOp(n.id,"set_transform",{scale});
      }
      case "listen":return request("preview_sound",{id:n.id});
      case "impulse":return request("impulse",{id:n.id,delta:state.two?[1,-5,0]:[1,5,0]});
    }
  });
};
function customEditor(n,key="") {
  modal(key?"Edit component":"New component",`<input id="component-key" aria-label="Component key" value="${escapeText(key)}" placeholder="Component key" ${key?"disabled":""}>
    <textarea aria-label="Component value" spellcheck="false" id="custom-source">${escapeText(JSON.stringify(n.components[key]??{},null,2))}</textarea>`,[
    ["Cancel",()=>true],["Apply",()=>{
      const name=$("component-key").value.trim();
      if(!name || (!key && (Object.hasOwn(n.components,name)||Object.hasOwn(defaults,name)||name==="asset")))throw Error("Choose a new component key");
      return component(n.id,name,JSON.parse($("custom-source").value));
    },"primary"]
  ]);
}
function componentMenu(button) {
  const n=current();
  if(!n)return;
  const c=n.components;
  const rows=["Components"];
  if(!c.animation)rows.push(["diamond","Animation",async()=>{
    setTab("timeline");await recordPose();
  }]);
  for(const key of Object.keys(defaults)){
    if(key==="material"&&!canShade(n))continue;
    if(key==="objective"&&state.scene.nodes.some(s=>s.components.objective))continue;
    if(key==="receiver"&&(c.body||c.player||c.tiles||c.terrain))continue;
    if(key==="animator"&&!state.media?.[n.id]?.clips?.length || key==="sheet"&&state.media?.[n.id]?.kind!=="image")continue;
    if(key==="terrain" || key==="ground"&&(!terrainNode()||n.parent||c.body||c.terrain))continue;
    if(c.terrain&&["body","mesh","agent","player","motion","script"].includes(key))continue;
    if(Object.hasOwn(c,key)|| (state.two?key==="mesh"||key==="light":key==="sprite") || (key==="world" && state.scene.nodes.some(s=>s.components.world)))continue;
    if(c.asset && key==="mesh")continue;
    rows.push([symbols[key],titles[key],async()=>{
      if(key==="material")return revealMaterial(n,initialMaterial(n));
      collapsed.delete(key);
      const value=key==="script"?await invoke("script_preset",{name:"float"}):key==="world"?{mode:state.two?"2d":"3d"}:key==="motion"?{spin:state.two?[0,0,1]:[0,1,0]}:{};
      await component(n.id,key,value);
      $("properties").querySelector(`[data-section="${key}"]`)?.scrollIntoView({block:"nearest"});
    }]);
  }
  rows.push(null,["code","Custom JSON",()=>customEditor(n)]);
  menu(button,rows);
}
function rawNode(n=current()){
  if(!n)return;
  const data=structuredClone(n);
  if(data.components.script?.wasm)data.components.script.wasm="(compiled Rust omitted)";
  if(data.components.asset)data.components.asset.data="(embedded data omitted)";
  if(data.components.audio?.data)data.components.audio.data="(embedded audio omitted)";
  textDialog("Node #"+n.id,JSON.stringify(data,null,2));
}
