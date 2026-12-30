// A game keeps the authored JSON of every level. Only one scene is live.
// All changes in the organizer are staged until Open or Apply succeeds.
let levelBook=Kestrel.initialGame||null,activeLevel=0;
delete Kestrel.initialGame;
function gameDocument(){
  if(!levelBook)return state.scene;
  return {...levelBook,levels:levelBook.levels.map((l,i)=>i===activeLevel?{...l,scene:state.scene}:l)};
}
function updateLevels(){
  const total=levelBook?.levels.length;
  $("level-count").textContent=total?(activeLevel+1)+" / "+total:"Levels";
  $("levels").classList.toggle("active",!!total);
  $("levels").title=total?levelBook.title+" · Edit level order":"Organize game levels";
  $("save").title=total?"Save entire game (Ctrl S)":"Save scene (Ctrl S)";
  $("scene-name").classList.toggle("dirty",dirty);
  if(state)document.title=(levelBook?levelBook.title+" / ":"")+state.scene.name+" — Kestrel Studio";
}
async function checkBook(game){
  if(!Array.isArray(game.levels)||!game.levels.length||game.levels.length>32)
    throw Error("A game needs 1 to 32 levels");
  return invoke("check_game",{game});
}
async function openDocument(doc,restoring=false){
  if(!doc||typeof doc!=="object")throw Error("Choose a scene or game JSON");
  if(!Object.hasOwn(doc,"game"))
    return requestReplace("load",{scene:doc},()=>{dirty=restoring;});
  await checkBook(doc);
  return requestReplace("load",{scene:doc.levels[0].scene},()=>{
    levelBook=doc;activeLevel=0;dirty=restoring;
    log("Opened "+doc.title+" · "+doc.levels.length+" levels");
  });
}
function levelKey(name,levels){
  const base=String(name).toLowerCase().replace(/[^a-z0-9_-]+/g,"-")
    .replace(/^-+|-+$/g,"").slice(0,43)||"level";
  const used=new Set(levels.map(l=>l.key.toLowerCase()));
  let key=base;
  for(let n=2;used.has(key);n++)key=base+"-"+n;
  return key;
}

function levelManager(){
  if(loadingScene||!state)return;
  if(state.recording||state.replaying)throw Error("Finish recording or playback before switching levels");
  if(drafts.size)throw Error("Apply or discard pending script drafts before switching levels");
  const documentAtOpen=gameDocument(),isGame=documentAtOpen.game===1;
  const levels=isGame?documentAtOpen.levels.map(l=>({...l})):
    [{key:levelKey(state.scene.name,[]),scene:state.scene}];
  const current=levels[activeLevel],title=isGame?documentAtOpen.title:state.scene.name;
  const rev=state.scene.revision;
  let modified=!isGame,busy=false;
  async function commit(open){
    if(busy||checking)return false;
    if(!levels.includes(open))open=levels[0];
    const name=$("game-title").value.trim();
    const book={game:1,title:name,levels};
    if(!name)throw Error("Name the game before applying changes");
    if(levels.some(l=>!/^[A-Za-z0-9_-]{1,48}$/.test(l.key)))
      throw Error("Keys can use letters, digits, hyphens and underscores");
    if(new Set(levels.map(l=>l.key.toLowerCase())).size!==levels.length)
      throw Error("Each level needs a different key");
    busy=true;
    const body=$("level-editor");
    body.inert=true;
    try{
      const next=levels.indexOf(open),unsaved=dirty||modified||name!==title;
      await checkBook(book);
      if(!body.isConnected||!$("modal").open)return false;
      if(state.scene.revision!==rev)throw Error("The scene changed. Reopen Levels to include those edits");
      if(open!==current){
        loadingScene=true;
        try{await request("load",{scene:open.scene,play:false});}
        finally{loadingScene=false;}
      }
      levelBook=book;activeLevel=next;dirty=unsaved;
      updateLevels();backup();
      log("Level "+(next+1)+" of "+levels.length+" · "+state.scene.name);
      return true;
    }finally{busy=false;body.inert=false;}
  }
  modal("Game levels",`<div id="level-editor">
    <label class="level-title">Game title<input id="game-title" maxlength="120" autocomplete="off"></label>
    <div class="level-heading"><b>Play order</b><span id="level-total"></span><span class="grow"></span>
    <button id="check-levels">${icon("bolt")}Check levels</button></div>
    <div id="level-list"></div>
    <div id="level-add">
      <select id="level-sample" aria-label="Choose a sample">${samples.map(([key,n,mode])=>`<option value="${key}">${n} · ${mode}</option>`).join("")}</select>
      <button class="subtle" id="level-append">${icon("add")}Add sample</button>
      <button class="subtle" id="level-import">${icon("folder")}From file</button>
    </div>
    <p class="level-help" id="level-note" role="status">The first level opens on launch. Save and Export include every level. Opening a level applies this order and starts a fresh undo history.</p>
  </div>`,[["Cancel",()=>!busy],["Apply",()=>commit(current),"primary"]]);
  $("game-title").value=title;
  const list=$("level-list");
  const verified=new Map();
  const note=$("level-note"),verify=$("check-levels");
  let checking=false,cancelChecks=false;
  verify.onclick=()=>attempt(async()=>{
    if(checking){cancelChecks=true;verify.disabled=true;verify.textContent="Stopping…";return;}
    if(busy)return;
    checking=true;cancelChecks=false;verified.clear();verify.textContent="Cancel checks";
    const apply=$("modal-actions").lastElementChild,add=$("level-add");
    list.inert=add.inert=apply.disabled=true;
    render();
    const queue=[...levels];
    try {
      for(const [i,level] of queue.entries()){
        if(cancelChecks||!list.isConnected||!$("modal").open)break;
        note.textContent="Checking "+(i+1)+" of "+queue.length+" · "+level.scene.name;
        try{
          const report=await invoke("verify_scene",{scene:level.scene});
          verified.set(level,report);
        }catch(e){verified.set(level,{passed:false,failures:[e.message]});}
        if(!list.isConnected||!$("modal").open)break;
        render();
        await new Promise(resolve=>requestAnimationFrame(resolve));
      }
      const rows=levels.map(l=>verified.get(l)).filter(Boolean),wins=rows.filter(t=>t.passed);
      const reason=rows.find(t=>!t.passed)?.failures?.[0];
      note.textContent=wins.length+" / "+levels.length+" passed · "+rows.length+" checked"+(reason?" · "+reason:"");
    }finally{
      checking=false;
      list.inert=add.inert=apply.disabled=verify.disabled=false;
      verify.innerHTML=icon("bolt")+"Check levels";
    }
  });
  function append(scene,key){
    if(levels.length>=32)throw Error("One game can include up to 32 levels");
    if(!scene||typeof scene.name!=="string"||!Array.isArray(scene.nodes))
      throw Error("Choose one .kestrel.json scene");
    levels.push({key:levelKey(key||scene.name,levels),scene});
    modified=true;render();list.scrollTop=list.scrollHeight;
  }
  function render(){
    if(!list.isConnected)return;
    list.replaceChildren();
    $("level-total").textContent=levels.length+" / 32";
    for(const id of ["level-append","level-import"])$(id).disabled=levels.length>=32;
    for(const [i,level] of levels.entries()){
      const row=document.createElement("div");
      row.className="level-entry"+(level===current?" current":"");
      row.innerHTML=`<span class="level-ordinal">${String(i+1).padStart(2,"0")}</span>
        <div class="level-name"><b></b><input maxlength="48" spellcheck="false" aria-label="Level ${i+1} key"></div>
        <div class="level-tools"></div>`;
      const b=row.querySelector("b");
      b.textContent=level.scene.name;b.title=level.scene.name;
      const status=verified.get(level);
      if(status){
        const badge=document.createElement("small");
        badge.className=status.passed?"good":"bad";
        badge.textContent=status.passed?(status.goal?"Passed · "+status.ticks+" ticks":"Sandbox · 60 ticks"):"Check failed";
        badge.title=status.passed?"Replay verified":String(status.failures?.[0]||"Unsolved");
        b.after(badge);
      }
      const field=row.querySelector("input");field.value=level.key;
      field.oninput=()=>{$("modal-error")?.remove();level.key=field.value;modified=true;};
      function button(action,label,html,fn,disabled=false){
        const el=document.createElement("button");el.dataset.level=action;
        el.title=label;el.innerHTML=html;el.setAttribute("aria-label",label);el.disabled=disabled;
        el.onclick=()=>attempt(async()=>{
          $("modal-error")?.remove();
          if(busy)return;
          await fn();
        });
        row.lastElementChild.append(el);
      }
      function move(index) {
        [levels[index],levels[i]]=[levels[i],levels[index]];
        modified=true;render();
        list.children[index]?.scrollIntoView({block:"nearest"});
      }
      button("up","Move up",icon("down"),()=>move(i-1),i===0);
      button("down","Move down",icon("down"),()=>move(i+1),i===levels.length-1);
      button("copy","Duplicate level",icon("duplicate"),()=>append(level.scene,level.key),levels.length>=32);
      button("remove","Remove from game",icon("trash"),()=>{levels.splice(i,1);modified=true;render();},levels.length<=1);
      button("open",level===current?"Current level":"Open level",level===current?"Active":"Open",async()=>{
        if(await commit(level))$("modal").close();
      },level===current);
      list.append(row);
    }
  }
  $("level-append").onclick=()=>attempt(async()=>{
    const key=$("level-sample").value;
    const src=await invoke("read_sample",{key});
    if(!busy&&!checking&&list.isConnected&&$("modal").open)append(src,key);
  });
  $("level-import").onclick=()=>$("level-file").click();
  $("level-file").onchange=e=>attempt(async()=>{
    const file=e.target.files[0];e.target.value="";
    if(!file)return;
    if(file.size>16*1024*1024)throw Error("Scene files must be at most 16 MiB");
    const scene=JSON.parse(await file.text());
    await checkBook({game:1,title:"Import",levels:[{key:"scene",scene}]});
    if(!busy&&!checking&&list.isConnected&&$("modal").open)append(scene);
  });
  render();
}
