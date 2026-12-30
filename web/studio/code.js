// Display-only Rust highlighting. The editable buffer is always a native
// textarea. rustc owns parsing, validation and compilation.
const rustKeywords=new Set(("as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while").split(" "));
const rustPrimitives=new Set(("bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize").split(" "));
function rustMarkup(source) {
  // Escape all portions of the user's input before attaching spans. For a
  // large paste above the build limit, keep editing available in plain text.
  if(source.length>32768)return escapeText(source);
  const tokens=/\/\/[^\n]*|\/\*[\s\S]*?(?:\*\/|$)|"(?:\\[^\n]|[^"\\\n])*"?|'(?:\\.|[^'\\\n])'|[a-zA-Z_]\w*!?|\b(?:0[xX][a-fA-F0-9_]+|0[bB][01_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)(?:[ufi](?:8|16|32|64|128|size))?/g;
  let pos=0,out="";
  for(const match of source.matchAll(tokens)){
    const t=match[0],i=match.index;
    out+=escapeText(source.slice(pos,i));
    const kind=t.startsWith("/")?"comment":t[0]==='"'||t[0]==="'"?"string":
      /\d/.test(t[0])?"number":rustKeywords.has(t)?"keyword":
      rustPrimitives.has(t)||/[A-Z]/.test(t[0])?"type":
      t.endsWith("!")||source[i+t.length]==="("?"function":null;
    out+=kind?`<span class="rs-${kind}">${escapeText(t)}</span>`:escapeText(t);
    pos=i+t.length;
  }
  return out+escapeText(source.slice(pos));
}
function trackRustBuffer(area) {
  const ink=$("rust-ink"),gutter=$("rust-lines"),wrap=$("rust-buffer");
  const caret=$("rust-caret"),jump=$("rust-jump"),active=$("rust-line");
  let lastText=null,previousCount=-1,diagnostic=null;
  const lineHeight=parseFloat(getComputedStyle(area).lineHeight);
  function where(){
    const code=area.value,at=area.selectionStart;
    const head=code.slice(0,at),row=head.split("\n").length;
    const col=Array.from(head.slice(head.lastIndexOf("\n")+1)).length+1;
    caret.textContent=`Ln ${row}, Col ${col}`;
    active.style.transform=`translateY(${(row-1)*lineHeight-area.scrollTop}px)`;
  }
  function scroll(){
    ink.style.transform=`translate(${-area.scrollLeft}px, ${-area.scrollTop}px)`;
    gutter.style.transform=`translateY(${-area.scrollTop}px)`;
    where();
  }
  function redraw(){
    if(lastText!==area.value){
      const count=area.value.split("\n").length;
      ink.innerHTML=rustMarkup(area.value)+"\n";
      lastText=area.value;
      if(count!==previousCount){
        gutter.textContent=Array.from({length:Math.min(count,32769)},(_,i)=>i+1).join("\n");
        previousCount=count;
      }
    }
    scroll();
  }
  function report(text,error) {
    const at=error&&text.match(/^[ \t]*-->[ \t]+.*\.rs:(\d+):(\d+)[ \t]*$/m);
    diagnostic=at?{row:+at[1],col:+at[2],code:area.value}:null;
    jump.hidden=!diagnostic;
    if(diagnostic)jump.textContent=`Go to ${diagnostic.row}:${diagnostic.col}`;
    redraw();
  }
  jump.onclick=()=>{
    if(!diagnostic||diagnostic.code!==area.value)return;
    const {row,col}=diagnostic,lines=area.value.split("\n");
    if(row<1||row>lines.length)return;
    const line=lines[row-1],column=Array.from(line).slice(0,col-1).join("").length;
    const offset=lines.slice(0,row-1).reduce((n,s)=>n+s.length+1,0)+column;
    const len=(line.slice(column).match(/^\w+/)?.[0].length)||1;
    area.focus({preventScroll:true});
    area.setSelectionRange(offset,Math.min(offset+len,area.value.length));
    area.scrollTop=Math.max(0,(row-.5)*lineHeight-area.clientHeight/2+12);
    const unit=gutter.getBoundingClientRect().width/5;
    area.scrollLeft=Math.max(0,column*unit-area.clientWidth/2);
    scroll();
  };
  area.addEventListener("scroll",scroll,{passive:true});
  area.addEventListener("selectionchange",where);
  area.addEventListener("keyup",where);
  area.addEventListener("click",where);
  redraw();
  wrap.classList.add("highlighted");
  return report;
}
function indentRust(area,event){
  if(event.ctrlKey||event.metaKey||event.altKey||event.isComposing)return false;
  const {value,selectionStart:a,selectionEnd:b}=area;
  const start=value.slice(0,a).lastIndexOf("\n")+1;
  if(event.key==="Enter"){
    const prior=value.slice(start,a),base=prior.match(/^[\t ]*/)[0];
    const open=/[{[(]\s*$/.test(prior),indent=base+(open?"    ":"");
    const end=open&&/^[\]})]/.test(value.slice(b,b+1))?"\n"+base:"";
    event.preventDefault();
    area.setRangeText("\n"+indent+end,a,b,"end");
    area.setSelectionRange(a+1+indent.length,a+1+indent.length);
    const row=area.value.slice(0,area.selectionEnd).split("\n").length;
    const y=row*parseFloat(getComputedStyle(area).lineHeight)+24;
    if(y>area.scrollTop+area.clientHeight)area.scrollTop=y-area.clientHeight;
    return true;
  }
  if(event.key!=="Tab")return false;
  event.preventDefault();
  if(a===b&&!event.shiftKey){
    area.setRangeText(" ".repeat(4-(a-start)%4),a,b,"end");
  }else{
    const end=b>a&&value[b-1]==="\n"?b-1:b;
    const lineEnd=value.indexOf("\n",end);
    const before=value.slice(start,lineEnd===-1?value.length:lineEnd);
    const after=event.shiftKey?before.replace(/^(?: {1,4}|\t)/gm,""):before.replace(/^/gm,"    ");
    const shift=after.split("\n")[0].length-before.split("\n")[0].length;
    area.setRangeText(after,start,start+before.length,"end");
    area.setSelectionRange(Math.max(start,a+shift),Math.max(start,b+after.length-before.length));
  }
  return true;
}
