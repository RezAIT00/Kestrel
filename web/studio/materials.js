// A material is a self-contained override, so prefabs and exported games
// preserve it even after the original image files have moved.
const materialDefaults={
  color:"#ffffff",metallic:0,roughness:.72,emission_color:"#ffffff",glow:0,
  normal_scale:1,uv_scale:[1,1],uv_offset:[0,0],opacity:1,alpha:"opaque",cutoff:.5,
  double_sided:false,unlit:false,cast:true,receive:true
};
defaults.material=materialDefaults;
symbols.material="diamond";
titles.material="Material";
Object.assign(labels,{uv_scale:"UV scale",uv_offset:"UV offset",normal_scale:"Normal scale",
  double_sided:"Two-sided",emission_color:"Emission",pixel_art:"Nearest",alpha:"Alpha mode",cutoff:"Alpha cutoff"});
const materialMaps={pattern:"none",seed:1,repeat:true,pixel_art:false};
const mapTypes=[
  ["albedo","Base color","Color with optional alpha"],
  ["normal","Normal","Tangent-space normal, +Y up"],
  ["metal_rough","Metal / rough","Blue is metallic. Green is roughness."],
  ["emission","Emission","Multiplies emission color and glow"],
  ["occlusion","Occlusion","Red controls indirect lighting"]
];
const finishes={
  none:{},checker:{roughness:.9},
  panel:{metallic:1,roughness:.62,glow:1.8,emission_color:"#52dcff"},
  brick:{roughness:1},wood:{roughness:.83},
  basalt:{roughness:.94,metallic:.18},carbon:{roughness:.63,metallic:.88}
};
const finishLabels={none:"Plain",checker:"Checker",panel:"Alloy panels",brick:"Brick",wood:"Oak",basalt:"Basalt",carbon:"Carbon"};
let copiedMaterial=null;
function canShade(n) {
  return !state.two && (n.components.mesh || state.media?.[n.id]?.kind==="model");
}
function initialMaterial(n) {
  const mesh=n.components.mesh||{},output={};
  for(const k of ["color","roughness","metallic","opacity","unlit","cast","receive","glow"]){
    if(mesh[k]!==undefined)output[k]=mesh[k];
  }
  if(mesh.glow)output.emission_color=mesh.color||"#ffffff";
  if(mesh.opacity<1)output.alpha="blend";
  return output;
}
function materialButtons(n) {
  return `<div class="mat-actions">
    <button class="subtle" data-edit="material">${icon("diamond")}Edit material</button>
    <button class="subtle mat-mini" data-edit="mat-open" title="Load material" aria-label="Load material">${icon("folder")}</button>
    ${copiedMaterial?'<button class="subtle mat-mini" data-edit="mat-paste" title="Paste material" aria-label="Paste material">'+icon("copy")+'</button>':""}
  </div>`;
}
function materialPanel(n) {
  const c=n.components.material, maps={...materialMaps,...c.maps};
  const options=Object.keys(finishes).map(k=>`<option value="${k}" ${maps.pattern===k?"selected":""}>${finishLabels[k]}</option>`).join("");
  const slots=mapTypes.map(([k,label,help])=>{
    const image=maps[k],filled=Boolean(image);
    const swatch=filled?`<img alt="" src="data:image/${image.format==="png"?"png":"jpeg"};base64,${image.data}">`:icon("image");
    const action=filled?`<button data-edit="mat-clear" data-slot="${k}" title="Remove ${label}" aria-label="Remove ${label}">${icon("minus")}</button>`:"";
    return `<div class="mat-map" data-map="${k}">
      <button type="button" data-edit="mat-assign" data-slot="${k}" title="${help}" aria-label="Choose ${label} texture">
        ${swatch}<span>${label}</span><small>${filled?"Image":maps.pattern==="none"?"Add":"Generated"}</small>
      </button>${action}</div>`;
  }).join("");
  const values=keys=>keys.map(prop=>field("material",prop,c[prop]??materialDefaults[prop])).join("");
  const settings=keys=>keys.map(prop=>field("map",prop,maps[prop])).join("");
  return `<div class="mat-top">
    <canvas id="material-preview" width="104" height="104" aria-label="Material sphere preview" title="Approximate material under neutral light"></canvas>
    <div><label for="mat-pattern">Surface preset</label>
      <select id="mat-pattern" data-key="map" data-prop="pattern">${options}</select>
      <small id="mat-info">Preparing preview</small></div>
    </div>
    <div class="mat-actions">
      <button class="subtle" data-edit="mat-copy" title="Copy to this Studio session">${icon("copy")}Copy</button>
      <button class="subtle mat-mini" data-edit="mat-paste" title="Paste material" aria-label="Paste material" ${copiedMaterial?"":"disabled"}>${icon("file")}</button>
      <button class="subtle mat-mini" data-edit="mat-open" title="Load material" aria-label="Load material">${icon("folder")}</button>
      <button class="subtle mat-mini" data-edit="mat-save" title="Save material" aria-label="Save material">${icon("save")}</button>
    </div>
    ${values(["color","metallic","roughness","emission_color","glow","normal_scale"])}
    <h3 class="mat-heading">Texture maps</h3>
    <div class="mat-slots">${slots}</div>
    ${maps.pattern!=="none"?settings(["seed"]):""}
    ${values(["uv_scale","uv_offset"])}
    ${settings(["repeat","pixel_art"])}
    <span class="help" id="map-warning" hidden></span>
    <h3 class="mat-heading">Rendering</h3>
    ${values(["alpha",...((c.alpha||"opaque")==="mask"?["cutoff"]:[]),"opacity","double_sided","unlit","cast","receive"])}
    <span class="help">${n.components.asset?"All parts use this material. ":""}Remove this component to restore the source appearance.</span>`;
}
function showSwatch(n) {
  const canvas=$("material-preview");
  if(!canvas)return;
  invoke("swatch",{id:n.id}).then(preview=>{
    if(!canvas.isConnected || current()?.id!==n.id)return;
    const raw=Uint8ClampedArray.from(atob(preview.rgba),ch=>ch.charCodeAt(0));
    canvas.getContext("2d").putImageData(new ImageData(raw,preview.size,preview.size),0,0);
    const num=preview.slots.filter(Boolean).length;
    $("mat-info").textContent=num?num+(num===1?" map":" maps")+" · "+(preview.texels/262144).toFixed(2)+" MiB":"Solid color";
    let cannotRepeat=false;
    preview.slots.forEach((size,i)=>{
      if(!size)return;
      const [w,h]=size,tag=document.querySelector(`[data-map="${mapTypes[i][0]}"] small`);
      if(tag)tag.textContent=w+"×"+h;
      if((w&(w-1))||(h&(h-1)))cannotRepeat=true;
    });
    if(cannotRepeat && n.components.material.maps?.repeat!==false){
      $("map-warning").textContent="WebGL 1 clamps images with non-power-of-two dimensions. Use sizes like 256 × 512 to repeat.";
      $("map-warning").hidden=false;
    }
  }).catch(err=>{if(canvas.isConnected)$("mat-info").textContent=err.message;});
}
async function revealMaterial(n,style) {
  collapsed.delete("material");
  await component(n.id,"material",style);
  document.querySelector('[data-section="material"]')?.scrollIntoView({block:"start"});
}
function updateMap(n,key,value) {
  const c=n.components.material,maps={...c.maps,[key]:value};
  if(value==null)delete maps[key];
  if(key==="pattern"){
    const next={...c,maps,color:"#ffffff",metallic:0,roughness:.72,glow:0,emission_color:"#ffffff",...finishes[value]};
    return component(n.id,"material",next);
  }
  return component(n.id,"material",{...c,maps});
}
async function loadMaterialFile(n,slot,file,revision) {
  if(!file)return;
  if(file.size>12*1024*1024)throw Error("Material file exceeds 12 MiB");
  const check=()=>{if(state.scene.revision!==revision||current()!==n)throw Error("The selection changed. Choose the file again.");};
  if(slot){
    const format=file.name.split(".").at(-1).toLowerCase();
    if(!["jpg","jpeg","png"].includes(format))throw Error("Choose a PNG or JPEG texture");
    const data=base64(new Uint8Array(await file.arrayBuffer()));
    check();
    return updateMap(n,slot,{format,data});
  }
  const value=JSON.parse((await file.text()).replace(/^\uFEFF/,""));
  if(value?.version!==1 || !value.material || typeof value.material!=="object" || Array.isArray(value.material))
    throw Error("Expected a Kestrel material file");
  check();
  return revealMaterial(n,value.material);
}
function materialAction(n,b) {
  const op=b.dataset.edit,slot=b.dataset.slot;
  switch(op) {
    case "material":return revealMaterial(n,initialMaterial(n));
    case "mat-copy":
      copiedMaterial=structuredClone(n.components.material);
      $("properties").querySelector('[data-edit="mat-paste"]').disabled=false;
      toast("Material copied");return;
    case "mat-paste":if(copiedMaterial)return revealMaterial(n,structuredClone(copiedMaterial));return;
    case "mat-save":return download(JSON.stringify({version:1,material:n.components.material})+"\n",filename(n.name)+".material.json","application/json");
    case "mat-clear":return updateMap(n,slot,null);
    case "mat-assign":case "mat-open":{
      const input=$(slot?"mat-texture-file":"mat-library-file"),revision=state.scene.revision;
      input.value="";
      input.onchange=()=>{const file=input.files[0];input.onchange=null;input.value="";attempt(()=>loadMaterialFile(n,slot,file,revision));};
      input.click();return;
    }
  }
}
$("properties").addEventListener("dragover",e=>{
  if(e.target.closest(".mat-map")&&e.dataTransfer.types.includes("Files")){
    e.preventDefault();e.stopPropagation();e.dataTransfer.dropEffect="copy";
  }
});
$("properties").addEventListener("drop",e=>{
  const map=e.target.closest(".mat-map");
  if(!map||!e.dataTransfer.files.length)return;
  e.preventDefault();e.stopPropagation();
  const file=e.dataTransfer.files[0],n=current(),revision=state.scene.revision;
  attempt(()=>loadMaterialFile(n,map.dataset.map,file,revision));
});
