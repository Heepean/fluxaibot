const http=require('http');
function j(url){return new Promise((res,rej)=>{http.get(url,r=>{let b='';r.on('data',c=>b+=c);r.on('end',()=>{try{res(JSON.parse(b))}catch(e){rej(e)}})}).on('error',rej)})}
async function main(){
  const targets=await j('http://127.0.0.1:9444/json/list'); const page=targets.find(t=>t.type==='page'&&t.url.includes('12347'));
  const ws=new WebSocket(page.webSocketDebuggerUrl); const p=new Map(); let id=0;
  ws.onmessage=e=>{const m=JSON.parse(e.data);if(m.id&&p.has(m.id)){p.get(m.id)(m);p.delete(m.id)}};
  await new Promise((res,rej)=>{ws.onopen=res;ws.onerror=rej});
  const cmd=(method,params={})=>new Promise(res=>{const i=++id;p.set(i,res);ws.send(JSON.stringify({id:i,method,params}))});
  const ev=async x=>{const r=await cmd('Runtime.evaluate',{expression:x,awaitPromise:true,returnByValue:true});if(r.result?.exceptionDetails)throw new Error(JSON.stringify(r.result.exceptionDetails));return r.result?.result?.value};
  await new Promise(r=>setTimeout(r,1500));
  console.log(await ev(`({model: document.getElementById('modelName')?.textContent, hint: document.getElementById('modelHint')?.textContent, prompt: document.getElementById('prompt')?.value.slice(0,60), select: document.getElementById('modelSelect')?.value, status: document.getElementById('status')?.textContent, error: document.getElementById('error')?.hidden ? '' : document.getElementById('error')?.textContent})`));
  await ev(`(() => { const s=document.getElementById('modelSelect'); s.value='ltx'; s.dispatchEvent(new Event('change',{bubbles:true})); })()`);
  await new Promise(r=>setTimeout(r,700));
  console.log(await ev(`({model: document.getElementById('modelName')?.textContent, hint: document.getElementById('modelHint')?.textContent, steps: document.getElementById('steps')?.value, width: document.getElementById('width')?.value, frames: document.getElementById('frames')?.value, status: document.getElementById('status')?.textContent, error: document.getElementById('error')?.hidden ? '' : document.getElementById('error')?.textContent})`));
  ws.close();
}
main().catch(e=>{console.error(e.stack||String(e));process.exit(1)});
