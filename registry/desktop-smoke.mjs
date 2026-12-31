import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { createServer as createSocket } from "node:net";
import fs from "node:fs/promises";
import path from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { encodeRegister } from "./sign.mjs";

const base = path.resolve(process.argv[2] ?? "build/package-registry-test");
const exe = path.join(base, "Nemory Model Server Test.exe");
const fixture = await fs.mkdtemp(path.join(base,"desktop-"));
const modelRoot = path.join(fixture,"models");
const serverRoot = path.join(fixture,"server");
const seed = JSON.parse(await fs.readFile(new URL("./packages.json",import.meta.url),"utf8"));
const privateKey = await fs.readFile(path.join(base,"key.pem"),"utf8");
const publicKey = await fs.readFile(path.join(base,"public.txt"),"utf8");
const fixtureRepo = "ggml-org/models-moved";
const fixtureRevision = "499bc8821c6b12b4e53c5bffcb21ec206f212d81";
const first = "tinyllamas/split/stories15M-q8_0-00001-of-00003.gguf";
const label = "Neue Registervariante – TinyLlama Q8";
async function freePort() {
  const socket=createSocket();
  await new Promise((resolve,reject)=>socket.once("error",reject).listen(0,"127.0.0.1",resolve));
  const port=socket.address().port;
  await new Promise(resolve=>socket.close(resolve));
  return port;
}
const port = await freePort();
let envelope;
let updates = 0;
const feed = createServer((_,response) => {
  updates++;
  if (!envelope) {response.writeHead(404).end();return;}
  response.writeHead(200,{"content-type":"application/json"}).end(envelope);
});
const sourceHash = createHash("sha256").update(await fs.readFile(exe)).digest("hex");
const sourceRegistry = () => ({
  ...seed,sequence:seed.sequence+1,variants:[...seed.variants,{
    repo:fixtureRepo,revision:fixtureRevision,label,
    main:{path:first,size:10517152,sha256:"8a3a74042ae05dda34985dff2d49adf2ee3f9d0fd73b03fa6cc4307c924e4040"},
    layouts:[{runtime:"llama",parts:[
      {path:first.replace("00001","00002"),size:10381216,sha256:"4a70d35fdd275b054c29979da9c5d27e7045f011fdf11f736a652a03b1ffb355"},
      {path:first.replace("00001","00003"),size:5773312,sha256:"b2d72a3315df3e2834be32adbbc737ca02cc443125e26bbc2cfe8695ec3814bc"},
    ],options:[]}],
  }]
});
const digestOf = async file => createHash("sha256").update(await fs.readFile(file)).digest("hex");

async function until(read, label, timeout=30_000) {
  const end=Date.now()+timeout;
  do {
    const value=await read();
    if (value) return value;
    await wait(180);
  } while (Date.now()<end);
  throw Error("Timed out: "+label);
}
await fs.mkdir(path.join(serverRoot,"config"),{recursive:true});
await fs.mkdir(modelRoot);
await fs.writeFile(path.join(serverRoot,"launcher.ps1"),"# Isolated desktop acceptance test");
await fs.writeFile(path.join(serverRoot,"config","models.ini"),"version = 1\n");
await fs.writeFile(path.join(serverRoot,"config","api-network.json"),JSON.stringify({
  localEnabled:false,lanEnabled:false,lanAddress:"127.0.0.1",httpPort:61464,httpsPort:61465,internalPort:61466
}));
await new Promise((resolve,reject) => feed.once("error",reject).listen(0,"127.0.0.1",resolve));
const args = [
  "--server-root-hex="+Buffer.from(serverRoot).toString("hex"),
  "--model-root-hex="+Buffer.from(modelRoot).toString("hex"),
];
const app = spawn(exe,args,{env:{...process.env,
  NMS_REGISTRY_TEST_CACHE:path.join(fixture,"registry-cache"),
  NMS_REGISTRY_TEST_URL:`http://127.0.0.1:${feed.address().port}/package-registry.json`,
  WEBVIEW2_USER_DATA_FOLDER:path.join(fixture,"webview"),
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:`--remote-debugging-port=${port} --remote-debugging-address=127.0.0.1`,
},stdio:"ignore"});
let ws;
try {
  const endpoint=await until(async()=>{
    try {
      return (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find(entry=>entry.type==="page")?.webSocketDebuggerUrl;
    } catch {return undefined;}
  },"WebView2 instance");
  ws=new WebSocket(endpoint);
  await new Promise((resolve,reject)=>{ws.addEventListener("open",resolve,{once:true});ws.addEventListener("error",reject,{once:true});});
  let id=0;
  const messages=new Map();
  ws.onmessage=event=>{
    const incoming=JSON.parse(event.data);
    const resolve=messages.get(incoming.id);
    if (resolve) {messages.delete(incoming.id);resolve(incoming);}
  };
  async function evaluate(expression) {
    const requestId=++id;
    const message=await new Promise(resolve=>{
      messages.set(requestId,resolve);
      ws.send(JSON.stringify({id:requestId,method:"Runtime.evaluate",params:{expression,awaitPromise:true,returnByValue:true}}));
    });
    if(message.error)throw Error(message.error.message);
    const {result,exceptionDetails}=message.result;
    if(exceptionDetails)throw Error(exceptionDetails.exception?.description??exceptionDetails.exception?.value??exceptionDetails.text);
    return result?.value;
  }
  const invoke=(command,args={})=>evaluate(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)},${JSON.stringify(args)})`);
  const appears=label=>evaluate(`document.body?.innerText.includes(${JSON.stringify(label)})`);
  const click=(selector,label)=>evaluate(`(()=>{const e=[...document.querySelectorAll(${JSON.stringify(selector)})].find(e=>e.textContent.trim().includes(${JSON.stringify(label)}));if(!e||e.disabled)return false;e.click();return true;})()`);
  const tab=label=>until(()=>click("nav button",label),`tab ${label}`);
  const openCatalog=async()=>{
    await tab("Modellkatalog");
    await until(()=>evaluate(`(()=>{const input=[...document.querySelectorAll('input')].find(e=>e.type==='text'&&!e.readOnly);if(!input)return false;Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(input,${JSON.stringify(fixtureRepo)});input.dispatchEvent(new Event('input',{bubbles:true}));return true;})()`),"catalog input");
    await until(()=>click("button","Suchen"),"search");
    await until(()=>evaluate(`(()=>{const e=[...document.querySelectorAll('button')].find(e=>[...e.querySelectorAll('b,strong')].some(child=>child.textContent.trim()===${JSON.stringify(fixtureRepo)}));if(!e)return false;e.click();return true;})()`),"exact repository in search",60_000);
    await until(()=>appears("Herausgeber"),"repository details loaded",60_000);
  };
  await until(()=>appears("Meine Modelle"),"desktop shell");
  const context=await invoke("get_launch_context");
  assert.equal(context.serverRoot,serverRoot);
  assert.equal(context.developmentModelRoot,modelRoot);
  assert.deepEqual(await invoke("package_registry_status"),{sequence:seed.sequence,variants:seed.variants.length,configured:true});
  assert.deepEqual((await invoke("hub_details",{repo:fixtureRepo,hfToken:null})).registeredVariants,[]);
  await openCatalog();
  assert.equal(await appears(label),false);
  console.log("Bundled register active; new package absent before publication");

  // Create and sign the first record for this variant AFTER the EXE has started.
  const next=sourceRegistry();
  envelope=encodeRegister(next,privateKey,publicKey);
  await tab("Einstellungen");
  await until(()=>click("button","Paketregister aktualisieren"),"registry refresh button");
  await until(()=>appears(`Registerstand ${next.sequence} · ${next.variants.length} Varianten`),"updated registry visible");
  await openCatalog();
  try { await until(()=>appears(label),"new registered package in catalogue",12000); }
  catch(error) { console.error((await evaluate("document.body.innerText")).slice(0,2000)); throw error; }
  const details=await invoke("hub_details",{repo:fixtureRepo,hfToken:null});
  assert.equal(details.registeredVariants[0].layouts[0].parts.length,2);
  assert.ok(updates>0);
  assert.equal(await digestOf(exe),sourceHash);
  console.log("Same running EXE recognised registry revision "+next.sequence+" and all three declared files");

  const corrupted=JSON.parse(envelope);
  corrupted.payload=Buffer.from(JSON.stringify({...next,sequence:next.sequence+1})).toString("base64");
  envelope=JSON.stringify(corrupted);
  await assert.rejects(invoke("refresh_package_registry"),/Signatur|signature/i);
  assert.equal((await invoke("package_registry_status")).sequence,next.sequence);
  envelope=encodeRegister(seed,privateKey,publicKey);
  await assert.rejects(invoke("refresh_package_registry"),/älter|older/i);
  envelope=encodeRegister(next,privateKey,publicKey);
  console.log("Invalid signature and signed rollback rejected; active revision retained");

  assert.equal(await click("button","Modellpaket herunterladen"),true);
  const completed=await until(async()=>{
    const job=(await invoke("package_status")).find(row=>row.modelFile===first);
    if (["error","registration_pending"].includes(job?.status))throw Error(job.message);
    return job?.status==="complete" && job;
  },"real public Hub package download and profile registration",120_000);
  assert.equal(completed.registrySequence,next.sequence);
  assert.equal(completed.completed,3);
  assert.equal(completed.total,3);
  let snapshot=await invoke("server_snapshot",{serverRoot});
  assert.equal(snapshot.profiles.length,1);
  assert.match(snapshot.profiles[0].path,/00001-of-00003\.gguf$/);
  const initial=next.variants.at(-1), assets=[initial.main,...initial.layouts[0].parts];
  const files=assets.map(asset=>path.join(modelRoot,fixtureRepo,asset.path));
  assert.deepEqual(await Promise.all(files.map(digestOf)),assets.map(asset=>asset.sha256));
  console.log("Three real Hub shards downloaded, hash-verified and registered from the catalogue");

  let usage=await invoke("model_store_usage",{modelRoot});
  assert.equal(usage.reclaimableBytes,0);
  assert.equal(usage.sharedBytes,assets.reduce((sum,asset)=>sum+asset.size,0));
  const oldCopy=path.join(modelRoot,"old-copy",path.basename(files[0]));
  await fs.mkdir(path.dirname(oldCopy));
  await fs.copyFile(files[0],oldCopy);
  await fs.copyFile(files[0]+".nms-info.json",oldCopy+".nms-info.json");
  const distinct=await fs.stat(oldCopy,{bigint:true});
  assert.notEqual(distinct.ino,(await fs.stat(files[0],{bigint:true})).ino);
  const adoption=await invoke("preview_model_store_adoption",{modelRoot});
  assert.equal(adoption.savingsBytes,assets[0].size);
  assert.equal((await invoke("adopt_model_store_copies",{modelRoot,serverRoot,expected:adoption.candidates})).savingsBytes,0);
  assert.equal((await fs.stat(oldCopy,{bigint:true})).ino,(await fs.stat(files[0],{bigint:true})).ino);
  await fs.unlink(oldCopy);
  await fs.unlink(oldCopy+".nms-info.json");
  console.log("An existing verified copy was consolidated without changing either path");
  const unknown=path.join(modelRoot,"keep-unmanaged.txt");
  await fs.writeFile(unknown,"unmanaged");
  const saved=path.join(modelRoot,"renamed-weights.gguf");
  await fs.rename(files[0],saved);
  await fs.unlink(files[0]+".nms-info.json");
  for (const [index,file] of files.slice(1).entries()) {
    await fs.rename(file,path.join(modelRoot,`arbitrary-member-${index}.gguf`));
    await fs.unlink(file+".nms-info.json");
  }
  const manual=await invoke("inspect_registered_model",{modelRoot,modelFile:saved});
  assert.equal(manual.variants[0].label,label);
  const fields={serverRoot,modelRoot,modelFile:saved,request:{repo:fixtureRepo,revision:fixtureRevision,main:first,runtime:"llama",selections:[]}};
  await tab("Meine Modelle");
  await until(()=>click("button","Aktualisieren"),"scan model folder");
  await until(()=>evaluate(`(()=>{const add=[...document.querySelectorAll('button.file-add-icon')].find(button=>button.getAttribute('aria-label')?.includes('renamed-weights.gguf'));if(!add||add.disabled)return false;add.click();return true;})()`),"registered main in My Models");
  await until(()=>appears(label),"registered model variant in My Models");
  await until(()=>click("button","Registriertes Paket hinzufügen"),"register renamed package");
  const manualProfileBeforeCleanup=await until(async()=>{
    snapshot=await invoke("server_snapshot",{serverRoot});
    return snapshot.profiles.find(row=>/\.nms-store[/\\]layouts[/\\]/.test(row.path));
  },"new profile from local package");
  const manualId=manualProfileBeforeCleanup.id;
  assert.equal(await invoke("add_registered_model",fields),manualId);
  console.log("Manually renamed main and two parts matched by hash, reassembled and added idempotently");

  const id2=await invoke("start_download",{repo:fixtureRepo,revision:fixtureRevision,file:first,modelRoot,hfToken:null,serverRoot:null});
  await until(async()=>{
    const job=(await invoke("download_status")).find(row=>row.id===id2);
    if(job?.status==="error")throw Error(job.message);
    return job?.status==="complete";
  },"reusing verified bytes");
  const [original,download]=await Promise.all([fs.stat(saved,{bigint:true}),fs.stat(files[0],{bigint:true})]);
  assert.equal(original.ino,download.ino);
  assert.ok(download.nlink>=4n);
  usage=await invoke("model_store_usage",{modelRoot});
  assert.equal(usage.reclaimableBytes,0);
  const manualProfile=snapshot.profiles.find(row=>row.id===manualId);
  const old=snapshot.profiles.find(row=>row.id!==manualId);
  for (const [index] of assets.entries()) {
    await fs.unlink(manualProfile.path.replace("00001",String(index+1).padStart(5,"0")));
  }
  await fs.unlink(files[0]);
  for (const {id} of [manualProfile,old]) {
    const removal=await invoke("prepare_model_removal",{serverRoot,modelRoot,id});
    assert.equal(removal.files.length,0);
    await invoke("remove_model",{serverRoot,modelRoot,id,expected:removal});
  }
  assert.equal((await invoke("model_store_usage",{modelRoot})).reclaimableBytes,0);
  await fs.unlink(saved);
  await fs.unlink(path.join(modelRoot,"arbitrary-member-0.gguf"));
  await fs.unlink(path.join(modelRoot,"arbitrary-member-1.gguf"));
  usage=await invoke("model_store_usage",{modelRoot});
  assert.equal(usage.reclaimableBytes,assets.reduce((sum,asset)=>sum+asset.size,0));
  assert.equal((await invoke("package_status")).length,0);
  const stale=path.join(modelRoot,"leased.gguf");
  await fs.link(path.join(modelRoot,".nms-store","objects",assets[0].sha256),stale);
  await assert.rejects(invoke("reclaim_model_store",{modelRoot,expected:usage.reclaimable}),/geändert|changed/i);
  await fs.unlink(stale);
  usage=await invoke("model_store_usage",{modelRoot});
  assert.equal((await invoke("reclaim_model_store",{modelRoot,expected:usage.reclaimable})).sharedBytes,0);
  assert.equal(await fs.readFile(unknown,"utf8"),"unmanaged");
  console.log("NTFS reused existing bytes; cleanup refused a stale preview and freed only unreferenced data");
  console.log("EXE SHA-256 "+sourceHash);
} finally {
  ws?.close();
  app.kill();
  feed.close();
}
