// Local imitation learning. Only the standalone rules and action table are
// serialized. Evaluations run in a fresh simulator and never edit the scene.
let policy=null, training=null, policyReport=null, policyGeneration=0;
function resetPolicy(){
  policy=null;training=null;policyReport=null;policyGeneration++;
}
function policyMenu(button){
  const disabled=!policy, busy=state.recording||state.replaying;
  menu(button,[
    ["bolt","Train from last replay",()=>learnPolicy(lastReplay),"",!lastReplay||busy],
    ["bot","Train from nearby starts",coachPolicy,"",busy||!canPlan(state.scene.nodes)],
    ["folder","Open policy…",()=>$("open-policy").click()],
    null,policy?policy.rules.length+" rules · "+policy.actions.length+" actions":"No trained policy",
    ["play",metric?.policy?"Stop controller":"Play from start",()=>metric?.policy?request("policy",{stop:true}):playPolicy(),"",disabled||busy],
    ["path","Evaluate current scene",()=>evaluatePolicy(),"",disabled],
    ["move","Test four start offsets",()=>challengePolicy(),"",disabled],
    ["code","Explain live decision",explainPolicy,"",disabled],
    ["save","Save policy",savePolicy,"",disabled]
  ]);
}
function savePolicy(){
  if(!policy)return;
  download(JSON.stringify(policy)+"\n",filename(state.scene.name)+".policy.json","application/json");
}
async function playPolicy(){
  focusGame();
  await request("policy",{policy});
}
async function explainPolicy(){
  const decision=await invoke("predict",{policy});
  textDialog("Decision at tick "+decision.tick,JSON.stringify(decision,null,2));
}
function policyLine(out,text,kind=""){
  const p=document.createElement("p");p.textContent=text;
  if(kind)p.className=kind;
  out.append(p);
}
function policyButtons(out){
  for(const [id,label,fn] of [["play-policy","Play policy",playPolicy],["save-policy","Save policy",savePolicy],
        ["explain-policy","Explain",explainPolicy],["challenge-policy","Test offsets",challengePolicy]]){
    const b=document.createElement("button");b.id=id;b.textContent=label;b.className="subtle";
    b.onclick=()=>attempt(fn);
    out.append(b);
  }
}
function policyHeader(out) {
  out.replaceChildren();
  if(training)policyLine(out,`${training.observations} examples · ${training.nodes} rules · ${(100*training.agreement).toFixed(1)}% training agreement`);
  else policyLine(out,policy.rules.length+" rules · "+policy.actions.length+" actions");
}
async function learnPolicy(tape){
  if(!tape)throw Error("Record controls or run a test first");
  const generation=++policyGeneration;
  const out=$("test-result");
  out.textContent="Training on recorded inputs…";
  try{
    const model=await invoke("learn",{replay:tape});
    if(generation!==policyGeneration)return;
    policy=model.policy;training=model.training;
    await evaluatePolicy();
  }catch(err){if(generation===policyGeneration)out.textContent=err.message;throw err;}
}
async function evaluatePolicy(){
  const generation=policyGeneration,rev=state.scene.revision;
  const result=await invoke("evaluate",{policy,record:true,ticks:3600});
  if(generation!==policyGeneration)return;
  const out=$("test-result");
  policyReport=result;policyHeader(out);
  const success=result.passed;
  const message=(success?"Policy passed":"Policy failed")+` · r${rev} · ${objectiveSummary(result)}${result.tick} ticks · ${result.hits} hits`;
  policyLine(out,message,success?"good":"bad");
  log(message,!success);
  policyButtons(out);
  const b=document.createElement("button");b.className="subtle";b.textContent="Save run";
  b.onclick=()=>saveReplay(result.replay);out.append(b);
}

async function coachPolicy(){
  const generation=++policyGeneration,rev=state.scene.revision,out=$("test-result");
  out.textContent="Planning demonstrations and checking four nearby starts…";
  try{
    const result=await invoke("coach");
    if(generation!==policyGeneration||rev!==state.scene.revision)return;
    const {policy:candidate,...report}=result;
    if(result.passed){
      policy=candidate;training=result.training;policyReport=report;
      policyHeader(out);
    }else out.textContent="No candidate finished the original level. Try another scene or record a demonstration.";
    for(const row of result.candidates){
      const title=row.name==="original"?"Original":"Multiple starts";
      policyLine(out,title+" · "+row.passed+" / "+row.valid+" valid starts passed"+(row.name===result.selected&&result.passed?" · selected":""),
        row.passed===row.valid&&row.valid>0?"good":"");
    }
    if(result.skipped.length)policyLine(out,result.skipped.length+" demonstration starts skipped");
    const details=document.createElement("button");
    details.className="subtle";details.id="coach-report";details.textContent="Trial results";
    details.onclick=()=>textDialog("Training and validation",JSON.stringify(report,null,2));
    out.append(details);if(result.passed)policyButtons(out);
  }catch(err){if(generation===policyGeneration)out.textContent=err.message;throw err;}
}
async function challengePolicy(){
  const gen=policyGeneration,rev=state.scene.revision;
  const player=state.scene.nodes.find(n=>n.components.player);
  if(!player)throw Error("Add a player to evaluate a policy");
  const results=[];
  const out=$("test-result");
  for(const offset of [-.75,-.25,.25,.75]){
    const translation=player.translation.slice();
    translation[0]+=offset;
    const patch={base_revision:rev,ops:[{op:"set_transform",id:player.id,translation}]};
    const result=await invoke("evaluate",{policy,ticks:900,patch});
    if(gen!==policyGeneration||state.scene.revision!==rev)return;
    results.push({offset,...result});
  }
  policyHeader(out);
  const passed=results.filter(r=>r.passed).length;
  policyLine(out,passed+" / 4 shifted starts passed · 900 tick limit",passed===4?"good":"bad");
  const b=document.createElement("button");
  b.id="offset-report";b.className="subtle";b.textContent="View results";
  b.onclick=()=>textDialog("Starting position trials",JSON.stringify(results,null,2));
  out.append(b);policyButtons(out);
}
async function readPolicy(file){
  if(!file)return;
  if(file.size>12*1024*1024)throw Error("Policy file exceeds 12 MiB");
  const generation=++policyGeneration;
  const value=JSON.parse(await file.text());
  await invoke("predict",{policy:value});
  if(generation!==policyGeneration)return;
  policy=value;training=null;
  setTab("ai");await evaluatePolicy();
}
$("open-policy").onchange=e=>{
  const file=e.target.files[0];e.target.value="";attempt(()=>readPolicy(file));
};
