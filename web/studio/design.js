// The Rust side owns generation, scoring and verification. Previewing does
// not replace the active document or touch its revision or undo stack.
let levelBrief="A small 3D keep with five crystals and two guards",levelSeed=42;
function levelMap(canvas,preview,theme) {
  const {layout:m,trail}=preview;
  const ctx=canvas.getContext("2d");
  const warm=["forge","oasis"].includes(theme);
  const cell=Math.min((canvas.width-28)/m.width,(canvas.height-28)/m.height);
  ctx.fillStyle="#101418";ctx.fillRect(0,0,canvas.width,canvas.height);
  ctx.save();ctx.translate((canvas.width-cell*m.width)/2,(canvas.height-cell*m.height)/2);ctx.scale(cell,cell);
  ctx.fillStyle=warm?"#362934":"#172f33";ctx.fillRect(0,0,m.width,m.height);
  m.tiles.forEach((row,y)=>[...row].forEach((ch,x)=>{
    if(!"tslw".includes(ch))return;
    ctx.fillStyle=warm?"#996b59":"#526e78";
    ctx.fillRect(x,y,1.01,1.01);
    ctx.fillStyle=warm?"#e9bb86":"#96b9bd";
    if(y===0||!"tslw".includes(m.tiles[y-1][x]))ctx.fillRect(x,y,1,.11);
  }));
  ctx.beginPath();ctx.lineCap=ctx.lineJoin="round";
  for(const [i,p] of trail.entries()) i?ctx.lineTo(...p):ctx.moveTo(...p);
  ctx.strokeStyle="#7febc5";ctx.lineWidth=.15;ctx.stroke();
  const point=(p,r,c)=>{ctx.beginPath();ctx.arc(...p,r,0,Math.PI*2);ctx.fillStyle=c;ctx.fill();};
  for(const p of m.goals) {
    ctx.save();ctx.translate(...p);ctx.rotate(Math.PI/4);ctx.fillStyle="#201b19";ctx.fillRect(-.46,-.46,.92,.92);
    ctx.fillStyle="#ffbd53";ctx.fillRect(-.32,-.32,.64,.64);ctx.restore();
  }
  for(const p of m.enemies){point(p,.45,"#421f28");point(p,.31,"#ff6980");}
  point(m.start,.5,"#101418");point(m.start,.35,"#fff");ctx.restore();
}
function generateLevel(){
  const count=(n,word)=>n+" "+word+(n===1?"":"s");
  let result=null,serial=0;
  const prompts=[
    ["Garden","Medium 2D garden with 5 stars and no enemies"],
    ["Forge","Small forge with 3 pickups, 2 guards and 30 seconds"],
    ["Ruins","Large 3D ruins with 8 gems and 2 sentries"],
    ["Oasis","A short 3D oasis with 4 crystals and 1 patrol"]
  ];
  modal("Generate a playable level",`<p>The local planner tests four layouts and verifies a winning replay. Use a theme, size, pickup count, guards and an optional timer.</p>
    <div id="level-settings"><label>Level description<input id="level-prompt" maxlength="512" autocomplete="off" spellcheck="false"></label>
    <label>Seed<input id="level-seed" type="number" min="0" max="4294967295" step="1"></label></div>
    <div id="level-presets">${prompts.map(([label],i)=>`<button class="subtle" data-recipe="${i}">${label}</button>`).join("")}<button id="level-random" class="subtle">${icon("rotate")}New seed</button></div>
    <div id="level-preview" hidden><canvas id="level-map" width="1040" height="544" aria-label="Winning route with spawn, pickups and patrols"></canvas>
    <div class="level-key"><span>Start</span><span>Pickups</span><span>Patrols</span><span>Route</span></div></div>
    <p id="level-report" role="status">Previewing leaves the open scene unchanged.</p>`,[
      ["Cancel",()=>true],
      ["Generate",async()=>{
        const requestId=++serial;
        const seed=inputSeed.valueAsNumber;
        if(!Number.isInteger(seed)||seed<0||seed>4294967295)throw Error("Choose a whole seed between 0 and 4294967295");
        levelBrief=inputPrompt.value.trim();levelSeed=seed;
        result=null;open.disabled=append.disabled=true;preview.hidden=true;
        report.textContent="Searching layouts and replaying the best solution…";
        try {
          const candidate=await invoke("generate",{prompt:levelBrief,seed});
          if(serial!==requestId||!inputPrompt.isConnected)return false;
          const {evaluation:e,recipe:r}=candidate;
          const title=pretty(r.size)+" "+r.theme;
          levelMap($("level-map"),candidate.preview,r.theme);
          report.textContent=title+" · "+count(r.pickups,"pickup")+" · "+count(r.enemies,"patrol")+" · "+(r.seconds?r.seconds+" s limit":"untimed")+
            " · "+pretty(r.pace)+" route\n"+e.trials.filter(t=>t.solved).length+" of 4 solved · Verified in "+(e.ticks/60).toFixed(2)+" s · "+count(e.hits,"hit");
          result=candidate;preview.hidden=false;open.disabled=append.disabled=false;
        } catch(error){
          if(serial===requestId) report.textContent="Change the description or seed and try again.";
          throw error;
        }
        return false;
      },"subtle"],
      ["Add to game",async()=>{
        if(!result)throw Error("Generate a level first");
        const {scene,recipe}=result;
        const current=gameDocument();
        const levels=levelBook?current.levels:[{key:levelKey(state.scene.name,[]),scene:state.scene}];
        const next={key:levelKey(recipe.theme+"-"+recipe.seed,levels),scene};
        const book={game:1,title:levelBook?.title||state.scene.name,levels:[...levels,next]};
        const revision=state.scene.revision;
        await checkBook(book);
        if(revision!==state.scene.revision)throw Error("The current level changed. Try adding again");
        levelBook=book;dirty=true;updateLevels();backup();
        toast("Added "+scene.name+" as level "+book.levels.length);
        return true;
      },"subtle"],
      ["Open level",async()=>{
        if(!result)throw Error("Generate a level first");
        const {scene,replay,evaluation}=result;
        // The existing unsaved-work dialog must stay open if it is needed.
        $("modal").close();
        await requestReplace("load",{scene},()=>{
          lastReplay=replay;dirty=true;backup();
          $("scene-name").classList.add("dirty");
          setTab("ai");
          const out=$("test-result");out.textContent="";
          const p=document.createElement("p");p.className="good";
          p.textContent="Verified solution · "+count(evaluation.ticks,"tick")+" · "+count(evaluation.hits,"hit");
          out.append(p);replayButtons(out,replay);
          log("Generated "+scene.name+" · four layouts tested");
        });
        return false;
      },"primary"]
    ]);
  const inputPrompt=$("level-prompt"),inputSeed=$("level-seed"),report=$("level-report"),preview=$("level-preview");
  const open=$("modal-actions").lastElementChild,append=open.previousElementSibling;
  open.disabled=append.disabled=true;
  inputPrompt.value=levelBrief;inputSeed.value=levelSeed;
  function change(){
    serial++;open.disabled=append.disabled=true;preview.hidden=true;result=null;
    report.textContent="Generate to see a verified route.";$("modal-error")?.remove();
  }
  inputPrompt.oninput=inputSeed.oninput=change;
  $("level-presets").onclick=e=>{
    const b=e.target.closest("button");if(!b)return;
    if(b.id==="level-random")inputSeed.value=Math.floor(Math.random()*4294967296);
    else inputPrompt.value=prompts[+b.dataset.recipe][1];
    change();
  };
  inputSeed.onkeydown=inputPrompt.onkeydown=e=>{if(e.key==="Enter"){e.preventDefault();append.previousElementSibling.click();}};
  inputPrompt.select();
}
