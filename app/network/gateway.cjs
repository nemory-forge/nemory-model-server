'use strict';
const http = require('node:http');
const https = require('node:https');
const fs = require('node:fs');
const net = require('node:net');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { X509Certificate, timingSafeEqual } = require('node:crypto');
const {readBudgets, checkBudget, MemoryAdmissionError} = require('./model-memory.cjs');
const { startTracker, makeRecorder } = require('./model-tracker.cjs');

function validate(c) {
  if (!c || typeof c.localEnabled !== 'boolean' || typeof c.lanEnabled !== 'boolean') throw new Error('Ungültige Zugriffseinstellungen.');
  if (!net.isIPv4(c.lanAddress)) throw new Error('Eine gültige IPv4-Adresse ist erforderlich.');
  for (const name of ['httpPort','httpsPort','internalPort']) {
    if (!Number.isInteger(c[name]) || c[name] < 1024 || c[name] > 65535) throw new Error('Ungültiger Port: ' + name);
  }
  if (new Set([c.httpPort,c.httpsPort,c.internalPort]).size !== 3) throw new Error('Die drei Ports müssen unterschiedlich sein.');
}
function handler(internalPort, emit = (event) => console.log('NMS_API ' + JSON.stringify(event))) {
  return (req,res,buffered) => {
    const endpoint = (req.url || '').split('?',1)[0];
    const tracked = req.method === 'POST' && ['/v1/chat/completions','/v1/completions','/completion','/v1/embeddings'].includes(endpoint);
    const started = Date.now();
    let model=null, usage=null, requestBody='', responseBody='', sseBuffer='';
    const limit=2*1024*1024;
    const parseUsage = (object) => {
      const u=object && object.usage;
      if(u && Number.isSafeInteger(u.prompt_tokens) && u.prompt_tokens>=0 && Number.isSafeInteger(u.completion_tokens) && u.completion_tokens>=0)
        usage={inputTokens:u.prompt_tokens,outputTokens:u.completion_tokens};
    };
    const readModel = (body) => {
      try { const value=JSON.parse(body); if(typeof value.model==='string' && /^[A-Za-z0-9._/-]{1,160}$/.test(value.model)) model=value.model; }
      catch (_) {}
    };
    if (tracked && buffered) readModel(buffered);
    if (tracked && !buffered) {
      req.on('data',chunk=>{if(requestBody!==null){requestBody+=chunk.toString('utf8');if(requestBody.length>limit)requestBody=null;}});
      req.on('end',()=>{readModel(requestBody);requestBody=null;});
    }
    const safeEmit = (state) => { if (!tracked) return; try {emit({time:new Date().toISOString(),endpoint,state,protocol:req.socket.encrypted?'HTTPS':'HTTP',status:res.statusCode,durationMs:Date.now()-started,...(model?{model}:{}),...(usage||{})});} catch (_) {} };
    if (tracked) safeEmit('started');
    res.once('finish',()=>safeEmit('finished'));
    res.once('close',()=>{if(!res.writableFinished)safeEmit('aborted');});
    const headers={...req.headers,host:`127.0.0.1:${internalPort}`};delete headers.connection;
    const upstream=http.request({host:'127.0.0.1',port:internalPort,method:req.method,path:req.url,headers,timeout:3600000},back=>{
      const h={...back.headers};delete h.connection;delete h['transfer-encoding'];res.writeHead(back.statusCode,h);
      if(tracked && (!h['content-encoding'] || h['content-encoding']==='identity')){
        const isSse=String(h['content-type']||'').includes('text/event-stream');
        back.on('data',chunk=>{
          if(isSse){
            sseBuffer+=chunk.toString('utf8');
            if(sseBuffer.length>limit){sseBuffer='';return;}
            const lines=sseBuffer.split('\n');sseBuffer=lines.pop();
            for(const line of lines)if(line.startsWith('data:')){try{parseUsage(JSON.parse(line.slice(5).trim()))}catch(_){}}
          }else if(responseBody!==null){responseBody+=chunk.toString('utf8');if(responseBody.length>limit)responseBody=null;}
        });
        back.on('end',()=>{if(!isSse && responseBody!==null)try{parseUsage(JSON.parse(responseBody))}catch(_){}responseBody=null;sseBuffer='';});
      }
      back.pipe(res);
    });
    upstream.on('error',()=>{if(!res.headersSent)res.writeHead(502,{'content-type':'application/json'});if(!res.writableEnded)res.end('{"error":"Modellserver nicht erreichbar"}');});
    upstream.on('timeout',()=>upstream.destroy());req.on('aborted',()=>upstream.destroy());res.on('close',()=>{if(!res.writableFinished)upstream.destroy();});if (buffered) upstream.end(buffered); else req.pipe(upstream);
  };
}
function discoveryArgs(config, servers) {
  if (!config.lanEnabled || config.lanAddress.startsWith('127.')) return [];
  return servers.flatMap(server => {
    const bound = server.address();
    if (!bound || bound.address !== config.lanAddress || !bound.port) return [];
    return [(server instanceof https.Server ? 'https' : 'http') + ':' + bound.port];
  });
}

function startDiscovery(config, servers) {
  const endpoints = discoveryArgs(config, servers);
  const executable = path.join(__dirname, 'runtime', 'nms-mdns.exe');
  if (!endpoints.length || !fs.existsSync(executable)) return () => {};
  const announcer = spawn(executable, [config.lanAddress, ...endpoints], {
    // Let the helper outlive a Windows Stop-Process long enough to read EOF
    // and send the goodbye records.
    detached: true, windowsHide: true, stdio: ['pipe', 'ignore', 'inherit'],
  });
  announcer.on('error', error => console.error('mDNS konnte nicht gestartet werden: ' + error.message));
  announcer.stdin.on('error', () => {}); // The announcer may have already exited.
  return () => announcer.stdin.end();
}

function routerKeys(configDir, securityDir) {
  const access=JSON.parse(fs.readFileSync(path.join(configDir,'server-access.json'),'utf8'));
  if(typeof access.apiKeyEnabled!=='boolean')throw new Error('Ungültige Zugangskonfiguration.');
  if(!access.apiKeyEnabled)return [];
  const keys=fs.readFileSync(path.join(securityDir,'api-key.txt'),'utf8').split(/\r?\n/).map(s=>s.trim()).filter(Boolean);
  if(!keys.length)throw new Error('API-Schlüssel fehlt.');
  return keys;
}

function routerHeaders(configDir,securityDir){
  const [key]=routerKeys(configDir,securityDir);
  return key?{authorization:'Bearer '+key}:{};
}

function routerModels(port, headers) {
  return new Promise((resolve, reject) => {
    const req=http.get({host:'127.0.0.1',port,path:'/v1/models',headers,timeout:4000}, res => {
      let body='';
      res.setEncoding('utf8');
      res.on('data', chunk => {body+=chunk;if(body.length>4*1024*1024)req.destroy(new Error('Modellliste ist zu groß.'));});
      res.on('error',reject);
      res.on('end', () => {
        try {
          const data=JSON.parse(body).data;
          if(res.statusCode!==200 || !Array.isArray(data)) throw new Error('Modellliste ist nicht erreichbar.');
          resolve(data);
        } catch(error) {reject(error);}
      });
    });
    req.on('error', reject);
    req.on('timeout',()=>req.destroy(new Error('Modellliste antwortet nicht.')));
  });
}

function withMemoryAdmission(proxy, {root, keys, models, check=checkBudget}) {
  const pending = new Map();
  let queue = Promise.resolve();
  function checkOnce(id, profile) {
    if (pending.has(id)) return pending.get(id);
    const checking = queue.then(() => check(root, profile));
    queue = checking.catch(()=>{});
    pending.set(id, checking);
    return checking.finally(() => pending.delete(id));
  }
  return (req,res) => {
    (async () => {
      const url = new URL(req.url || '/', 'http://127.0.0.1');
      const explicitLoad = req.method === 'POST' && url.pathname === '/models/load';
      const allowAutoload = url.searchParams.get('autoload') !== 'false' || explicitLoad;
      const modelPost = req.method === 'POST' && url.pathname !== '/models/unload' && url.pathname !== '/props';
      if (!allowAutoload || (!modelPost && !url.searchParams.has('model'))) return proxy(req,res);
      const rules = readBudgets(path.join(root, 'config', 'models.ini'));
      if (!rules.size) return proxy(req,res);
      const allowedKeys=keys();
      const auth={};
      if (allowedKeys.length) {
        const actual = Buffer.from(req.headers.authorization || '');
        const allowed=allowedKeys.some(key=>{
          const expected=Buffer.from('Bearer '+key);
          return actual.length===expected.length && timingSafeEqual(actual,expected);
        });
        if (!allowed) return proxy(req,res);
        auth.authorization=req.headers.authorization;
      }

      let buffered, selected=url.searchParams.get('model');
      if (modelPost) {
        const media = String(req.headers['content-type'] || '').split(';')[0].trim().toLowerCase();
        const encoding=String(req.headers['content-encoding'] || 'identity').toLowerCase();
        if ((media && media !== 'application/json') || encoding !== 'identity') {
          throw new MemoryAdmissionError('model_budget_requires_json', 'Für die RAM-Prüfung muss die Modellanfrage als JSON gesendet werden.');
        }
        const limit=64*1024*1024;
        const chunks=[];
        let received=0;
        // Keep the normal proxy streaming path for installations without RAM budgets.
        for await (const chunk of req.iterator({destroyOnReturn:false})) {
          received+=chunk.length;
          if(received>limit) {
            req.resume();
            throw new MemoryAdmissionError('request_too_large_for_memory_check', 'Die Modellanfrage ist für die RAM-Prüfung zu groß.');
          }
          chunks.push(chunk);
        }
        buffered=Buffer.concat(chunks,received);
        try {
          const payload=JSON.parse(buffered);
          if (typeof payload?.model === 'string') selected=payload.model;
        } catch (_) {
          if (buffered.length) throw new MemoryAdmissionError('invalid_model_request', 'Die Modellanfrage enthält ungültiges JSON.');
        }
      }
      if (res.destroyed) return;
      const list = await models(auth);
      if (modelPost && !selected && list.length>1) {
        throw new MemoryAdmissionError('model_required_for_memory_check', 'Bitte eine Modell-ID für die RAM-Prüfung angeben.');
      }
      const requested=selected
        ? list.find(v=>v.id===selected || (Array.isArray(v.aliases) && v.aliases.includes(selected)))
        : list.length===1 ? list[0] : undefined;
      const id=requested?.id || selected;
      if (typeof id === 'string') {
        const profile = rules.get(id.toLowerCase());
        if (profile && !['loaded','loading'].includes(requested?.status?.value)) await checkOnce(id.toLowerCase(),profile);
      }
      if (!res.destroyed) proxy(req,res,buffered);
    })().catch(error => {
      if (res.destroyed || res.headersSent) return;
      const memoryError=error instanceof MemoryAdmissionError;
      const code=memoryError ? error.code : 'memory_check_unavailable';
      const status=code==='request_too_large_for_memory_check'?413
        : code==='model_budget_requires_json'?415
        : ['invalid_memory_budget','invalid_model_request','model_required_for_memory_check'].includes(code)?400:503;
      const message=memoryError ? error.message : 'RAM-Prüfung konnte nicht ausgeführt werden.';
      res.writeHead(status,{'content-type':'application/json; charset=utf-8'});
      res.end(JSON.stringify({error:{type:'memory_admission',code,message}}));
    });
  };
}

async function startGateway(config, securityDir) {
  validate(config);
  const options={key:fs.readFileSync(path.join(securityDir,'server-key.pem')),cert:fs.readFileSync(path.join(securityDir,'server-cert.pem')),minVersion:'TLSv1.2'};
  const cert=new X509Certificate(options.cert);
  if(config.localEnabled && !cert.checkIP('127.0.0.1')) throw new Error('Das HTTPS-Zertifikat gilt nicht für 127.0.0.1.');
  if(config.lanEnabled && !cert.checkIP(config.lanAddress)) throw new Error('Das HTTPS-Zertifikat gilt nicht für die gewählte Netzwerkadresse.');
  const hosts=[];if(config.localEnabled) hosts.push('127.0.0.1'); if(config.lanEnabled && !hosts.includes(config.lanAddress))hosts.push(config.lanAddress);
  const servers=[];
  const root=path.dirname(securityDir);
  const guard=withMemoryAdmission(handler(config.internalPort),{
    root, keys:()=>routerKeys(path.join(root,'config'),securityDir),
    models:auth=>routerModels(config.internalPort,auth),
  });
  try {
    for (const host of hosts) for(const protocol of ['http','https']) {
      const server=protocol==='http'?http.createServer(guard):https.createServer(options,guard);
      server.requestTimeout=0;server.headersTimeout=60000;
      server.on('clientError',(_err,socket)=>{if(socket.writable)socket.end('HTTP/1.1 400 Bad Request\r\n\r\n');});
      servers.push(server);
      const port=protocol==='http'?config.httpPort:config.httpsPort;
      await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(port,host,()=>{server.removeListener('error',reject);resolve();});});
      console.log(`${protocol.toUpperCase()} bereit auf ${host}:${port}`);
    }
  } catch(err) {await Promise.all(servers.map(s=>new Promise(r=>s.close(()=>r()))));throw err;}
  return servers;
}
if(require.main===module) {
  const configPath=process.argv[2],securityDir=process.argv[3];
  (async()=>{const c=JSON.parse(fs.readFileSync(configPath,'utf8'));const servers=await startGateway(c,securityDir);
    const configDir=path.dirname(configPath);let lastTrackerWarning=0;
    const stopTracker=startTracker({port:c.internalPort,headers:()=>routerHeaders(configDir,securityDir),record:makeRecorder(configDir),onError:()=>{if(Date.now()-lastTrackerWarning>60000){lastTrackerWarning=Date.now();console.error('Modellstatus konnte nicht gespeichert werden.')}}});
    const stopDiscovery=startDiscovery(c,servers);
    if(!servers.length) setInterval(()=>{},3600000);
    const stop=()=>{stopDiscovery();stopTracker();for(const s of servers)s.close();setTimeout(()=>process.exit(0),1000).unref();if(!servers.length)process.exit(0);};
    process.on('SIGINT',stop);process.on('SIGTERM',stop);
  })().catch(e=>{console.error('Gateway-Fehler: '+e.message);process.exit(1);});
}
module.exports={startGateway,validate,handler,routerHeaders,discoveryArgs,withMemoryAdmission};
