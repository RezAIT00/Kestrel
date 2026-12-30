const terrainNode=()=>state.scene.nodes.find(n=>n.components.terrain);
function sculpt() {
  const strength=+$("sculpt-strength").value,radius=+$("sculpt-radius").value;
  return request("sculpt",{name:$("sculpt-tool").value,strength,radius});
}
for(const key of ["sculpt-tool","sculpt-radius","sculpt-strength"])$(key).onchange=()=>attempt(sculpt);
$("sculpt-end").onclick=()=>{focusGame();send("sculpt",{name:"off"});};
async function openTerrain() {
  if(state.two||state.mode!=="edit")throw Error("Stop gameplay and open a 3D scene first");
  if(tab==="timeline")setTab("assets");
  const node=terrainNode();
  if(!node) {
    modal("New terrain",`<p>Generate a centered height field. Add a Follow terrain component to place an object on the surface.</p><br>
      <label class="row">Landscape<select id="land-preset"><option value="meadow">Meadow</option><option value="alpine">Alpine</option>
        <option value="archipelago">Archipelago</option><option value="badlands">Badlands</option></select></label>
      <label class="row">Seed<input type="number" id="land-seed" value="42" min="0" max="4294967295"></label>
      <label class="row">Grid<select id="land-cells"><option>32</option><option selected>64</option><option>96</option><option>128</option><option>192</option></select></label>`,
      [["Cancel",()=>true],["Generate",async()=>{
        const preset=$("land-preset").value,cells=+$("land-cells").value,seed=+$("land-seed").value;
        const terrain={preset,cells,seed};
        const id=state.scene.next_id;
        await change([{op:"add",node:{id,name:pretty(preset),components:{terrain}}}],id);
        await openTerrain();
      },"primary"]]);
    return;
  }
  if(!node.visible)throw Error("Enable visibility on the terrain first");
  $("workspace").classList.remove("left","right");
  $("sculpt-radius").value=(node.components.terrain.spacing||1)*3.5;
  await sculpt();
  toast("Drag to sculpt · Flatten samples the first point");
  focusGame();
}
