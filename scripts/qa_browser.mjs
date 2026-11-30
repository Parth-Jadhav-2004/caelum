import fs from "node:fs/promises";
import path from "node:path";

const [action, profile, url, browser] = process.argv.slice(2);
const delay = (ms) => new Promise(resolve => setTimeout(resolve, ms));
async function waitFor(check, seconds=18) {
  const until = Date.now()+seconds*1000;
  while (Date.now()<until) {
    try {const value=await check(); if(value)return value} catch {}
    await delay(150);
  }
  throw new Error("browser setup timeout");
}
const version = await waitFor(async () => {
  const text=await fs.readFile(path.join(profile, "DevToolsActivePort"),"utf8");
  return (await fetch("http://127.0.0.1:"+text.split(/\r?\n/)[0]+"/json/version")).json();
});
const ws = new WebSocket(version.webSocketDebuggerUrl);
await new Promise((ok,fail)=>{ws.onopen=ok;ws.onerror=fail});
let id=0;
function call(method, params={}, sessionId) {
  const myId=++id;
  return new Promise((ok,fail)=>{
    const reply=ev=>{const m=JSON.parse(ev.data); if(m.id!==myId)return;ws.removeEventListener("message",reply);m.error?fail(new Error(JSON.stringify(m.error))):ok(m.result)};
    ws.addEventListener("message",reply);
    ws.send(JSON.stringify({id:myId,method,params,sessionId}));
  });
}
try {
 let targetId;
 if(action==="prepare") {
    const options={url,newWindow:browser!=="aside"};
    // A fresh Aside profile can open its debugging endpoint before the first window.
    let created;
    for (let attempt=0; ; attempt++) {
      try {created=await call("Target.createTarget",options);break}
      catch (err) {
        if (attempt>=60 || !String(err).includes("no browser is open")) throw err;
        await delay(250);
      }
    }
    targetId=created.targetId;
    await fs.writeFile(path.join(profile,"qa-target"),targetId);
 } else targetId=await fs.readFile(path.join(profile,"qa-target"),"utf8");
 const {sessionId}=await call("Target.attachToTarget",{targetId,flatten:true});
 const evaluate=async expression=>(await call("Runtime.evaluate",{expression,returnByValue:true},sessionId)).result.value;
 if (action==="prepare"||action==="focus") {
   await call("Target.activateTarget",{targetId});
   await call("Page.bringToFront",{},sessionId);
   await waitFor(()=>evaluate('!!document.getElementById("field")'));
   await evaluate('document.getElementById("field").focus()');
 } else console.log(await evaluate('document.getElementById("field").value ?? document.getElementById("field").textContent'));
} finally {ws.close()}
