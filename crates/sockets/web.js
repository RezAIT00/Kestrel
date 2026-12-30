// Kestrel's opt-in WebSocket plugin. Loading a game opens no connections.
miniquad_add_plugin({
  name:"kestrel_sockets",
  version:1,
  register_plugin(imports) {
    "use strict";
    const sockets=new Map(),decoder=new TextDecoder();
    const MAX=16384, CAP=32, env=imports.env;
    let serial=0;
    const bytes=(ptr,n)=>new Uint8Array(wasm_memory.buffer,ptr>>>0,n>>>0);
    env.kestrel_ws_open=(ptr,n)=>{
      if(n<=0 || n>2048 || sockets.size>=64)return 0;
      try {
        const url=new URL(decoder.decode(bytes(ptr,n)));
        if(!["ws:","wss:"].includes(url.protocol)||url.username||url.password||url.hash)return 0;
        const ws=new WebSocket(url.href);
        ws.binaryType="arraybuffer";
        do{serial=(serial+1)>>>0;}while(!serial||sockets.has(serial));
        const id=serial,s={ws,state:0,queue:[]};
        sockets.set(id,s);
        const fail=()=>{s.state=3;try{ws.close();}catch{}};
        ws.onopen=()=>{if(s.state===0)s.state=1;};
        ws.onmessage=({data})=>{
          if(s.state!==1)return;
          if(!(data instanceof ArrayBuffer)||data.byteLength>MAX||s.queue.length>=CAP){fail();return;}
          s.queue.push(new Uint8Array(data));
        };
        ws.onerror=fail;
        ws.onclose=e=>{if(s.state!==3)s.state=e.wasClean?2:3;};
        return id;
      }catch{return 0;}
    };
    env.kestrel_ws_state=id=>sockets.get(id>>>0)?.state??2;
    env.kestrel_ws_send=(id,ptr,len)=>{
      const s=sockets.get(id>>>0);
      if(s?.state!==1||len<0||len>MAX)return -1;
      if(s.ws.bufferedAmount+len>MAX*CAP)return 0;
      try{s.ws.send(bytes(ptr,len));return 1;}catch{s.state=3;return -1;}
    };
    env.kestrel_ws_len=id=>sockets.get(id>>>0)?.queue[0]?.length??-1;
    env.kestrel_ws_take=(id,ptr,len)=>{
      const q=sockets.get(id>>>0)?.queue;
      if(q?.[0]?.length!==len)return 0;
      bytes(ptr,len).set(q.shift());
      return 1;
    };
    env.kestrel_ws_close=id=>{
      const s=sockets.get(id>>>0);
      if(!s)return;
      sockets.delete(id>>>0);
      s.state=2;s.queue.length=0;
      try{s.ws.close();}catch{}
    };
  }
});
