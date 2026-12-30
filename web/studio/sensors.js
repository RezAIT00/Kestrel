// Single, explicit samples keep the inspector usable on slower devices.
async function sensorPanel(){
  let scan=null,serial=0;
  const color=c=>c.hazard?"#ff877e":c.pickup?"#ffbe67":c.channel?"#72e1c1":"#b69afb";
  const label=c=>c.hazard?"Hazard":c.pickup?"Pickup":c.channel?"Switch "+c.channel:"Agent";
  const nodeName=id=>byId.get(id)?.name||"Node "+id;
  modal("Agent sensors",`<div id="sense-tools">
      <label>Range <select id="sense-range">${[4,8,16,32,64,128].map(r=>`<option ${r===16?"selected":""}>${r}</option>`).join("")}</select></label>
      <label><input type="checkbox" id="sense-visible">Visible only</label>
      <span id="sense-tick">Scanning…</span>
    </div>
    <div class="sense-view"><canvas id="sense-plot" width="550" height="550" aria-label="Sensor ranges and contacts relative to facing direction"></canvas><div id="sense-list"></div></div>
    <p id="sense-caption"></p>`,[
    ["Close",()=>true],
    ["View JSON",()=>{if(scan)textDialog("Sensor data",JSON.stringify(scan,null,2));return false;},"subtle"],
    ["Scan again",async()=>{await sample();return false;},"primary"]
  ]);
  const canvas=$("sense-plot"),ctx=canvas.getContext("2d"),list=$("sense-list");
  const config=$("sense-range"),visible=$("sense-visible");
  function draw(active=0){
    const center=137.5,r=118;
    ctx.setTransform(2,0,0,2,0,0);ctx.clearRect(0,0,275,275);
    ctx.translate(center,center);
    const xy=(bearing,distance)=>{
      const a=bearing*Math.PI/180,extent=distance*r/scan.range;
      return [Math.sin(a)*extent,-Math.cos(a)*extent];
    };
    function circle(x,y,radius,stroke,fill) {
      ctx.beginPath();ctx.arc(x,y,radius,0,2*Math.PI);
      if(fill){ctx.fillStyle=fill;ctx.fill();}
      if(stroke){ctx.strokeStyle=stroke;ctx.stroke();}
    }
    for(let i=1;i<=4;i++)circle(0,0,r*i/4,"#343e4b");
    ctx.lineWidth=0.7;
    const points=scan.rays.map(ray=>xy(ray.heading-scan.heading,ray.distance));
    ctx.beginPath();points.forEach(([x,y],i)=>i?ctx.lineTo(x,y):ctx.moveTo(x,y));
    ctx.closePath();ctx.fillStyle="#5dbced21";ctx.fill();ctx.strokeStyle="#6abcdf90";ctx.stroke();
    points.forEach(([x,y],i)=>{
      ctx.beginPath();ctx.moveTo(0,0);ctx.lineTo(x,y);ctx.strokeStyle="#6abcdf25";ctx.stroke();
      if(scan.rays[i].hit)circle(x,y,1.55,"","#8cd8ff");
    });
    ctx.lineWidth=1.5;
    for(const c of [...scan.contacts].reverse()){
      const [x,y]=xy(c.bearing,c.distance);
      if(active===c.id)circle(x,y,8,"#fff");
      circle(x,y,3.9,c.visible?"#192029":"#959cac",c.visible?color(c):"#1b212a");
    }
    ctx.beginPath();ctx.moveTo(0,-7);ctx.lineTo(5,5);ctx.lineTo(0,3);ctx.lineTo(-5,5);
    ctx.closePath();ctx.fillStyle="#fff";ctx.fill();
    ctx.font="10px monospace";ctx.textAlign="center";ctx.fillStyle="#b6c1d3";
    ctx.fillText(Math.round(scan.heading)+"°",0,-124);
    ctx.fillText(scan.range+" u",0,131);
  }
  async function sample(){
    const token=++serial;
    const data=await invoke("sense",{range:Number(config.value),rays:72,contacts:32,visible_only:visible.checked});
    if(token!==serial||!canvas.isConnected)return;
    scan=data;draw();
    $("sense-tick").textContent="Tick "+scan.tick;
    list.replaceChildren();
    if(!scan.contacts.length)list.innerHTML="<p>No contacts in range.</p>";
    for(const c of scan.contacts){
      const b=document.createElement("button");
      b.classList.toggle("masked",!c.visible);
      const detail=c.visible?label(c)+" · "+c.distance.toFixed(1)+" u · "+Math.round(c.bearing)+"°":
        "Behind "+nodeName(c.occluded_by);
      b.innerHTML=`<i style="background:${color(c)}"></i><span class="grow"><b>${escapeText(nodeName(c.id))}</b><small>${escapeText(detail)}</small></span>`;
      b.title="Select "+nodeName(c.id);
      b.onfocus=b.onmouseenter=()=>draw(c.id);
      b.onblur=b.onmouseleave=()=>draw();
      b.onclick=()=>{$("modal").close();selectNode(c.id);};
      list.append(b);
    }
    const n=scan.rays.filter(r=>r.hit).length;
    $("sense-caption").textContent=n+" of "+scan.rays.length+" rays hit a collider. Forward is up. Hollow circles mark blocked contacts. Select a contact to inspect it."+(scan.truncated?" Only the nearest contacts are shown.":"");
  }
  config.onchange=visible.onchange=()=>attempt(sample);
  await sample();
}
