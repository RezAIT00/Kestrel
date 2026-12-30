// Compact, text-only differences. Imported bytes stay in the scene. The
// inspector exposes summaries for binary fields, so mark their replacements
// even when the old and new payloads happen to be the same size.
function sceneChanges(before,after,patch) {
  const old=new Map(before.nodes.map(n=>[n.id,n])),items=[];
  const binary=new Map();
  for(const op of patch.ops){
    if(op.op==="set_component"&&["material","audio","asset","script"].includes(op.key)){
      if(!binary.has(op.id))binary.set(op.id,new Set());
      binary.get(op.id).add(op.key);
    }
  }
  function short(value) {
    if(value===undefined)return "—";
    if(Array.isArray(value)&&value.length>8)return value.length+" values";
    const s=JSON.stringify(value,(k,v)=>typeof v==="number"?num(v):v);
    return s.length<=100?s:s.slice(0,96)+"…";
  }
  function compare(fields,key,left,right,force=false) {
    if(left===right&&!force)return;
    if(!force&&JSON.stringify(left)===JSON.stringify(right))return;
    if(fields.length===12){fields.push("Additional fields changed");return;}
    if(fields.length>12)return;
    const from=short(left),to=short(right);
    fields.push(from===to?key+" · updated":key+"   "+from+" → "+to);
  }
  if(before.name!==after.name)items.push({change:"Renamed",name:after.name,fields:[before.name+" → "+after.name]});
  for(const node of after.nodes) {
    const prev=old.get(node.id);
    old.delete(node.id);
    const fields=[];
    if(!prev) {
      items.push({change:"Added",id:node.id,name:node.name,fields:Object.keys(node.components)});
      continue;
    }
    for(const key of ["name","parent","visible","translation","rotation","scale"])
      compare(fields,key,prev[key],node[key]);
    const a=prev.components,b=node.components;
    for(const key of new Set([...Object.keys(a),...Object.keys(b)])){
      if(fields.length>12)break;
      const x=a[key],y=b[key];
      if(binary.get(node.id)?.has(key)&&key!=="script"){compare(fields,key,x,y,true);continue;}
      if(binary.get(node.id)?.has(key)&&key==="script"&&JSON.stringify(x)===JSON.stringify(y)){fields.push("script · replaced module");continue;}
      if(x&&y&&typeof x==="object"&&typeof y==="object"&&!Array.isArray(x)&&!Array.isArray(y)){
        for(const field of new Set([...Object.keys(x),...Object.keys(y)])){
          if(fields.length>12)break;
          compare(fields,key+"."+field,x[field],y[field]);
        }
      }else compare(fields,key,x,y);
    }
    if(fields.length)items.push({change:"Edited",id:node.id,name:node.name,fields});
  }
  for(const node of old.values())items.push({change:"Removed",id:node.id,name:node.name,fields:Object.keys(node.components)});
  return items;
}
function listChanges(el,items){
  el.replaceChildren();
  let offset=0;
  function more(){
    const start=offset;
    for(const item of items.slice(start,start+32)){
      const line=document.createElement("details"),title=document.createElement("summary");
      const badge=document.createElement("span");
      badge.className="change-"+item.change.toLowerCase();badge.textContent=item.change;
      title.append(badge,document.createTextNode(item.name+(item.id?"  #"+item.id:"")));
      line.append(title);
      for(const field of item.fields) {
        const value=document.createElement("code");value.textContent=field;
        line.append(value);
      }
      el.append(line);
      if(offset++===0)line.open=true;
    }
    if(offset<items.length){
      const next=document.createElement("button");next.textContent="Show more · "+(items.length-offset)+" left";
      next.onclick=()=>{next.remove();more();};el.append(next);
    }
  }
  more();
  if(!items.length)el.textContent="No visible differences in the scene summary.";
}
function patchComparison(a,b){
  const metrics=v=>({
    Checks:v.passed?"Passed":"Failed",
    Outcome:v.failed?"Lost":v.complete?"Won":v.has_goal?"Open":"Sandbox",
    Pickups:v.collected+" / "+v.total,
    Score:v.score,Hits:v.hits,"Script faults":v.faults.length
  });
  const left=metrics(a),right=metrics(b),rows=Object.keys(left).map(k=>[k,left[k],right[k]]);
  const event=e=>e?e.cue+" #"+e.source+" at "+e.tick:"none";
  const first=a.events.findIndex((e,i)=>event(e)!==event(b.events[i]));
  const i=first>=0?first:Math.min(a.events.length,b.events.length);
  const mismatch=a.events[i]||b.events[i];
  const difference=mismatch?{before:a.events[i]||null,after:b.events[i]||null}:null;
  const summary=!a.passed&&!b.passed?"Both failed":!a.passed?"Checks fixed":!b.passed?"Regression":"Both passed";
  return {summary,ticks:a.tick,rows,first_changed_cue:difference,failures:{before:a.failures,after:b.failures},
    note:b.failures[0]||a.failures[0]||(mismatch?"First changed cue · "+event(a.events[i])+" → "+event(b.events[i]):"")};
}
function reviewPatch(){
  const n=current();
  const example=n?{op:"set_transform",id:n.id,translation:n.translation.map((v,i)=>num(v+(i===0?.5:0)))}:
    {op:"add",node:{id:state.scene.next_id,name:"New object",components:state.two?{sprite:{}}:{mesh:{}}}};
  const rev=state.scene.revision,tape=lastReplay,route=canPlan(state.scene.nodes);
  let reviewed=null,run=0;
  modal("Review a scene patch",`<p>Preview edits on a copy. Compare the same inputs before and after the patch. Apply creates one undo step.</p>
    <textarea id="proposal" aria-label="Patch JSON" placeholder="Paste JSON" spellcheck="false"></textarea>
    <p id="preview-info" role="status">An editable example is loaded.</p>
    <section id="patch-review" hidden>
      <div id="patch-changes" aria-label="Proposed changes"></div>
      <div id="patch-tools">
        <button id="compare-patch" class="subtle">${tape?"Check last replay":route?"Check current route":"Check 60 ticks"}</button>
        <span role="status" id="comparison-status"></span>
        <button id="save-review" class="subtle">Save report</button>
      </div>
      <div id="patch-result" hidden></div>
    </section>`,[
      ["Cancel",()=>true],["Preview",async()=>{
        clear();
        const id=run,source=area.value.trim();
        const patch=JSON.parse(source);
        const preview=await invoke("preview",{patch});
        if(!valid(id))return false;
        const before=await invoke("inspect");
        if(!valid(id))return false;
        if(rev!==before.revision||rev!==state.scene.revision)throw Error("Scene changed. Reopen the patch review");
        const changes=sceneChanges(before,preview,patch);
        const tally=kind=>changes.filter(c=>c.change===kind).length;
        info.textContent=`Validated r${rev} · ${tally("Added")} added, ${tally("Edited")} changed, ${tally("Removed")} removed${before.name!==preview.name?" · scene renamed":""}`;
        info.className="good";
        listChanges($("patch-changes"),changes);
        reviewed={source,patch,name:before.name,changes};
        review.hidden=apply.disabled=false;
        return false;
      },"subtle"],["Apply",async()=>{
        if(!reviewed||reviewed.source!==area.value.trim()||rev!==state.scene.revision)throw Error("Preview the current proposal first");
        await applyPatch(reviewed.patch);
        log("Applied a checked patch at r"+state.scene.revision);
        toast("Patch applied");
      },"primary"]
    ]);
  const area=$("proposal"),review=$("patch-review"),info=$("preview-info"),apply=$("modal-actions").lastElementChild;
  const check=$("compare-patch"),status=$("comparison-status"),result=$("patch-result");
  const valid=id=>run===id&&area.isConnected&&$("modal").open;
  function clear(){
    run++;reviewed=null;review.hidden=apply.disabled=result.hidden=true;
    check.disabled=false;status.textContent="";status.className="";apply.textContent="Apply";
    info.textContent="Ready to preview";info.className="";
    $("modal-error")?.remove();
  }
  check.onclick=()=>attempt(async()=>{
    const id=++run;
    const {patch}=reviewed;
    check.disabled=apply.disabled=true;status.className="";status.textContent="Checking both versions…";
    result.hidden=true;
    try{
      const replay=tape||(route?(await invoke("autoplay",{record:true})).replay:{actions:[{ticks:60}],expect:{failed:false}});
      if(!valid(id))return;
      const a=await invoke("test",{replay});
      if(!valid(id))return;
      const b=await invoke("test",{replay,patch});
      if(!valid(id))return;
      const comparison=patchComparison(a,b);
      reviewed.comparison=comparison;
      status.textContent=comparison.summary+" · "+comparison.ticks+" ticks";
      status.className=b.passed?"good":"bad";
      apply.textContent=b.passed?"Apply":"Apply anyway";
      const table=document.createElement("table");
      for(const [label,left,right] of [["","Current","Patched"],...comparison.rows]){
        const row=table.insertRow();
        if(label&&left!==right)row.className="different";
        for(const v of [label,left,right])row.insertCell().textContent=v;
      }
      result.replaceChildren(table);
      if(comparison.note){
        const note=document.createElement("p");note.textContent=comparison.note;result.append(note);
      }
      result.hidden=false;
      result.scrollIntoView({block:"nearest"});
    }catch(error){
      if(valid(id)){status.className="bad";status.textContent="Test unavailable";throw error;}
    }finally{
      if(valid(id)){check.disabled=false;apply.disabled=rev!==state.scene.revision;}
    }
  });
  $("save-review").onclick=()=>attempt(()=>{
    const {patch,name,changes,comparison}=reviewed;
    download(JSON.stringify({scene:name,base_revision:patch.base_revision,changes,comparison},null,2)+"\n",
      filename(name)+".review.json","application/json");
  });
  area.value=JSON.stringify({base_revision:rev,ops:[example]},null,2);
  area.oninput=clear;
  apply.disabled=true;
  area.select();
}
