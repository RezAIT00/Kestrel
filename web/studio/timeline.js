// Editor transport for Rust transform tracks. Only one scrub is in flight.
// Seek requests can be coalesced without skipping simulation work.
let cursor=0, posed=null, playingClip=false, seekJob=null, nextFrame=undefined;
let scrub=null, previewStarted=0, previewFrom=0;
const currentClip=()=>current()?.components.animation;
function mediaTrack(){
  const n=current(),a=n?.components.animator,s=n?.components.sheet;
  const clips=state?.media?.[n?.id]?.clips;
  if(clips?.length){
    const length=clips[a?.clip??0].duration/Math.max(.001,Math.abs(a?.speed??1));
    return {length,playback:a?.playback||"loop"};
  }
  if(s){
    const count=s.frames||((s.columns||1)*(s.rows||1)-(s.first||0));
    return {length:count/(s.fps||10),playback:s.playback||"loop"};
  }
}
const duration=()=>currentClip()?.frames||(mediaTrack()?clamp(Math.round(mediaTrack().length*60),1,36000):120);
const clipKeys=()=>currentClip()?.keys||[];
const currentKey=()=>clipKeys().find(k=>k.frame===cursor);
const timelineLive=()=>tab==="timeline"&&state?.mode==="edit";
const recording=()=>timelineLive()&&!!currentClip();
function stopClip(){
  playingClip=false;
  $("preview-clip").innerHTML=icon("play");
}
function scrubTo(frame) {
  if(frame!==null && !timelineLive())return Promise.resolve();
  if(frame!==null) {
    cursor=clamp(Math.round(frame),0,duration());
    updatePlayhead();
  } else posed=null;
  nextFrame=frame===null?null:cursor;
  if(!seekJob) {
    seekJob=(async()=>{
      try{
        while(nextFrame!==undefined){
          const selectedFrame=nextFrame;
          nextFrame=undefined;
          if(state.mode==="edit")await request("seek",{frame:selectedFrame});
        }
      }finally{seekJob=null;}
    })();
  }
  return seekJob;
}
function showPose(msg) {
  if(!timelineLive()||state.selected!==msg.id||msg.frame!==cursor)return;
  posed=msg;
  for(const field of all('input[data-key="transform"]',$("properties"))){
    const prop=field.dataset.prop;
    const v=prop==="rotation"?euler(msg.rotation):msg[prop];
    if(document.activeElement!==field)field.value=num(v[+field.dataset.axis]);
  }
}
function updatePlayhead(){
  const key=currentKey(),editable=timelineLive()&&!!current();
  $("playhead").style.left=cursor/duration()*100+"%";
  if(document.activeElement!==$("frame-index"))$("frame-index").value=cursor;
  $("frame-time").textContent=(cursor/60).toFixed(2)+" s";
  $("key-ease").value=key?.ease||"smooth";
  $("key-ease").disabled=!key||!editable;
  $("delete-key").disabled=!key||!editable;
  $("record-key").disabled=!editable;
  $("record-key").querySelector("span").textContent=key?"Update key":"Add key";
  $("key-hint").textContent=!timelineLive()?"Stop gameplay to edit keyframes.":!current()?"Select a node.":!currentClip()?
    (mediaTrack()?"Preview imported animation. Add a key for a transform track.":"Add a key to begin."):key?"Drag keys to retime. Edits update this pose.":"Transform edits insert a key here.";
  for(const b of all(".keydot",$("lane")))b.classList.toggle("picked",+b.dataset.frame===cursor);
}
function renderTimeline(reset=false){
  if(tab!=="timeline")return;
  if(reset){cursor=0;stopClip();posed=null;}
  const clip=currentClip(),frames=duration();
  cursor=Math.min(cursor,frames);
  $("clip-playback").value=clip?.playback||mediaTrack()?.playback||"loop";
  $("clip-length").value=frames;
  for(const key of ["clip-playback","clip-length","preview-clip","prev-key","next-key"])$(key).disabled=!timelineLive()||!clip;
  $("preview-clip").disabled=!timelineLive()||(!clip&&!mediaTrack());
  $("track-title").textContent=current()?.name||"No selection";
  $("frame-index").max=frames;
  $("frame-index").disabled=!timelineLive();
  const divisions=Math.min(frames,clamp(Math.floor($("ruler").clientWidth/56),2,10));
  const ticks=[];
  for(let i=0;i<=divisions;i++){
    const f=Math.round(i*frames/divisions);
    ticks.push(`<span style="left:${f/frames*100}%">${f}</span>`);
  }
  $("ticks").innerHTML=ticks.join("");
  $("lane").innerHTML=clipKeys().map(k=>`<button data-frame="${k.frame}" class="keydot" title="Frame ${k.frame} · ${pretty(k.ease||"smooth")}" style="left:${k.frame/frames*100}%"></button>`).join("");
  updatePlayhead();
  if(timelineLive())attempt(()=>scrubTo(cursor));
}
function leaveTimeline(){
  stopClip();posed=null;
  if(state?.mode==="edit")attempt(()=>scrubTo(null));
  if(state)renderInspector();
}
function patchClip(changes){
  const clip=currentClip();
  if(!clip||!timelineLive())return;
  stopClip();
  return component(state.selected,"animation",{...clip,...changes}).catch(e=>{renderTimeline();throw e;});
}
async function recordPose(fields={}){
  stopClip();
  const id=state.selected;
  if(!timelineLive()||!id)throw Error("Select a node in the editor");
  await scrubTo(cursor);
  const edit={op:"set_transform",id,...fields};
  return request("keyframe",{id,edit});
}
function previewFrame(now){
  if(!playingClip||!timelineLive()||(!recording()&&!mediaTrack())){stopClip();return;}
  const frame=previewFrom+Math.floor((now-previewStarted)*.06);
  const mode=currentClip()?.playback||mediaTrack()?.playback||"loop", end=duration();
  const value=mode==="once"?Math.min(frame,end):mode==="ping_pong"?end-Math.abs(frame%(end*2)-end):frame%end;
  if(value!==cursor)attempt(()=>scrubTo(value));
  if(mode==="once"&&frame>=end)stopClip();
  else requestAnimationFrame(previewFrame);
}
$("preview-clip").onclick=()=>{
  if(playingClip){stopClip();return;}
  playingClip=true;previewFrom=cursor===duration()?0:cursor;previewStarted=performance.now();
  $("preview-clip").innerHTML=icon("pause");
  requestAnimationFrame(previewFrame);
};
$("prev-key").onclick=()=>{stopClip();attempt(()=>scrubTo(clipKeys().filter(k=>k.frame<cursor).at(-1)?.frame??0));};
$("next-key").onclick=()=>{stopClip();attempt(()=>scrubTo(clipKeys().find(k=>k.frame>cursor)?.frame??duration()));};
$("record-key").onclick=()=>attempt(()=>recordPose());
$("delete-key").onclick=()=>attempt(()=>{
  stopClip();
  const keys=clipKeys().filter(k=>k.frame!==cursor);
  return keys.length?patchClip({keys}):nodeOp(state.selected,"remove_component",{key:"animation"});
});
$("frame-index").onchange=e=>{
  stopClip();attempt(()=>scrubTo(+e.target.value));e.target.value=cursor;
};
$("clip-length").onchange=e=>attempt(()=>patchClip({frames:+e.target.value}));
$("clip-playback").onchange=e=>attempt(()=>patchClip({playback:e.target.value}));
$("key-ease").onchange=e=>attempt(()=>patchClip({keys:clipKeys().map(k=>k.frame===cursor?{...k,ease:e.target.value}:k)}));
function frameAt(x){
  const r=$("ruler").getBoundingClientRect();
  return clamp(Math.round((x-r.left)/r.width*duration()),0,duration());
}
$("ruler").onpointerdown=e=>{
  if(!timelineLive()||e.button!==0)return;
  stopClip();
  const marker=e.target.closest(".keydot");
  scrub={id:e.pointerId,marker,from:marker?+marker.dataset.frame:null};
  $("ruler").setPointerCapture(e.pointerId);
  attempt(()=>scrubTo(scrub.from??frameAt(e.clientX)));
};
$("ruler").onpointermove=e=>{
  if(!scrub||scrub.id!==e.pointerId)return;
  const at=frameAt(e.clientX);
  if(scrub.marker)scrub.marker.style.left=at/duration()*100+"%";
  attempt(()=>scrubTo(at));
};
$("ruler").onpointerup=e=>{
  if(!scrub||scrub.id!==e.pointerId)return;
  const {from}=scrub;
  scrub=null;
  if(from===null||from===cursor)return;
  if(currentKey()){renderTimeline();toast("That frame already has a key",true);return;}
  const keys=clipKeys().map(k=>k.frame===from?{...k,frame:cursor}:k).sort((a,b)=>a.frame-b.frame);
  attempt(()=>patchClip({keys}));
};
$("ruler").onpointercancel=()=>{scrub=null;renderTimeline();};
$("ruler").onkeydown=e=>{
  if(e.target.matches(".keydot")&&e.key==="Enter"){e.preventDefault();attempt(()=>scrubTo(+e.target.dataset.frame));}
};
