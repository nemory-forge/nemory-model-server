'use strict';
const http = require('node:http');
const https = require('node:https');
const fs = require('node:fs');
const net = require('node:net');
const path = require('node:path');
const os = require('node:os');
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const { StringDecoder } = require('node:string_decoder');
const { X509Certificate, createHash, randomBytes, randomUUID, timingSafeEqual } = require('node:crypto');
const { setTimeout: delay } = require('node:timers/promises');
const {parseProfiles, readBudgets, readProfiles, checkBudget, estimateHost, readLoadedMemory, MemoryAdmissionError} = require('./model-memory.cjs');
const runtimeProfile = require('./runtime-profile.cjs');
const { startTracker, makeRecorder } = require('./model-tracker.cjs');
const { createProfileMetadata, modelDisplayFields, upgradeReasoningProofs } = require('./profile-metadata.cjs');
const { verifyIdleReasoning } = require('./check-profile-capabilities.cjs');
const {contextPath,ContextError,validContext,managementPermission,createContextConfiguration,replacePreset} = require('./profile-context.cjs');
const {createProfileManagement, ProfileError, labels, record, managePath, duplicatePath, preflightPath, loadStatusPath, cachePath} = require('./profile-management.cjs');
const {createPromptCache, cacheSession, cacheSessionHeader} = require('./prompt-cache.cjs');
const {adaptNamespaceTools,hasNamespaceTools,probeNamespaceTools,ResponsesToolError}=require('./responses-tools.cjs');
const responsesEndpoints = new Set(['/v1/responses', '/responses']);
const responsesTokenPaths = new Set(['/v1/responses/input_tokens','/responses/input_tokens']);
const isLlamaWorker=worker=>/^b\d+$/.test(worker?.build ?? '');
const responsesEffortLevels = ['none','minimal','low','medium','high','xhigh'];
const anthropicMessagesPath = '/v1/messages';
const chatCountPath = '/v1/chat/completions/input_tokens';
const chatCompletionPaths = new Set(['/v1/chat/completions','/chat/completions']);
const tokenPreflightPath = '/nms/models/token-preflight';
const tokenReadPaths = new Set(['/apply-template','/tokenize',chatCountPath,'/chat/completions/input_tokens',
  ...responsesTokenPaths,'/v1/messages/count_tokens',tokenPreflightPath]);
const inferenceEndpoints = new Set(['/v1/chat/completions', '/chat/completions', '/v1/completions', '/completions', '/completion', '/v1/embeddings', '/embeddings', '/v1/rerank', '/rerank', '/reranking', anthropicMessagesPath, ...responsesEndpoints]);
const generationEndpoints = new Set([...chatCompletionPaths, ...responsesEndpoints, anthropicMessagesPath, '/v1/completions', '/completions', '/completion']);
const strataGenerationPaths = new Set([...chatCompletionPaths, ...responsesEndpoints, anthropicMessagesPath]);
const strataOperations = Object.freeze({chatCompletions:true,responses:true,anthropicMessages:true,anthropicTokenCount:true,
  embeddings:false,reasoningVerification:false,exactTokenPreflight:false,promptCacheManagement:false,temporaryOverrides:false});
const strataReasoningUnavailable = Object.freeze({state:'complete',outcome:'unsupported',verified:false});
const activityPath = '/nms/model-activity';
const localProfilePath = '/nms/local/profile-files';
const gpuDrainPath = '/nms/local/gpu-drain';
const localCataloguePath = '/nms/local/model-catalogue';
const controlRequests = new WeakSet();
const privateCatalogueRequests = new WeakSet();
const localMonitorPaths = new Set([activityPath,localCataloguePath,'/health','/v1/server','/props','/slots','/metrics']);
const nmsBuildMetadata = null; // Filled from the Windows build when deploying the gateway.

const versionedProfileRoutes = new Map([
  ['', [managePath,'GET, PATCH']], ['context',[contextPath,'PATCH']], ['duplicate',[duplicatePath,'POST']],
  ['load',['/models/load','POST']], ['unload',['/models/unload','POST']], ['load-status',[loadStatusPath,'GET']],
  ['token-preflight',[tokenPreflightPath,'POST']], ['load-preflight',[preflightPath,'POST']], ['cache',[cachePath,'GET, DELETE']],
]);
const profilePath='/v1/profiles/{id}';
const retiredManagementPaths=new Set(['/server-info.json','/models',gpuDrainPath,...Array.from(versionedProfileRoutes.values(),route=>route[0])]);

function retiredManagementPath(pathname) {
  try { return retiredManagementPaths.has(decodeURIComponent(pathname).replace(/\/+/g,'/').replace(/\/$/,'')); }
  catch { return false; }
}

function sendMissingRoute(req,res) {
  req.resume();
  return sendJson(res,404,{error:{code:'route_not_found',message:'Der API-Pfad ist nicht verfügbar.'}});
}

function versionedRoute(pathname) {
  if (pathname==='/v1/server') return {path:'/server-info.json',allow:'GET',route:'/v1/server'};
  if (pathname==='/v1/cache') return {path:cachePath,allow:'GET',route:'/v1/cache'};
  const model=/^\/v1\/models\/([^/]+)$/.exec(pathname);
  if (model) return {path:'/v1/models',allow:'GET',id:model[1],detail:true,route:'/v1/models/{id}'};
  const profile=/^\/v1\/profiles\/([^/]+)(?:\/([a-z-]+))?$/.exec(pathname);
  const target=profile&&versionedProfileRoutes.get(profile[2]??'');
  if (target) return {path:target[0],allow:target[1],id:profile[1],route:profile[2] ? `${profilePath}/${profile[2]}` : profilePath};
}

function modelPathIdentity(encoded) {
  let id;
  try { id=decodeURIComponent(encoded); } catch {}
  if (!id || id.length>512 || /[\u0000-\u0020\u007f]/.test(id))
    throw new RoutedRequestError(400,'invalid_model_request','Die Modell-ID im Pfad ist ungültig.');
  return id;
}

const catalogueIdentityFields=['displayName','quantization','revision','type','description'];
const catalogueCapabilityFields=['nmsGpuSlot','nmsPromptCacheEnabled','limits','modalities','capabilities','nmsReasoningSource',
  'generationDefaults','contextOptions','contextProfiles','modelArchitecture','parameterLabel','parameterCount','runtimeSettings',
  'nmsGpuDevices','nmsGpuAssignmentMissing','nmsConfiguredGpuSlot','nmsRuntime','nmsOperations'];
const normalizedWorkerReads=new Set(['/v1/models','/models','/props']);

function normalizeWorkerRead(req,url) {
  if (req.method!=='GET') return;
  let decoded;
  try { decoded=decodeURIComponent(url.pathname).replace(/\/+/g,'/').replace(/\/$/,''); } catch { return; }
  if (normalizedWorkerReads.has(decoded)) {
    url.pathname=decoded;
    req.url=url.pathname+url.search;
  }
}

function networkModel(model,metadata) {
  const result={id:model.id,object:typeof model.object==='string'?model.object:'model'};
  for (const key of catalogueIdentityFields) if (metadata[key]!==undefined) result[key]=metadata[key];
  if (typeof model.status?.value==='string') result.status={value:model.status.value};
  for (const key of catalogueCapabilityFields) if (metadata[key]!==undefined) result[key]=metadata[key];
  // Keep the existing standard keys and compatibility values consumed by older clients.
  if (typeof model.owned_by==='string') result.owned_by=model.owned_by;
  if (Number.isSafeInteger(model.created)) result.created=model.created;
  if (Number.isSafeInteger(model.context_length)) result.context_length=model.context_length;
  for (const key of ['aliases','tags']) {
    const values=Array.isArray(model[key])?model[key].filter(value=>typeof value==='string' && !/^(?:[a-z]:[\\/]|[\\/])/i.test(value)):[];
    if (values.length) result[key]=values;
  }
  const architecture={};
  for (const key of ['input_modalities','output_modalities']) {
    const values=model.architecture?.[key];
    if (Array.isArray(values)) architecture[key]=values.filter(value=>['text','image','audio','video'].includes(value));
  }
  if (Object.keys(architecture).length) result.architecture=architecture;
  return result;
}

function responsesReasoningOptions(metadata) {
  const reasoning = metadata?.capabilities?.reasoning;
  if (metadata?.nmsReasoningSource !== 'runtime_probe' || metadata.nmsOperations?.responses === false || reasoning?.mode === 'fixed' ||
      !Array.isArray(reasoning?.options)) return [];
  if (reasoning.parameter === 'reasoning_effort') {
    return responsesEffortLevels.filter(level => reasoning.options.includes(level));
  }
  if (reasoning.parameter === 'chat_template_kwargs.enable_thinking' &&
      reasoning.options.includes(false) && reasoning.options.includes(true)) return ['none','high'];
  return [];
}

function translateResponsesEffort(payload, metadata, nativeResponsesEffort) {
  const effort = payload?.reasoning?.effort;
  if (effort == null) return payload;
  const options = responsesReasoningOptions(metadata);
  if (!options.includes(effort)) {
    const message = options.length ? `Unterstützte Werte für reasoning.effort: ${options.join(', ')}.` :
      'Für dieses Profil ist keine Reasoning-Stufe für Responses bestätigt.';
    throw new RoutedRequestError(400,'unsupported_reasoning_effort',message);
  }
  const {parameter} = metadata.capabilities.reasoning;
  const template = payload.chat_template_kwargs;
  const boolean = parameter === 'chat_template_kwargs.enable_thinking';
  const value = boolean ? effort === 'high' : effort;
  if ((Object.hasOwn(payload,'reasoning_effort') && (boolean || payload.reasoning_effort !== value)) ||
      (record(template) && (
        (Object.hasOwn(template,'enable_thinking') && (!boolean || template.enable_thinking !== value)) ||
        (Object.hasOwn(template,'reasoning_effort') && (boolean || template.reasoning_effort !== value))))) {
    throw new RoutedRequestError(400,'conflicting_reasoning_effort','reasoning.effort widerspricht einem direkt gesetzten Reasoning-Parameter.');
  }
  // Strata's Responses renderer reads the nested standard field itself.
  if (nativeResponsesEffort) return payload;
  if (boolean && Object.hasOwn(payload,'chat_template_kwargs') && !record(template)) {
    throw new RoutedRequestError(400,'invalid_reasoning_parameters','chat_template_kwargs muss für die Reasoning-Übersetzung ein Objekt sein.');
  }
  const effective = {...payload,reasoning:{...payload.reasoning}};
  delete effective.reasoning.effort;
  if (!Object.keys(effective.reasoning).length) delete effective.reasoning;
  if (boolean) effective.chat_template_kwargs = {...template,enable_thinking:value};
  else effective.reasoning_effort = value;
  return effective;
}

function sendNetworkCatalogue(res,data,detail) {
  if (detail!==undefined) {
    const model=data.find(model=>model.id===detail || model.aliases?.includes(detail));
    if (!model) return sendJson(res,404,{error:{code:'model_not_found',message:'Die angefragte Modell-ID wurde nicht gefunden.'}});
    return sendJson(res,200,model);
  }
  return sendJson(res,200,{object:'list',data});
}

function validate(c) {
  if (!c || typeof c.localEnabled !== 'boolean' || typeof c.lanEnabled !== 'boolean') throw new Error('Ungültige Zugriffseinstellungen.');
  if (!net.isIPv4(c.lanAddress)) throw new Error('Eine gültige IPv4-Adresse ist erforderlich.');
  for (const name of ['httpPort','httpsPort','internalPort']) {
    if (!Number.isInteger(c[name]) || c[name] < 1024 || c[name] > 65535) throw new Error('Ungültiger Port: ' + name);
  }
  if (new Set([c.httpPort,c.httpsPort,c.internalPort]).size !== 3) throw new Error('Die drei Ports müssen unterschiedlich sein.');
}

function removalSplitParts(main) {
  const first = /^(.*)-00001(-of-)(\d{5})(\.gguf)$/i.exec(main);
  if (!first) return [];
  const [,prefix,separator,count,extension] = first;
  const total = Number(count);
  if (total < 2 || total > 256) throw Error('Invalid split count');
  return Array.from({length: total - 1}, (_, index) => `${prefix}-${String(index + 2).padStart(5, '0')}${separator}${count}${extension}`);
}

function removalFileExists(file) {
  try { fs.lstatSync(file); return true; }
  catch (error) { if (error.code === 'ENOENT') return false; throw error; }
}

function protectedRemovalFiles(serverRoot, profiles, deleting) {
  const files = [];
  for (const [id, profile] of profiles) {
    if (deleting.has(id)) continue;
    const resolve = file => path.resolve(serverRoot, file.trim().replace(/^"|"$/g, ''));
    for (const key of ['model', 'mmproj', 'spec-draft-model']) {
      const value = profile.get(key);
      if (!value) continue;
      const file = resolve(value);
      files.push(file);
      if (key === 'spec-draft-model' || key === 'model' && !profile.has('# nms-strata')) {
        files.push(...removalSplitParts(file));
      }
    }
    files.push(...(profile.get('shard') ?? profile.get('ple') ?? '').split(',').filter(file=>file.trim()).map(resolve));
    if (profile.has('# nms-strata')) {
      const settings = JSON.parse(profile.get('# nms-strata'));
      const directory = fs.realpathSync(path.join(serverRoot, 'strata', 'profiles'));
      const source = fs.realpathSync(resolve(settings.runConfig));
      const relative = path.relative(directory, source);
      const stat = fs.lstatSync(source);
      if (!relative || path.isAbsolute(relative) || relative === '..' || relative.startsWith('..' + path.sep) ||
          !stat.isFile() || stat.size > 2 * 1024 * 1024) throw Error('Invalid Strata binding');
      const config = JSON.parse(fs.readFileSync(source, 'utf8'));
      files.push(...(config.nmsBinding?.files ?? []).map(file=>resolve(file.path)));
    }
  }
  return files.filter(removalFileExists).map(file=>fs.realpathSync(file));
}

function validateLocalRemovalFiles(modelRoot,files,models,{usesLlama,serverRoot,profiles,deleting}) {
  const invalid = () => new ProfileError(400,'profile_setting_invalid','Die geplanten Modelldateien liegen nicht eindeutig im Modellordner.');
  if (typeof modelRoot !== 'string' || !path.isAbsolute(modelRoot) ||
      files.some(file => typeof file !== 'string' || !path.isAbsolute(file))) throw invalid();
  try {
    const root = fs.realpathSync(modelRoot);
    if (!fs.statSync(root).isDirectory()) throw invalid();
    const main = fs.realpathSync(models[0]);
    if (models.some(file => !path.isAbsolute(file) || path.relative(main,fs.realpathSync(file)))) throw invalid();
    const related = [main,...(usesLlama ? removalSplitParts(main).filter(removalFileExists) : [])];
    const allowed = related.flatMap(file => [file,file+'.nms-info.json',file+'.nms-auto.json']);
    const resolved = files.map(file => {
      if (!fs.lstatSync(file).isFile()) throw invalid();
      const actual = fs.realpathSync(file);
      const inside = path.relative(root,actual);
      if (!inside || path.isAbsolute(inside) || inside === '..' || inside.startsWith('..'+path.sep) ||
          !allowed.some(file => !path.relative(file,actual))) throw invalid();
      return actual;
    });
    if (new Set(resolved).size !== files.length || related.some(file => !resolved.some(actual => !path.relative(file,actual)))) throw invalid();
    if (protectedRemovalFiles(serverRoot,profiles,deleting).some(file=>resolved.some(actual=>!path.relative(file,actual)))) throw invalid();
    return resolved;
  } catch {
    throw invalid();
  }
}

function requireMissingModelFiles(modelRoot,models,usesLlama) {
  const invalid = () => new ProfileError(409,'profile_changed',
    'Die Modelldatei fehlt nicht mehr oder ihr Ordner konnte nicht eindeutig geprüft werden.');
  if (typeof modelRoot!=='string' || !path.isAbsolute(modelRoot)) throw invalid();
  try {
    const root=fs.realpathSync(modelRoot);
    if (!fs.statSync(root).isDirectory()) throw invalid();
    for (const model of models) {
      if (typeof model!=='string' || !path.isAbsolute(model) || !(
        path.extname(model).toLowerCase()==='.gguf' || !usesLlama && path.extname(model).toLowerCase()==='.strata')) throw invalid();
      try { fs.lstatSync(model); throw invalid(); }
      catch(error) { if (error.code!=='ENOENT') throw error; }
      let candidate=path.dirname(model);
      for (;;) {
        try {
          const actual=fs.realpathSync(candidate);
          const relative=path.relative(root,actual);
          if (path.isAbsolute(relative) || relative==='..' || relative.startsWith('..'+path.sep) ||
              !fs.statSync(actual).isDirectory()) throw invalid();
          break;
        } catch(error) {
          const parent=path.dirname(candidate);
          if (error.code!=='ENOENT' || parent===candidate) throw error;
          candidate=parent;
        }
      }
    }
  } catch { throw invalid(); }
}
const apiTrace = new WeakMap();
const responseTrace = new WeakMap();
const activeResponses = new WeakMap();
const requestIdPattern = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i;
const diagnosticRoutes = new Set([...inferenceEndpoints, '/models/load', '/models/unload', contextPath, managePath, duplicatePath, preflightPath, loadStatusPath, cachePath]);
const knownEndpoints = new Set([...diagnosticRoutes, ...tokenReadPaths, '/', '/health', '/server-info.json', '/v1/models', '/models', '/props', '/slots', '/metrics']);
const diagnosticMethods = new Set(['GET','HEAD','POST','OPTIONS','PUT','PATCH','DELETE']);
const apiDiagnostics = Object.freeze({requestIdHeader:'X-Request-ID', correlationIdHeader:'X-Correlation-ID', errorRequestIdPath:'error.request_id'});
const upstreamErrors = {
  context_length_exceeded: 'The request exceeds the active model context window.',
  upstream_response_parse_error: 'The model output did not match the backend response format.',
  upstream_chat_template_error: 'The backend could not render the chat template.',
  upstream_http_error: 'The model backend returned an HTTP error.',
  upstream_transport_error: 'The model backend connection failed.',
  upstream_stream_incomplete: 'The model backend ended the stream before its completion marker.',
  upstream_stream_error: 'The model backend reported a stream error.',
  invalid_api_key: 'A valid API key is required.',
};
const emitApi = event => console.log('NMS_API ' + JSON.stringify(event));
const traceClocks = new WeakMap();

function markTime(trace, field) {
  if (trace && diagnosticRoutes.has(trace.endpoint) && trace[field] === undefined) {
    trace[field] = Math.round(performance.now()-traceClocks.get(trace));
  }
}

function serverInfo(info, metadata = nmsBuildMetadata) {
  const {capabilities, ...fields} = info;
  return {...fields, ...metadata, capabilities:{schemaVersion:1,...capabilities,apiDiagnostics}};
}

function beginTrace(req, res, emit = emitApi, localMonitor = false) {
  const existing = apiTrace.get(req);
  if (existing) return existing;
  const rawPath = (req.url || '').split('?', 1)[0];
  const quietSuccess = (localMonitor || controlRequests.has(req)) &&
    (req.method === 'GET' || req.method === 'HEAD') && localMonitorPaths.has(rawPath);
  const versioned = versionedRoute(rawPath);
  const pathname = versioned?.path ?? rawPath;
  const endpoint = knownEndpoints.has(pathname) ? pathname : '/other';
  const started = performance.now();
  const correlation = req.headers['x-correlation-id'];
  const trace = {
    requestId: randomUUID(),
    ...(typeof correlation === 'string' && requestIdPattern.test(correlation) ? {correlationId:correlation} : {}),
    startedAt: new Date().toISOString(),
    endpoint,
    ...(versioned ? {route:versioned.route} : {}),
    method: diagnosticMethods.has(req.method) ? req.method : 'OTHER',
    protocol: req.socket.encrypted ? 'HTTPS' : 'HTTP',
  };
  apiTrace.set(req, trace);
  traceClocks.set(trace,started);
  responseTrace.set(res, trace);
  const socket = req.socket;
  activeResponses.set(socket,(activeResponses.get(socket) ?? 0)+1);
  res.once('close',()=>{
    const active = activeResponses.get(socket) - 1;
    if (active) activeResponses.set(socket,active);
    else activeResponses.delete(socket);
  });
  res.setHeader('X-Request-ID', trace.requestId);
  const record = state => {
    if (quietSuccess && state === 'finished' && res.statusCode < 400 && !trace.errorCode) return;
    try {
      const durationMs=Math.round(performance.now()-started);
      if (state==='aborted' && trace.workerQueuedAtMs!==undefined && trace.workerWaitMs===undefined) {
        trace.workerWaitMs=durationMs-trace.workerQueuedAtMs;
      }
      if (state==='aborted' && trace.modelLoadStartedAtMs!==undefined && trace.modelLoadMs===undefined) {
        trace.modelLoadMs=durationMs-trace.modelLoadStartedAtMs;
      }
      emit({...trace, state, time:new Date().toISOString(),
        status:res.headersSent ? res.statusCode : null,durationMs});
    } catch {}
  };
  if (req.method === 'POST' && diagnosticRoutes.has(endpoint)) record('started');
  res.once('finish', () => record('finished'));
  res.once('close', () => {
    if (res.writableFinished) return;
    if (!trace.errorCode) {
      trace.errorOrigin = 'gateway';
      trace.errorCode = 'client_disconnected';
    }
    if (trace.streaming && !trace.streamOutcome) trace.streamOutcome = 'aborted';
    record('aborted');
  });
  return trace;
}

function rejectMalformedHttp(error, socket) {
  if (!socket.writable || socket.destroyed || error.code === 'ECONNRESET' || activeResponses.has(socket)) {
    socket.destroy();
    return;
  }
  const requestId = randomUUID();
  const status = error.code === 'ERR_HTTP_REQUEST_TIMEOUT' ? 408 : 400;
  const code = status === 408 ? 'request_timeout' : 'invalid_request';
  const time = new Date().toISOString();
  const body = JSON.stringify({error:{code,message:http.STATUS_CODES[status],request_id:requestId}});
  emitApi({requestId,time,startedAt:time,endpoint:'/other',method:'OTHER',protocol:socket.encrypted?'HTTPS':'HTTP',
    state:'finished',status,durationMs:0,errorOrigin:'gateway',errorCode:code});
  socket.end(`HTTP/1.1 ${status} ${http.STATUS_CODES[status]}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: ${Buffer.byteLength(body)}\r\nX-Request-ID: ${requestId}\r\n\r\n${body}`);
}

function readApiShape(trace, payload) {
  if (!trace || !payload || typeof payload !== 'object') return;
  if (typeof payload.model === 'string' && /^[A-Za-z0-9._/-]{1,160}$/.test(payload.model)) trace.model = payload.model;
  if (typeof payload.stream === 'boolean') trace.streaming = payload.stream;
  const effort = responsesEndpoints.has(trace.endpoint) ? payload.reasoning?.effort ?? payload.reasoning_effort : payload.reasoning_effort;
  if (responsesEffortLevels.includes(effort) || effort === 'auto') {
    trace.requestedReasoning = effort;
  }
  if (['text','json_object','json_schema'].includes(payload.response_format?.type)) {
    trace.responseFormat = payload.response_format.type;
  }
  if (!Array.isArray(payload.messages)) return;
  const roles = [];
  const pending = new Set();
  let calls = 0, results = 0, unmatched = 0;
  for (const message of payload.messages) {
    const role = ['system','developer','user','assistant','tool','function'].includes(message?.role) ? message.role : 'other';
    if (roles.length < 48) roles.push(role);
    if (role === 'assistant' && Array.isArray(message.tool_calls)) {
      for (const call of message.tool_calls) {
        calls++;
        if (typeof call?.id === 'string') pending.add(call.id);
      }
    } else if (role === 'tool' || role === 'function') {
      results++;
      if (typeof message.tool_call_id !== 'string' || !pending.delete(message.tool_call_id)) unmatched++;
    }
  }
  Object.assign(trace, {
    messageCount:payload.messages.length, roles, toolCalls:calls, toolResults:results, unmatchedToolResults:unmatched,
  });
}

function markWorker(trace, worker) {
  if (!trace || !worker) return;
  if (Number.isSafeInteger(worker.slot) && worker.slot > 0) trace.gpuSlot = worker.slot;
  if (/^(CUDA|Vulkan)\d{1,3}$/.test(worker.device || '')) trace.gpuDevice = worker.device;
  if (typeof worker.build === 'string' && /^b?\d{3,8}(?: \([a-f0-9]{6,12}\))?$/i.test(worker.build)) trace.backendBuild = worker.build;
}

function upstreamErrorCode(body, fallback = 'upstream_http_error') {
  const error = body?.error ?? body;
  const code = error?.code;
  if (['upstream_response_parse_error','upstream_chat_template_error'].includes(code)) return code;
  const message = typeof error === 'string' ? error : typeof error?.message === 'string' ? error.message : '';
  if (code === 'context_length_exceeded' || error?.type === 'exceed_context_size_error') {
    return 'context_length_exceeded';
  }
  if (/\bexpected PEG(?:[- ](?:parser|based|generated|constructed))?/i.test(message) && /output|format/i.test(message)) {
    return 'upstream_response_parse_error';
  }
  if (/\b(?:chat template|template error|template rendering|jinja)\b/i.test(message) && /\b(?:error|failed|exception)\b/i.test(message)) {
    return 'upstream_chat_template_error';
  }
  return fallback;
}

function markUpstreamError(trace, code) {
  if (!trace) return;
  trace.errorOrigin = 'upstream';
  trace.errorCode = code;
}

function upstreamErrorBody(trace, code) {
  return {error:{type:code==='context_length_exceeded'?'invalid_request_error':'server_error',
    code, message:upstreamErrors[code], request_id:trace.requestId}};
}

function redactUpstreamError(res, status, trace, code) {
  markUpstreamError(trace, code);
  sendJson(res, status, upstreamErrorBody(trace,code));
}

async function forwardSse(back, res, trace, inspect, encoded, toolAdapter) {
  const decoder = new StringDecoder('utf8');
  const controller = new AbortController();
  const close = () => controller.abort();
  res.once('close', close);
  let buffer = '', terminal = '', outcome = 'completed';
  const responses = responsesEndpoints.has(trace.endpoint);
  const send = async frame => {
    if (!res.write(frame)) await once(res, 'drain', {signal:controller.signal});
  };
  const fail = code => {
    if (res.destroyed || res.writableEnded) return;
    markUpstreamError(trace,code);
    trace.streamOutcome = 'failed';
    res.end('event: error\ndata: ' + JSON.stringify(upstreamErrorBody(trace,code)) + '\n\n');
    back.destroy();
  };
  try {
    if (encoded) return fail('upstream_response_parse_error');
    const separator = /\r\n\r\n|\r\n\n|\n\r\n|\n\n|\r\r/;
    const consume = async frame => {
      const lines = frame.split(/\r\n|\r|\n/);
      const event = lines.find(line => line.startsWith('event:'))?.slice(6).trim();
      const data = lines.filter(line => line.startsWith('data:')).map(line => line.slice(5).replace(/^ /,'')).join('\n');
      if (data.trim() === '[DONE]' && event !== 'error') {
        if (!responses) terminal = frame;
        return;
      }
      let parsed;
      if (data) {
        try { parsed = JSON.parse(data); }
        catch {
          if (event === 'error') return fail(upstreamErrorCode({error:{message:data}},'upstream_stream_error'));
          if (/^\s*[{[]/.test(data)) return fail('upstream_response_parse_error');
        }
      }
      if (event === 'error' || parsed?.error || parsed?.type === 'error') {
        return fail(upstreamErrorCode(parsed,'upstream_stream_error'));
      }
      if (trace.endpoint === anthropicMessagesPath && (parsed?.type ?? event) === 'message_stop') {
        terminal = frame;
        return;
      }
      if (responses && parsed && typeof parsed === 'object') {
        const type = parsed?.type ?? event;
        if (type === 'response.failed' || type === 'response.cancelled') {
          return fail(upstreamErrorCode(parsed?.response ?? parsed,'upstream_stream_error'));
        }
        if (toolAdapter?.restoreEvent(parsed,type)) {
          const metadata=lines.filter(line=>line && !line.startsWith('data:'));
          frame=metadata.concat('data: '+JSON.stringify(parsed)).join('\n')+'\n\n';
        }
        if (!terminal && (type === 'response.completed' || type === 'response.incomplete')) {
          inspect(parsed?.response ?? parsed);
          outcome = type === 'response.incomplete' ? 'incomplete' : 'completed';
          terminal = frame;
          return;
        }
      }
      if (terminal) return;
      if (parsed) inspect(parsed);
      // llama.cpp's native /completion stream uses stop:true instead of [DONE].
      if (trace.endpoint === '/completion' && parsed?.stop === true) { terminal = frame; return; }
      if (data.trim()) markTime(trace,'firstSseAtMs');
      await send(frame);
    };
    for await (const chunk of back) {
      if (controller.signal.aborted) return;
      buffer += decoder.write(chunk);
      for (let match; (match = separator.exec(buffer));) {
        const end = match.index + match[0].length;
        if (end > 2*1024*1024) return fail('upstream_response_parse_error');
        const frame = buffer.slice(0,end);
        buffer = buffer.slice(end);
        await consume(frame);
        if (trace.streamOutcome === 'failed') return;
      }
      if (buffer.length > 2*1024*1024) return fail('upstream_response_parse_error');
    }
    buffer += decoder.end();
    if (buffer.trim()) return fail('upstream_stream_incomplete');
    if (!terminal) return fail('upstream_stream_incomplete');
    if (!res.destroyed) {
      trace.streamDone = true;
      trace.streamOutcome = outcome;
      res.end(terminal);
    }
  } catch {
    fail('upstream_transport_error');
  } finally {
    res.off('close',close);
  }
}

function handler(internalPort, emit = emitApi, worker, profileMetadata, privateKey) {
  return (req,res,buffered,toolAdapter) => {
    const trace = beginTrace(req,res,emit);
    markWorker(trace,worker);
    const modelList = profileMetadata && req.method === 'GET' && ['/v1/models','/models'].includes(trace.endpoint);
    const catalogUrl=modelList?new URL(req.url,'http://127.0.0.1'):undefined;
    const singleModel=catalogUrl&&versionedRoute(catalogUrl.pathname)?.detail;
    let detail;
    if (singleModel) {
      try { detail=modelPathIdentity(versionedRoute(catalogUrl.pathname).id); }
      catch(error) { req.resume(); return sendJson(res,error.status,{error:{code:error.code,message:error.message}}); }
    }
    const redactProperties = trace.endpoint==='/props' && req.method==='GET' && !controlRequests.has(req);
    let requestBody = [], requestBytes = 0;
    const limit = 2*1024*1024;
    const readShape = body => { try { readApiShape(trace, JSON.parse(body)); } catch {} };
    if (req.method === 'POST' && diagnosticRoutes.has(trace.endpoint) && !buffered) {
      req.on('data', chunk => {
        if (!requestBody) return;
        requestBytes += chunk.length;
        if (requestBytes > limit) requestBody = null;
        else requestBody.push(chunk);
      });
      req.on('end', () => {
        if (requestBody) readShape(Buffer.concat(requestBody, requestBytes));
        requestBody = null;
      });
    } else if (buffered && diagnosticRoutes.has(trace.endpoint) && trace.messageCount === undefined && buffered.length <= limit) readShape(buffered);

    const inspect = object => {
      const usage = object?.usage ?? object?.message?.usage;
      const inputTokens = usage?.prompt_tokens ?? usage?.input_tokens;
      const outputTokens = usage?.completion_tokens ?? usage?.output_tokens;
      const cachedTokens = usage?.prompt_tokens_details?.cached_tokens ?? usage?.input_tokens_details?.cached_tokens
        ?? usage?.cache_read_input_tokens;
      if (Number.isSafeInteger(inputTokens) && inputTokens >= 0) trace.inputTokens = inputTokens;
      if (Number.isSafeInteger(outputTokens) && outputTokens >= 0) trace.outputTokens = outputTokens;
      if (Number.isSafeInteger(cachedTokens) && cachedTokens >= 0) trace.cachedInputTokens = cachedTokens;
      const {prompt_per_second, predicted_per_second} = object?.timings ?? {};
      if (Number.isFinite(prompt_per_second) && prompt_per_second > 0) trace.promptTokensPerSecond = prompt_per_second;
      if (Number.isFinite(predicted_per_second) && predicted_per_second > 0) trace.tokensPerSecond = predicted_per_second;
      const finish = object?.choices?.[0]?.finish_reason;
      if (['stop','length','tool_calls','function_call','content_filter'].includes(finish)) trace.finishReason = finish;
      if (object?.error && typeof object.error === 'object') markUpstreamError(trace,upstreamErrorCode(object));
    };
    const headers = {...req.headers,host:'127.0.0.1:'+internalPort,'accept-encoding':'identity'};
    delete headers.connection;
    if (privateKey) {
      headers.authorization = 'Bearer ' + privateKey;
      delete headers['x-api-key'];
      delete headers.cookie;
      delete headers.origin;
    }
    if (buffered && headers['content-length'] !== undefined) headers['content-length'] = String(buffered.length);
    if (trace) {
      headers['x-request-id'] = trace.requestId;
      if (trace.correlationId) headers['x-correlation-id'] = trace.correlationId;
      else delete headers['x-correlation-id'];
    }
    const failTransport = () => {
      if (res.destroyed || res.writableEnded) return;
      markUpstreamError(trace,'upstream_transport_error');
      if (res.headersSent) { res.destroy(); return; }
      redactUpstreamError(res,502,trace,'upstream_transport_error');
    };
    const upstream = http.request({host:'127.0.0.1',port:internalPort,method:req.method,path:singleModel?'/v1/models':req.url,headers,timeout:3600000},back=>{
      const h={...back.headers};
      delete h.connection;
      delete h['transfer-encoding'];
      if (trace) {
        markTime(trace,'upstreamHeadersAtMs');
        trace.upstreamStatus = back.statusCode;
        delete h['x-request-id'];
        if (back.statusCode >= 400) {
          back.on('error',failTransport);
          const chunks = [];
          let size = 0;
          back.on('data', chunk => {
            if (size <= 32*1024) {
              size += chunk.length;
              if (size <= 32*1024) chunks.push(chunk);
            }
          });
          back.on('end', () => {
            let code = back.statusCode === 401 ? 'invalid_api_key' : 'upstream_http_error';
            if (size <= 32*1024) {
              try { code = upstreamErrorCode(JSON.parse(Buffer.concat(chunks,size)),code); } catch {}
            }
            if (h['www-authenticate']) res.setHeader('WWW-Authenticate',h['www-authenticate']);
            redactUpstreamError(res,back.statusCode,trace,code);
          });
          return;
        }
      }
      const encoded = h['content-encoding'] && h['content-encoding'] !== 'identity';
      const jsonType = String(h['content-type'] || '').toLowerCase().includes('json');
      if ((modelList || redactProperties) && (encoded || h['content-type'] && !jsonType)) {
        back.resume();
        return redactUpstreamError(res,502,trace,'upstream_response_parse_error');
      }
      if (String(h['content-type'] || '').toLowerCase().includes('text/event-stream') && req.method !== 'HEAD') {
        trace.streaming = true;
        trace.streamDone = false;
        delete h['content-length'];
        delete h['content-encoding'];
        res.writeHead(back.statusCode,h);
        res.flushHeaders();
        void forwardSse(back,res,trace,inspect,encoded,toolAdapter);
        return;
      }
      back.on('error',failTransport);
      if (toolAdapter && (encoded || h['content-type'] && !jsonType)) {
        back.resume();
        return redactUpstreamError(res,502,trace,'upstream_response_parse_error');
      }
      if (!encoded && back.statusCode !== 204 && req.method !== 'HEAD'
          && (modelList || redactProperties || toolAdapter || diagnosticRoutes.has(trace.endpoint)) && (jsonType || !h['content-type'])) {
        let chunks = [], size = 0;
        const responseLimit=toolAdapter?64*1024*1024:limit;
        const collect = chunk => {
          if (size + chunk.length <= responseLimit) { chunks.push(chunk); size += chunk.length; return; }
          back.off('data',collect);
          if (modelList || redactProperties || toolAdapter) {
            chunks=null;
            return redactUpstreamError(res,502,trace,'upstream_response_parse_error');
          }
          res.writeHead(back.statusCode,h);
          for (const prefix of chunks) res.write(prefix);
          res.write(chunk);
          chunks = null;
          back.pipe(res);
        };
        back.on('data',collect);
        back.on('end',()=>{
          if (!chunks || res.destroyed) return;
          const body = Buffer.concat(chunks,size);
          let parsed;
          try { parsed = JSON.parse(body); }
          catch { if (jsonType || modelList || redactProperties || toolAdapter) return redactUpstreamError(res,502,trace,'upstream_response_parse_error'); }
          if (parsed?.error) return redactUpstreamError(res,502,trace,upstreamErrorCode(parsed));
          if (modelList) {
            if (!Array.isArray(parsed?.data)) return redactUpstreamError(res,502,trace,'upstream_response_parse_error');
            const data=parsed.data.filter(model=>typeof model?.id==='string').map(model=>networkModel(model,profileMetadata(worker,model)));
            return sendNetworkCatalogue(res,data,detail);
          }
          if (redactProperties && parsed && typeof parsed==='object') {
            delete parsed.model_path;
            return sendJson(res,back.statusCode,parsed);
          }
          inspect(parsed);
          if (toolAdapter?.restoreResponse(parsed)) {
            delete h['content-length'];
            res.writeHead(back.statusCode,h);
            return res.end(JSON.stringify(parsed));
          }
          res.writeHead(back.statusCode,h);
          res.end(body);
        });
        return;
      }
      res.writeHead(back.statusCode,h);
      back.pipe(res);
    });
    upstream.on('error',() => { if (!trace.streaming || !res.headersSent) failTransport(); });
    upstream.on('timeout',()=>upstream.destroy());
    req.on('aborted',()=>upstream.destroy());
    res.on('close',()=>{if(!res.writableFinished)upstream.destroy();});
    if (buffered) upstream.end(buffered);
    else req.pipe(upstream);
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
  return (req,res,injected) => {
    const trace = beginTrace(req,res);
    (async () => {
      const url = new URL(req.url || '/', 'http://127.0.0.1');
      if (req.method === 'POST' && tokenReadPaths.has(url.pathname)) {
        url.searchParams.set('autoload','false');
        req.url = url.pathname + url.search;
        return proxy(req,res,injected);
      }
      const explicitLoad = req.method === 'POST' && url.pathname === '/models/load';
      const allowAutoload = url.searchParams.get('autoload') !== 'false' || explicitLoad;
      const modelPost = req.method === 'POST' && url.pathname !== '/models/unload' && url.pathname !== '/props';
      if (!allowAutoload || (!modelPost && !url.searchParams.has('model'))) return proxy(req,res,injected);
      const rules = readBudgets(path.join(root, 'config', 'models.ini'));
      if (!rules.size) return proxy(req,res,injected);
      const allowedKeys=keys();
      const auth={};
      if (allowedKeys.length) {
        const actual = Buffer.from(req.headers.authorization || '');
        const allowed=allowedKeys.some(key=>{
          const expected=Buffer.from('Bearer '+key);
          return actual.length===expected.length && timingSafeEqual(actual,expected);
        });
        if (!allowed) return proxy(req,res,injected);
        auth.authorization=req.headers.authorization;
      }

      let buffered=injected, selected=url.searchParams.get('model');
      if (modelPost) {
        const media = String(req.headers['content-type'] || '').split(';')[0].trim().toLowerCase();
        const encoding=String(req.headers['content-encoding'] || 'identity').toLowerCase();
        if ((media && media !== 'application/json') || encoding !== 'identity') {
          throw new MemoryAdmissionError('model_budget_requires_json', 'Für die RAM-Prüfung muss die Modellanfrage als JSON gesendet werden.');
        }
        const limit=64*1024*1024;
        if (!buffered) {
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
        }
        try {
          const payload=JSON.parse(buffered);
          readApiShape(trace,payload);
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
      sendJson(res,status,{error:{type:'memory_admission',code,message,details:memoryError ? error.details : undefined}});
    });
  };
}

function workerAvailable(worker) {
  return !worker.child || (worker.child.exitCode === null && worker.child.signalCode === null);
}

function isAllowed(req, keys, anthropic = false) {
  if (!keys.length) return true;
  const authorization = req.headers.authorization ??
    (anthropic && typeof req.headers['x-api-key'] === 'string' ? 'Bearer ' + req.headers['x-api-key'] : '');
  const actual = Buffer.from(String(authorization));
  return keys.some(key => {
    const expected = Buffer.from('Bearer ' + key);
    return actual.length === expected.length && timingSafeEqual(actual, expected);
  });
}

function sendJson(res, status, data) {
  if (res.destroyed || res.headersSent) return;
  const trace = responseTrace.get(res);
  if (trace && status >= 400) {
    const error = data?.error;
    const fallbackCode = {400:'invalid_request',401:'invalid_api_key',403:'forbidden',404:'not_found',503:'gpu_backend_unavailable'}[status] ?? 'request_failed';
    const code = error?.code ?? fallbackCode;
    if (!trace.errorOrigin) {
      trace.errorOrigin = 'gateway';
      trace.errorCode = code;
    }
    const message = error?.message ?? (typeof error === 'string' ? error : http.STATUS_CODES[status]) ?? 'Request failed.';
    data = {...data,error:{...(typeof error === 'object' && error),code,message,request_id:trace.requestId}};
  }
  res.writeHead(status, {'content-type':'application/json; charset=utf-8'});
  res.end(JSON.stringify(data));
}

class RoutedRequestError extends Error {
  constructor(status, code, message) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

async function bufferModelRequest(req, limit = 64*1024*1024) {
  const media=String(req.headers['content-type'] || '').split(';')[0].trim().toLowerCase();
  const encoding=String(req.headers['content-encoding'] || 'identity').toLowerCase();
  if ((media && !/^application\/(?:json|[^;]+\+json)$/.test(media)) || encoding !== 'identity') {
    throw new RoutedRequestError(415, 'model_routing_requires_json', 'Die Modellanfrage muss als unkomprimiertes JSON gesendet werden.');
  }
  const chunks = [];
  let size = 0;
  for await (const chunk of req.iterator({destroyOnReturn:false})) {
    size += chunk.length;
    if (size > limit) {
      req.resume();
      throw new RoutedRequestError(413, 'request_too_large', 'Die Modellanfrage ist zu groß.');
    }
    chunks.push(chunk);
  }
  const bytes = Buffer.concat(chunks, size);
  let model, payload;
  if (bytes.length) {
    try {
      payload = JSON.parse(bytes);
      const trace = apiTrace.get(req);
      if (trace && diagnosticRoutes.has(trace.endpoint)) readApiShape(trace,payload);
      if (typeof payload?.model === 'string') model = payload.model;
    } catch (_) {
      throw new RoutedRequestError(400, 'invalid_model_request', 'Die Modellanfrage enthält ungültiges JSON.');
    }
  }
  return {bytes, model, payload};
}

async function scopedModelRequest(req,id,limit) {
  const input=await bufferModelRequest(req,limit);
  if (id===undefined) return input;
  if (input.payload!==undefined && (!record(input.payload) ||
      Object.hasOwn(input.payload,'model') && input.payload.model!==id)) {
    throw new RoutedRequestError(400,'invalid_model_request','Die Modell-ID im JSON muss zur Modell-ID im Pfad passen.');
  }
  const payload={...input.payload,model:id};
  return {model:id,payload,bytes:Buffer.from(JSON.stringify(payload))};
}

function passiveDuringMaintenance(req,url) {
  return req.method==='GET' && /^(?:\/health|\/v1\/server|\/server-info\.json|\/v1\/models(?:\/[^/]+)?)$/.test(url.pathname)
    && !url.searchParams.has('reload');
}

function maintenanceGate(isBusy,emit) {
  let ticket;
  let active=0;
  const release = current => {
    clearTimeout(current?.timer);
    if (ticket===current) ticket=undefined;
  };
  return {
    get pending() { return !!ticket; },
    admit(req,res) {
      if (ticket) {
        beginTrace(req,res,emit);
        req.resume();
        sendJson(res,503,{error:{code:'gpu_mode_switching',message:'Der Modellserver wird umgestellt.'}});
        return false;
      }
      active++;
      const done=()=>{active--;res.off('finish',done);res.off('close',done);};
      res.once('finish',done);res.once('close',done);
      return true;
    },
    async handle(req,res) {
      beginTrace(req,res,emit);
      if (req.method==='DELETE') {
        release(ticket);
        return sendJson(res,200,{success:true});
      }
      if (ticket) return sendJson(res,409,{error:{code:'gpu_mode_switching',message:'Der Modellserver wird bereits umgestellt.'}});
      const current={};
      ticket=current;
      const deadline=Date.now()+60000;
      while (ticket===current && !res.destroyed && Date.now()<deadline) {
        if (!active && !isBusy()) {
          current.timer=setTimeout(()=>release(current),85000);
          current.timer.unref();
          return sendJson(res,200,{success:true});
        }
        await new Promise(resolve=>setTimeout(resolve,125));
      }
      release(current);
      sendJson(res,503,{error:{code:'gpu_mode_busy',message:'Der Modellserver bearbeitet noch Anfragen.'}});
    },
  };
}

async function multiGpuHandler(workers, {keys, headers, info, fetchJson, proxy = handler, emit, budget, reload, localProfileRoot,
    sharedProfiles, promptCache, profileMetadata, verifyReasoning, reasoningVerificationTimeoutMs=60000,
    contextConfiguration, authorizeManagement, profileManagement, authorizeAdvanced, check = checkBudget, estimate = estimateHost, freeRam, log = console.log, strata}) {
  let routes = new Map();
  let reloadInFlight;
  let profileMutation;
  const pending = new Map();
  const workerQueues = new Map();
  const activeRequests = new Map();
  const activeGenerations = new Map();
  const modelSessions = new Map();
  const observedModels = new Map();
  const loadedMemory = new Map();
  const unloadingWorkers = new Set();
  const workerSlots = workers.map(worker=>worker.slot);
  const workerForSlot = slot=>workers.find(worker=>worker.slot===slot);
  const indexOfWorker = worker=>workers.indexOf(worker);
  const memoryOptions = worker=>({bin:worker.bin,device:worker.devices?.map(device=>device.device).join(',')??worker.device});
  const maintenance=maintenanceGate(()=>activeRequests.size || workerQueues.size || profileMutation || reloadInFlight,emit);
  const cacheOwners = new Map();
  const temporaryContexts = new Map();
  const contextOperations = new Map();
  const advancedLoads = new Map();
  const loadProgress = new Map();
  const reasoningTimers = new Map();
  const reasoningChecks = new Map();
  const reasoningQueue = new Map();
  const reasoningResults = new Map();
  const canVerifyReasoning=!!verifyReasoning && typeof profileMetadata?.reasoningIdentity==='function';
  const hasContextPermission = req => !!(req.socket.encrypted && authorizeManagement?.(req));
  const checkRuntimeProfile = (worker, profile) => {
    if (!profile) return;
    const assigned=Number(profile.get('# nms-gpu-slot'));
    if (worker.mode==='separate' && assigned && !workerSlots.includes(assigned)) {
      throw new RoutedRequestError(409,'profile_gpu_unavailable','Die diesem Profil zugeordnete Grafikkarte ist nicht verfügbar.');
    }
    if (profile.has('# nms-strata')) {
      throw new RoutedRequestError(409,'strata_profile_operation_unavailable','Diese Profiloperation ist mit Strata noch nicht verfügbar.');
    }
    const issue=runtimeProfile.checkFiles(worker.root,profile) ?? runtimeProfile.checkRuntime(profile,worker.runtimeOptions);
    if (issue) throw new MemoryAdmissionError(issue.code,issue.message,issue.details);
  };
  let inferenceRequests = 0;
  let lastInferenceEnd = -Infinity;
  let queue = Promise.resolve();
  let listSequence = 0;
  const list = async worker => {
    if (!workerAvailable(worker)) throw Error('GPU-Instanz ist beendet.');
    const revision = ++listSequence;
    const response = await fetchJson(worker.port,'/v1/models',headers());
    if (!Array.isArray(response.data)) throw Error('Modellliste ist ungültig.');
    const result = strata ? strata.list(worker,response) : response;
    if (revision > (observedModels.get(worker) ?? 0)) {
      observedModels.set(worker, revision);
      const previous = modelSessions.get(worker);
      const sessions = new Map();
      for (const model of result.data) {
        if (typeof model.id !== 'string' || model.nmsRuntime === 'strata') continue;
        const existing = previous?.get(model.id);
        if (model.status?.value === 'sleeping' && existing) {
          sessions.set(model.id, existing);
        } else if (model.status?.value === 'loaded') {
          const args = model.status.args;
          const index = Array.isArray(args) ? args.indexOf('--port') : -1;
          const port = index < 0 ? 0 : Number(args[index + 1]);
          if (Number.isInteger(port) && port > 0 && port <= 65535) {
            sessions.set(model.id, existing?.port === port ? existing : {
              port, totals:{inputTokens:0,outputTokens:0,cachedInputTokens:0,requests:0,usageReported:0,cacheReported:0},
            });
          }
        }
      }
      modelSessions.set(worker, sessions);
    }
    return result;
  };
  const handlers = new Map(workers.map(w => [w.slot, proxy(w.port,emit,w)]));
  const namespaceCapabilities = new WeakMap();
  function updateRoutes(snapshots, preservedCacheOwners) {
   const next = new Map();
   workers.forEach((worker, i) => {
    for (const model of snapshots[i].data) {
      if (typeof model.id !== 'string' || !model.id) throw Error('Ungültige Modell-ID.');
      for (const id of [model.id,...(Array.isArray(model.aliases) ? model.aliases : [])]) {
        if (typeof id !== 'string') continue;
        const previous = next.get(id);
        if (previous && (previous.worker !== worker || previous.id !== model.id))
          throw Error('Modell-ID oder Alias ist mehrfach vergeben: ' + id);
        next.set(id, {worker, id:model.id});
      }
    }
   });
   routes=next;
   for (const worker of workers) namespaceCapabilities.delete(worker);
   if (!preservedCacheOwners) cacheOwners.clear();
   for (const id of loadProgress.keys()) if (!next.has(id)) loadProgress.delete(id);
   for (const id of reasoningResults.keys()) if (!next.has(id)) reasoningResults.delete(id);
  }
  updateRoutes(await Promise.all(workers.map(list)));

  function exclusive(task) {
    const result = queue.then(task);
    queue = result.catch(() => {});
    return result;
  }

  const state = (models, id) => models.find(model => model.id === id)?.status?.value;

  const strataSamples = new WeakMap();
  function sampleStrata(instance, maxAge) {
    const now = performance.now();
    const previous = strataSamples.get(instance);
    if (previous && (!previous.done || now - previous.at < maxAge)) return previous.result;
    const pending = {at:now, done:false, result:null};
    strataSamples.set(instance, pending);
    const auth = {authorization:'Bearer '+instance.key};
    pending.result = fetchJson(instance.port,'/metrics',auth,undefined,900).catch(() => null).then(async metrics => {
      // Older Control builds provide only the basic activity endpoint. Keep
      // both private responses inside the gateway and retain numeric fields only.
      const live = metrics?.live;
      const status = live ? null : await fetchJson(instance.port,'/status',auth,undefined,900).catch(() => null);
      const busy = live ? ['reading','generating'].includes(live.state) : status?.busy === true;
      const phase = live?.state === 'reading' ? 'prefill' :
        live?.state === 'generating' || busy && status?.generated > 0 ? 'decode' : undefined;
      const rate = live?.tok_s ?? status?.tokens_per_s;
      const promptRate = live?.prefill_tok_s_mean;
      const inputTokens = live?.prompt_tokens ?? status?.prompt_tokens;
      const outputTokens = live?.generated ?? status?.generated;
      const engine = metrics?.engine;
      const latest = metrics?.requests?.[0];
      const conversationCache = metrics?.conversation_cache;
      const totals = metrics?.totals;
      const nonNegativeInteger = value => Number.isSafeInteger(value) && value >= 0;
      const usageTotals = [totals?.requests,totals?.prompt_tokens,totals?.output_tokens].every(nonNegativeInteger) ? {
        requests:totals.requests, inputTokens:totals.prompt_tokens, outputTokens:totals.output_tokens,
        ...(nonNegativeInteger(totals.reused) ? {cachedInputTokens:totals.reused} : {}),
        ...(nonNegativeInteger(latest?.reused) ? {lastCachedInputTokens:latest.reused} : {}),
      } : undefined;
      const placement = {};
      const mappedMiB = engine?.vram?.per_device?.['0']?.mapped_mib;
      if (Number.isFinite(mappedMiB) && mappedMiB >= 0) placement.gpuMappedMiB = mappedMiB;
      if (Number.isSafeInteger(engine?.vram_experts) && engine.vram_experts >= 0) placement.gpuExperts = engine.vram_experts;
      if (Number.isSafeInteger(engine?.host_experts) && engine.host_experts >= 0) placement.hostExperts = engine.host_experts;
      for (const [key, value] of Object.entries({
        gpuExpertSlots:engine?.expert_slots_primary ?? engine?.expert_slots,
        totalExperts:engine?.experts,
        expertCacheMiB:engine?.expert_cache_mib,
        conversationCacheMiB:conversationCache?.budget_mib ?? engine?.conversation_cache_mib ?? engine?.slot_cache_mib,
        conversationCacheSlots:conversationCache?.slots ?? engine?.conversation_cache_slots,
        conversationCacheDiskMiB:conversationCache?.disk_mib,
        conversationCacheDiskLimitMiB:conversationCache?.disk_cap_mib,
      })) {
        if (Number.isFinite(value) && value >= 0) placement[key] = value;
      }
      if (typeof conversationCache?.enabled === 'boolean') placement.conversationCacheEnabled = conversationCache.enabled;
      if (typeof conversationCache?.disk_on === 'boolean') placement.conversationCacheDiskEnabled = conversationCache.disk_on;
      if (Number.isFinite(latest?.file_mb) && latest.file_mb >= 0) placement.fileReadMb = latest.file_mb;
      return {
        phase,
        rate:phase !== 'prefill' && busy && Number.isFinite(rate) && rate >= 0 ? rate : undefined,
        promptRate:phase === 'prefill' && Number.isFinite(promptRate) && promptRate >= 0 ? promptRate : undefined,
        lastPromptRate:phase === 'decode' && Number.isFinite(promptRate) && promptRate >= 0 ? promptRate : undefined,
        usage:busy && [inputTokens,outputTokens].every(value=>Number.isSafeInteger(value)&&value>=0) ? {inputTokens,outputTokens} : undefined,
        usageTotals,
        placement:Object.keys(placement).length ? placement : null,
      };
    }).finally(()=>{pending.done=true;});
    return pending.result;
  }

  function observeLoadedMemory(worker, models) {
    if (!localProfileRoot || !worker.devices?.length) return null;
    const model = models.find(item => item.status?.value === 'loaded');
    const args = model?.status?.args;
    const portIndex = Array.isArray(args) ? args.indexOf('--port') : -1;
    const port = portIndex < 0 ? 0 : Number(args[portIndex + 1]);
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      loadedMemory.delete(worker);
      return null;
    }
    const cached = loadedMemory.get(worker);
    if (cached?.port === port && cached.id === model.id && Date.now() < cached.retryAfter) return cached.memory;
    const pending = {port, id: model.id, retryAfter: Infinity, memory: null};
    loadedMemory.set(worker, pending);
    const filename = path.join(localProfileRoot, 'logs', `router-gpu-${worker.slot}-out.log`);
    pending.memory = readLoadedMemory(filename, port, worker.devices).catch(() => null).then(report => {
      if (!report) pending.retryAfter = Date.now() + 2000;
      return report && {id: model.id, report};
    });
    return pending.memory;
  }

  async function captureLoadedMemory(worker) {
    const snapshot = await list(worker).catch(() => null);
    if (snapshot) await observeLoadedMemory(worker, snapshot.data);
  }

  async function tokenPreflight(worker, id, payload, trace, instance) {
    if (!Array.isArray(payload?.messages) || !payload.messages.length || payload.messages.some(message =>
      !message || typeof message.role !== 'string' ||
      (message.content != null && typeof message.content !== 'string' &&
        (!Array.isArray(message.content) || message.content.some(part => part?.type !== 'text' || typeof part.text !== 'string'))))) {
      throw new RoutedRequestError(400,'token_preflight_invalid','Die Tokenprüfung erwartet Textnachrichten und unterstützt Werkzeugdefinitionen und -historie.');
    }
    const query = '?model=' + encodeURIComponent(id) + '&autoload=false';
    const request = {...payload,model:id};
    if (instance && (payload.strata_mcp === true || payload.continue_final_message ||
        (Object.hasOwn(payload,'add_generation_prompt') && payload.add_generation_prompt !== true))) {
      throw new RoutedRequestError(400,'token_preflight_invalid','Die Strata-Tokenprüfung erwartet einen vollständigen Text-Chat ohne MCP oder Fortsetzung.');
    }
    let inputTokens, activeContextTokens;
    try {
      if (instance) {
        const auth = {authorization:'Bearer ' + instance.key};
        const count = await fetchJson(instance.port,'/tokenize',auth,request,15000);
        const slots = await fetchJson(instance.port,'/slots' + query,auth);
        if (!Array.isArray(count.tokens) || count.tokens.length !== count.count ||
            !Array.isArray(slots) || !slots.length || slots.some(slot => slot?.n_ctx !== count.max_model_len)) {
          throw Error('Unverified Strata token count or active context');
        }
        inputTokens = count.count;
        activeContextTokens = count.max_model_len;
      } else {
        try {
          const counted = await fetchJson(worker.port,chatCountPath + query,headers(),request,15000);
          inputTokens = counted.input_tokens;
        } catch (error) {
          if (error.message !== 'HTTP 404' && error.message !== 'HTTP 501') throw error;
          const rendered = await fetchJson(worker.port,'/apply-template' + query,headers(),request,15000);
          if (typeof rendered.prompt !== 'string') throw Error('Unsupported prompt format');
          const counted = await fetchJson(worker.port,'/tokenize' + query,headers(),
            {model:id,content:rendered.prompt,parse_special:true,add_special:true},15000);
          if (Array.isArray(counted.tokens)) inputTokens = counted.tokens.length;
        }
        const props = await fetchJson(worker.port,'/props' + query,headers());
        activeContextTokens = props?.default_generation_settings?.n_ctx;
      }
      if (!Number.isSafeInteger(inputTokens) || inputTokens < 0 ||
          !Number.isSafeInteger(activeContextTokens) || activeContextTokens < 1) throw Error('Invalid token count');
    } catch (error) {
      if (error.message === 'HTTP 400') {
        throw new RoutedRequestError(400,'token_preflight_invalid','Das Modell konnte die Anfrage für die Tokenprüfung nicht verarbeiten.');
      }
      throw new RoutedRequestError(502,'token_preflight_failed','Tokenzahl oder aktiver Kontext konnten nicht ermittelt werden.');
    }
    trace.inputTokens = inputTokens;
    return {model:id,inputTokens,activeContextTokens,availableOutputTokens:Math.max(0,activeContextTokens-inputTokens)};
  }

  function onWorker(worker, task, background = false) {
    if (!background) reasoningChecks.get(worker.slot)?.abort();
    const result = (workerQueues.get(worker.slot) ?? Promise.resolve()).then(task);
    const tail = result.catch(() => {});
    workerQueues.set(worker.slot, tail);
    return result.finally(() => {
      if (workerQueues.get(worker.slot) === tail) workerQueues.delete(worker.slot);
    });
  }

  const reasoningErrors={
    timeout:'Die Reasoning-Prüfung wurde nicht rechtzeitig abgeschlossen.',
    target_changed:'Das Profil wurde entladen oder während der Reasoning-Prüfung geändert.',
    inconclusive:'Die Laufzeit lieferte keinen eindeutigen Nachweis für die Reasoning-Einstellungen.',
    unavailable:'Für dieses Profil ist keine Reasoning-Prüfung verfügbar.',
    cache_protected:'Der laufende Chat-Cache konnte für die Reasoning-Prüfung nicht gesichert werden.',
    failed:'Die Reasoning-Prüfung konnte nicht abgeschlossen werden.',
  };

  function finishReasoning(job,problem) {
    if (!job) return;
    job.status=problem?{state:'failed',request_id:job.requestId,error:{code:'reasoning_verification_'+problem,
      message:reasoningErrors[problem],request_id:job.requestId}}:{state:'complete',request_id:job.requestId,reused:false};
    if (reasoningQueue.get(job.worker.slot)===job) reasoningQueue.delete(job.worker.slot);
  }

  function reasoningStatus(worker,id) {
    const job=reasoningResults.get(id);
    const metadata=profileMetadata?.(worker,{id});
    if (metadata?.nmsReasoningSource==='runtime_probe') {
      return job?.status.state==='complete' && job.worker===worker && job.identity===profileMetadata.reasoningIdentity(worker,id)
        ? job.status : {state:'complete',reused:true};
    }
    if (!job) return;
    if (job.worker!==worker || job.identity!==profileMetadata.reasoningIdentity(worker,id) || job.status.state==='complete') {
      finishReasoning(job,'target_changed');
    }
    return job.status;
  }

  function queueReasoning(worker,id,requestId) {
    const previous=reasoningQueue.get(worker.slot);
    const status=reasoningStatus(worker,id);
    if (status?.state==='complete') return {state:'complete',reused:true};
    if (previous?.id===id && reasoningQueue.get(worker.slot)===previous) return previous.status;
    if (previous) finishReasoning(previous,'target_changed');
    const job={id,worker,identity:profileMetadata.reasoningIdentity(worker,id),requestId,
      deadline:Date.now()+reasoningVerificationTimeoutMs,status:{state:'waiting',request_id:requestId}};
    reasoningResults.set(id,job);
    if (!job.identity) finishReasoning(job,'unavailable');
    else {
      reasoningQueue.set(worker.slot,job);
      scheduleReasoning(job);
    }
    return job.status;
  }

  async function runReasoningCheck(job) {
    const {worker,id}=job;
    if (reasoningQueue.get(worker.slot)!==job) return;
    const retry=()=>scheduleReasoning(job);
    if (Date.now()>=job.deadline) return finishReasoning(job,'timeout');
    if (!workerAvailable(worker) || routes.get(id)?.worker!==worker) return finishReasoning(job,'target_changed');
    if (temporaryContexts.has(worker.slot) || advancedIn(worker.slot) || activeRequests.has(worker.slot) ||
        workerQueues.has(worker.slot)) return retry();
    const metadata=profileMetadata(worker,{id});
    const identity=profileMetadata.reasoningIdentity(worker,id);
    if (job.identity!==identity) return finishReasoning(job,'target_changed');
    if (metadata.nmsReasoningSource==='runtime_probe') return finishReasoning(job);
    const controller=new AbortController();
    const timeout=setTimeout(()=>controller.abort({timeout:true}),Math.max(1,job.deadline-Date.now()));
    timeout.unref();
    reasoningChecks.set(worker.slot,controller);
    job.status={state:'checking',request_id:job.requestId};
    let result;
    try { result=await onWorker(worker,async()=>{
      const owner=cacheOwners.get(worker.slot);
      if (owner) {
        if (owner.model!==id || !owner.ready || !promptCache) return 'waiting';
        const slots=await fetchJson(worker.port,'/slots?model='+encodeURIComponent(id)+'&autoload=false',headers()).catch(()=>null);
        if (slots?.length!==1 || slots[0]?.is_processing!==false || !Number.isInteger(slots[0].id) || controller.signal.aborted) return 'waiting';
        const saved=await exclusive(()=>promptCache.save(worker,id,owner.session,slots[0].id));
        if (!saved) return 'cache_protected';
        if (controller.signal.aborted) return 'waiting';
        cacheOwners.delete(worker.slot); // The next chat restores its saved session before using this slot.
      }
      return verifyReasoning(worker,id,headers(),controller.signal);
    },true); }
    catch { result='failed'; }
    finally {
      clearTimeout(timeout);
      reasoningChecks.delete(worker.slot);
    }
    if (reasoningQueue.get(worker.slot)!==job) return;
    if (controller.signal.reason?.stopping) return finishReasoning(job,'unavailable');
    if (controller.signal.reason?.timeout) return finishReasoning(job,'timeout');
    if (controller.signal.aborted || result==='waiting') {
      job.status={state:'waiting',request_id:job.requestId};
      return retry();
    }
    if (result==='verified' && profileMetadata(worker,{id}).nmsReasoningSource==='runtime_probe') return finishReasoning(job);
    return finishReasoning(job,result==='changed'||result==='unloaded'?'target_changed':
      ['inconclusive','unavailable','cache_protected'].includes(result)?result:'failed');
  }

  function scheduleReasoning(job) {
    const {worker}=job;
    clearTimeout(reasoningTimers.get(worker.slot));
    const timer=setTimeout(()=>{
      reasoningTimers.delete(worker.slot);
      void runReasoningCheck(job).catch(()=>finishReasoning(job,'failed'));
    },150);
    timer.unref();
    reasoningTimers.set(worker.slot,timer);
  }

  function holdRequest(worker, res) {
    activeRequests.set(worker.slot, (activeRequests.get(worker.slot) ?? 0) + 1);
    const release = () => {
      res.off('finish', release);
      res.off('close', release);
      const remaining = activeRequests.get(worker.slot) - 1;
      if (remaining) activeRequests.set(worker.slot, remaining);
      else activeRequests.delete(worker.slot);
    };
    res.once('finish', release);
    res.once('close', release);
  }

  function applyReasoningDefault(worker,id,payload) {
    if (!profileManagement || !profileMetadata || !id || !record(payload) ||
        Object.hasOwn(payload,'reasoning_effort') || (record(payload.chat_template_kwargs) &&
          ['enable_thinking','reasoning_effort'].some(key=>Object.hasOwn(payload.chat_template_kwargs,key)))) return payload;
    const value=profileManagement.reasoningDefault(profileManagement.read(),id);
    if (value===null || strata?.settingsFor(worker,id)) return payload;
    const capability=profileMetadata(worker,{id}).capabilities?.reasoning;
    if (!capability?.options?.includes(value)) return payload;
    if (capability.parameter==='reasoning_effort') return {...payload,reasoning_effort:value};
    if (capability.parameter==='chat_template_kwargs.enable_thinking' &&
        (payload.chat_template_kwargs===undefined || record(payload.chat_template_kwargs))) {
      return {...payload,chat_template_kwargs:{...payload.chat_template_kwargs,enable_thinking:value}};
    }
    return payload;
  }

  async function namespaceAdapterFor(worker,id,req,pathname,payload,loaded=false) {
    if (req.method!=='POST' || (!responsesEndpoints.has(pathname) && !responsesTokenPaths.has(pathname)) ||
        !isLlamaWorker(worker) || strata?.settingsFor(worker,id) || strata?.lookup(worker,id) ||
        !hasNamespaceTools(payload)) return;
    if (id) {
      let proofs=namespaceCapabilities.get(worker);
      if (!proofs) namespaceCapabilities.set(worker,proofs=new Map());
      let proof=proofs.get(id);
      if (!proof) {
        const query='?'+new URLSearchParams({model:id,autoload:'false'});
        proof=(async()=>{
          if (!loaded && state((await list(worker)).data,id)!=='loaded') return undefined;
          return probeNamespaceTools(async body=>{
            const result=await fetchJson(worker.port,'/v1/responses/input_tokens'+query,headers(),{...body,model:id},2000);
            return result?.input_tokens;
          });
        })().catch(()=>undefined);
        proofs.set(id,proof);
      }
      const native=await proof;
      if (native) return;
      if (native===undefined && proofs.get(id)===proof) proofs.delete(id);
    }
    return adaptNamespaceTools(payload);
  }

  function proxyRequest(worker, req, res, bytes, pathname, id, payload, toolAdapter) {
    const instance = strata?.lookup(worker,id);
    if (toolAdapter) bytes=Buffer.from(JSON.stringify(toolAdapter.request));
    if (chatCompletionPaths.has(pathname) && req.method==='POST') {
      const effective=applyReasoningDefault(worker,id,payload);
      if (effective!==payload) bytes=Buffer.from(JSON.stringify(effective));
    }
    if (req.method === 'POST' && inferenceEndpoints.has(pathname)) {
      inferenceRequests++;
      const sessions = modelSessions.get(worker);
      const counters = id ? sessions?.get(id)?.totals
        : sessions?.size === 1 ? sessions.values().next().value.totals : undefined;
      let generation;
      if (id && generationEndpoints.has(pathname)) {
        generation = activeGenerations.get(worker);
        if (generation?.id !== id) {
          generation = {id, requests:0, requestAt:-Infinity, sampledAt:0, counts:new Map()};
          activeGenerations.set(worker, generation);
        }
        generation.requests++;
      }
      const finish = () => {
        res.off('finish', finish);
        res.off('close', finish);
        if (counters) {
          const event = responseTrace.get(res);
          counters.requests++;
          if (event?.inputTokens != null && event.outputTokens != null) {
            counters.inputTokens += event.inputTokens;
            counters.outputTokens += event.outputTokens;
            counters.usageReported++;
          }
          delete counters.lastCachedInputTokens;
          if (event?.cachedInputTokens != null) {
            counters.cachedInputTokens += event.cachedInputTokens;
            counters.lastCachedInputTokens = event.cachedInputTokens;
            counters.cacheReported++;
          }
        }
        inferenceRequests--;
        if (generation && --generation.requests === 0 && activeGenerations.get(worker) === generation) {
          activeGenerations.delete(worker);
        }
        lastInferenceEnd = performance.now();
      };
      res.once('finish', finish);
      res.once('close', finish);
    }
    if (instance) {
      if (bytes && req.method === 'POST') bytes = Buffer.from(JSON.stringify({...JSON.parse(bytes.toString('utf8')),model:instance.id}));
      if (pathname === '/chat/completions' || pathname === '/responses') req.url = '/v1' + req.url;
      return handler(instance.port,emit,worker,undefined,instance.key)(req,res,bytes);
    }
    handlers.get(worker.slot)(req,res,bytes,responsesEndpoints.has(pathname) ? toolAdapter : undefined);
  }

  function generationRates() {
    const now = performance.now();
    const rates = [];
    for (const [worker, generation] of activeGenerations) {
      if (!generation.sampling && now - generation.requestAt >= 1000) {
        generation.sampling = true;
        generation.requestAt = now;
        const instance = strata?.lookup(worker,generation.id);
        if (instance) {
          void sampleStrata(instance, 900).then(sample => {
            generation.rate=sample.rate;
            generation.promptRate=sample.promptRate;
            generation.lastPromptRate=sample.lastPromptRate;
            generation.phase=sample.phase;
            generation.usage=sample.usage;
            generation.sampledAt=performance.now();
          }).catch(()=>{generation.rate=undefined;generation.promptRate=undefined;generation.lastPromptRate=undefined;generation.phase=undefined;generation.usage=undefined;})
            .finally(()=>{generation.sampling=false;});
        } else {
        const path = '/slots?' + new URLSearchParams({model:generation.id,autoload:'false'});
        void fetchJson(worker.port, path, headers(), undefined, 900).then(slots => {
          const counts = new Map();
          let inputTokens = 0, outputTokens = 0, hasUsage = false, usageIncomplete = false;
          let prefill = false, decode = false;
          for (const slot of Array.isArray(slots) ? slots : []) {
            const next = Array.isArray(slot?.next_token) ? slot.next_token[0] : slot?.next_token;
            if (slot?.is_processing === true && Number.isSafeInteger(slot.id) &&
                Number.isSafeInteger(slot.id_task) && Number.isSafeInteger(next?.n_decoded) && next.n_decoded >= 0) {
              counts.set(`${slot.id}:${slot.id_task}`, {decoded:next.n_decoded, processed:slot.n_prompt_tokens_processed});
              if (next.n_decoded > 0) decode = true;
              else prefill = true;
              // n_prompt_tokens is the growing sequence length in llama.cpp.
              // Once generating, processed plus cached tokens describes the input.
              if (next.n_decoded > 0) {
                if (Number.isSafeInteger(slot.n_prompt_tokens_processed) && slot.n_prompt_tokens_processed >= 0 &&
                    Number.isSafeInteger(slot.n_prompt_tokens_cache) && slot.n_prompt_tokens_cache >= 0) {
                  inputTokens += slot.n_prompt_tokens_processed + slot.n_prompt_tokens_cache;
                  outputTokens += next.n_decoded;
                  hasUsage = true;
                } else usageIncomplete = true;
              }
            }
          }
          const sampledAt = performance.now();
          const interval = sampledAt - generation.sampledAt;
          let tokens = 0, promptTokens = 0;
          for (const [task, count] of counts) {
            const before = generation.counts.get(task);
            if (!before) continue;
            if (count.decoded > before.decoded) tokens += count.decoded - before.decoded;
            if (count.decoded === 0 && before.decoded === 0 && Number.isSafeInteger(count.processed) &&
                Number.isSafeInteger(before.processed) && count.processed > before.processed) {
              promptTokens += count.processed - before.processed;
            }
          }
          generation.rate = tokens && interval > 0 && interval < 2600 ? tokens * 1000 / interval : undefined;
          generation.promptRate = promptTokens && interval > 0 && interval < 2600 ? promptTokens * 1000 / interval : undefined;
          generation.phase = decode ? 'decode' : prefill ? 'prefill' : undefined;
          generation.usage = hasUsage && !usageIncomplete ? {inputTokens,outputTokens} : undefined;
          generation.counts = counts;
          generation.sampledAt = sampledAt;
        }).catch(() => {
          generation.rate = undefined;
          generation.promptRate = undefined;
          generation.phase = undefined;
          generation.usage = undefined;
          generation.counts.clear();
        }).finally(() => { generation.sampling = false; });
        }
      }
      if ((generation.rate != null || generation.promptRate != null || generation.usage || generation.phase) && now - generation.sampledAt < 2300) {
        rates.push({gpuSlot:worker.slot, sampledAt:Math.round(performance.timeOrigin + generation.sampledAt),
          phase:generation.phase, tokensPerSecond:generation.rate, promptTokensPerSecond:generation.promptRate,
          lastPromptTokensPerSecond:generation.lastPromptRate, ...generation.usage});
      }
    }
    return rates.sort((first, second) => first.gpuSlot - second.gpuSlot);
  }

  async function requireIdleModel(worker, model) {
    const busy = () => new MemoryAdmissionError('model_switch_busy',
      'Das aktuelle Modell verarbeitet noch Anfragen. Bitte nach Abschluss erneut versuchen.');
    if (activeRequests.has(worker.slot)) throw busy();
    let slots;
    if (model.status.value === 'loaded') {
      // A client can disconnect before llama.cpp has actually stopped generating.
      const instance = strata?.lookup(worker,model.id);
      slots = await fetchJson(instance?.port ?? worker.port,
        '/slots?model=' + encodeURIComponent(model.id) + '&autoload=false',
        instance ? {authorization:'Bearer ' + instance.key} : headers()).catch(() => null);
      if (!Array.isArray(slots) || !slots.length || slots.some(slot => typeof slot?.is_processing !== 'boolean')) {
        throw new MemoryAdmissionError('model_switch_idle_unknown',
          'Der Server konnte nicht bestätigen, dass das aktuelle Modell inaktiv ist.');
      }
      if (slots.some(slot => slot.is_processing)) throw busy();
    }
    return slots;
  }

  async function unloadIdle(worker, model, canceled) {
    const slots = await requireIdleModel(worker,model);
    if (canceled()) return false;
    const owner = cacheOwners.get(worker.slot);
    if (promptCache && owner?.ready && owner.model === model.id && slots?.length === 1) {
      await promptCache.save(worker,model.id,owner.session,slots[0].id);
    }
    if (canceled()) return false;
    cacheOwners.delete(worker.slot);
    unloadingWorkers.add(worker);
    try {
      try {
        if (strata?.lookup(worker,model.id)) await strata.stop();
        else await fetchJson(worker.port, '/models/unload', headers(), {model:model.id});
      } catch (_) {
        throw new MemoryAdmissionError('model_switch_unload_failed', 'Das aktuelle Modell konnte nicht entladen werden.');
      }
      // The router acknowledges /models/unload before the model subprocess exits.
      const deadline = Date.now() + 15000;
      while (state((await list(worker)).data, model.id) !== 'unloaded') {
        if (Date.now() >= deadline) {
          throw new MemoryAdmissionError('model_switch_unload_timeout', 'Das aktuelle Modell wurde nicht rechtzeitig entladen.');
        }
        await delay(100);
      }
      loadedMemory.delete(worker);
      return true;
    } finally {
      unloadingWorkers.delete(worker);
    }
  }

  async function loadStrata(worker, id, canceled, launch) {
    await strata.load(worker,id,launch ?? strata.prepare(worker,id,strata.settingsFor(worker,id)),canceled);
  }

  function loadShared(worker, id, canceled = () => false, progress = () => {}) {
    return exclusive(async () => {
      if (canceled()) return false;
      const all = await Promise.all(workers.map(list));
      const models = all[indexOfWorker(worker)].data;
      const current = state(models, id);
      if (current === 'loaded') return true;
      if (!current) throw new RoutedRequestError(404, 'model_not_found', 'Die angefragte Modell-ID wurde nicht gefunden.');
      if (all.some(result => result.data.some(model => ['loading','unloading'].includes(model.status?.value)))) {
        throw new MemoryAdmissionError('shared_ram_busy', 'Ein Modell wird noch geladen oder entladen. Bitte erneut versuchen.');
      }
      const profile = (sharedProfiles?.(worker) ?? (worker.runtimeOptions && worker.presetPath ? readProfiles(worker.presetPath) : budget?.(worker)))?.get(id.toLowerCase());
      const common = !!sharedProfiles || worker.mode==='shared' || !!(profile && runtimeProfile.needsMemoryAdmission(worker.root ?? '.',profile));
      const strataProfile = strata?.settingsFor(worker,id);
      let launch;
      if (strataProfile) {
        try {
          launch = strata.prepare(worker,id,strataProfile);
          await strata.verifyLaunch?.(launch,canceled);
        }
        catch (error) {
          log('Strata-Konfiguration: ' + (error.code ?? error.message));
          throw new RoutedRequestError(409,'strata_prepare_failed','Strata-Konfiguration oder Laufzeit ist für dieses Profil nicht verfügbar. Bitte Serverlogs prüfen.');
        }
      } else checkRuntimeProfile(worker,profile);
      const incumbent = models.find(model => model.id !== id && ['loaded','sleeping'].includes(model.status?.value));
      if ((launch || profile || !sharedProfiles) && incumbent) {
        progress('unloading');
        if (!await unloadIdle(worker, incumbent, canceled)) return false;
      }
      if (canceled()) return false;
      if (launch) {
        progress('loading');
        try { await loadStrata(worker,id,canceled,launch); }
        catch (error) {
          log('Strata-Start: ' + (error.code ?? error.message));
          if (canceled()) return false;
          throw new RoutedRequestError(503,'strata_load_failed','Strata konnte das Modell nicht laden. Bitte Serverlogs prüfen.');
        }
        return true;
      }
      progress('checking');
      const amount = await check(worker.root, profile,
        (root, item) => estimate(root,item,{...memoryOptions(worker),shared:common}), freeRam, common);
      if (canceled()) return false;

      // Hold the shared reservation until the worker has finished loading.
      // Tokenizing an empty string reaches the model and also wakes a sleeping
      // worker. The original inference request is still forwarded unmodified.
      progress('loading');
      if (amount !== undefined) log('NMS_RAM GPU ' + worker.slot + ' · ' + amount + ' MiB reserviert');
      try {
        await fetchJson(worker.port,'/tokenize',headers(),{model:id,content:'',add_special:false},0);
      } catch (_) {
        if (!sharedProfiles) throw new RoutedRequestError(503, 'model_load_failed', 'Das Modell konnte nicht geladen werden. Bitte Serverlogs prüfen.');
        throw new MemoryAdmissionError('shared_ram_load_failed', 'Das Modell konnte nach der RAM-Prüfung nicht geladen werden. Bitte Serverlogs prüfen.');
      } finally {
        if (amount !== undefined) log('NMS_RAM GPU ' + worker.slot + ' · RAM-Prüfung für nächsten Ladevorgang frei');
      }
      await captureLoadedMemory(worker);
      return true;
    });
  }

  async function trackedLoad(worker,id,canceled) {
    const progress=phase=>loadProgress.set(id,phase);
    progress('queued');
    try {
      const loaded=await loadShared(worker,id,canceled,progress);
      if (loaded) loadProgress.set(id,'loaded');
      else loadProgress.delete(id);
      return loaded;
    } catch (error) {
      loadProgress.set(id,'failed');
      throw error;
    }
  }

  function checkOnce(id, profile, worker) {
    if (pending.has(id)) return pending.get(id);
    const promise = exclusive(() => check(worker.root, profile, (root,p) => estimate(root,p,{bin:worker.bin,device:worker.device})));
    const settled = promise.finally(() => pending.delete(id));
    pending.set(id, settled);
    return settled;
  }

  async function prepareChatCache(req, res, worker, id) {
    const previous = cacheOwners.get(worker.slot);
    cacheOwners.delete(worker.slot);
    if (activeRequests.has(worker.slot)) return;
    const session = cacheSession(req);
    if (!session) return;
    const slots = await fetchJson(worker.port,'/slots?model=' + encodeURIComponent(id) + '&autoload=false',headers()).catch(()=>null);
    if (!Array.isArray(slots) || slots.length !== 1 || slots[0]?.is_processing !== false || !Number.isInteger(slots[0].id)) return;
    if (previous?.model !== id || previous.session !== session || !previous.ready) {
      await exclusive(() => promptCache.restore(worker,id,session,slots[0].id));
    }
    if (res.destroyed) return;
    const current = {model:id,session,ready:false};
    cacheOwners.set(worker.slot,current);
    res.once('finish',()=>{
      const trace = responseTrace.get(res);
      current.ready = res.statusCode === 200 && !trace?.errorCode &&
        (!trace?.streaming || trace.streamOutcome === 'completed');
    });
  }


  async function activateContext(worker,id,value) {
    await fetchJson(worker.port,'/tokenize',headers(),{model:id,content:'',add_special:false},0);
    const props = await fetchJson(worker.port,'/props?model='+encodeURIComponent(id)+'&autoload=false',headers());
    const active = props?.default_generation_settings?.n_ctx;
    // llama.cpp aligns the single-slot context to a 256-token boundary.
    const aligned = Math.ceil(value / 256) * 256;
    if (!Number.isSafeInteger(active) || active < 1 || (value !== 0 && active !== value && active !== aligned)) {
      throw new ContextError('context_load_failed');
    }
    await captureLoadedMemory(worker);
    return active;
  }

  async function reloadPreset(worker) {
    const models = await fetchJson(worker.port,'/models?reload=1',headers());
    if (!Array.isArray(models?.data)) throw new ContextError('context_load_failed');
    return models.data;
  }

  async function restoreTemporary(worker,canceled) {
    const previous = temporaryContexts.get(worker.slot);
    if (!previous) return true;
    const model = (await list(worker)).data.find(item=>item.id===previous.id);
    if (['loading','unloading'].includes(model?.status?.value)) {
      throw new MemoryAdmissionError('model_switch_busy','Der Modellplatz wird noch umgeschaltet.');
    }
    const plan = contextConfiguration.prepare(worker,previous.id,previous.saved,undefined,false,undefined,true);
    if (['loaded','sleeping'].includes(model?.status?.value) && !await unloadIdle(worker,model,canceled)) return false;
    let staged = false;
    try {
      plan.stage();
      staged = plan.workerChanged;
      await reloadPreset(worker);
      temporaryContexts.delete(worker.slot);
      return true;
    } catch (error) {
      try {
        if (staged) {
          plan.restore();
          await reloadPreset(worker);
        }
        if (['loaded','sleeping'].includes(model?.status?.value)) await activateContext(worker,previous.id,plan.effective);
      } catch {
        throw new ContextError('context_restore_failed');
      }
      throw new ContextError('context_load_failed');
    }
  }

  async function changeContext(worker,id,value,expected,persistent) {
    const temp = temporaryContexts.get(worker.slot);
    const plan = contextConfiguration.prepare(worker,id,value,expected,persistent,persistent?undefined:temp);
    checkRuntimeProfile(worker,plan.profile);
    const models = (await list(worker)).data;
    const target = models.find(model=>model.id===id);
    if (!target || !['loaded','sleeping','unloaded'].includes(target.status?.value)) {
      throw new MemoryAdmissionError('model_switch_busy','Der Modellplatz wird noch umgeschaltet.');
    }
    const targetLoaded = ['loaded','sleeping'].includes(target.status.value);
    const activate = !persistent || targetLoaded;
    const incumbent = activate ? models.find(model=>['loaded','sleeping'].includes(model.status?.value)) : undefined;
    if (!plan.workerChanged && persistent && plan.current===value && !temp) {
      return {success:true,model:id,contextTokens:plan.current,applyOnNextLoad:!targetLoaded};
    }
    if (activeRequests.has(worker.slot) && (activate || plan.workerChanged)) {
      throw new MemoryAdmissionError('model_switch_busy','Das aktuelle Modell verarbeitet noch Anfragen.');
    }
    let unloaded = false, staged = false;
    const restoreValue = incumbent ? plan.previousContext(incumbent.id) : 0;
    contextOperations.set(worker.slot,{id,saved:plan.current});
    try {
      if (incumbent) {
        await unloadIdle(worker,incumbent,()=>false);
        unloaded = true;
      }
      const estimateForWorker = (root,profile)=>estimate(root,profile,{...memoryOptions(worker),shared:true});
      await check(worker.root,plan.profile,estimateForWorker,freeRam,true);
      plan.stage();
      staged = plan.workerChanged;
      if (staged) {
        const updated = (await reloadPreset(worker)).find(model=>model.id===id);
        const args = updated?.status?.args;
        const index = Array.isArray(args) ? args.indexOf('--ctx-size') : -1;
        if (!updated || (index >= 0 && Number(args[index+1]) !== value)) throw new ContextError('context_load_failed');
      }
      const active = activate ? await activateContext(worker,id,value) : undefined;
      if (persistent) {
        plan.save();
        if (temp?.id===id) temporaryContexts.delete(worker.slot);
      } else {
        temporaryContexts.set(worker.slot,{id,saved:plan.current});
      }
      return {success:true, model:id, contextTokens:persistent?value:plan.current,
        ...(active !== undefined && {activeContextTokens:active}), applyOnNextLoad:!activate};
    } catch (error) {
      try {
        if (staged || unloaded || activate) {
          const loaded = (await list(worker)).data.find(model=>model.id===id && ['loaded','sleeping'].includes(model.status?.value));
          // If the load was attempted, drop the candidate before reloading the previous preset.
          if (loaded && (staged || unloaded || !incumbent)) await unloadIdle(worker,loaded,()=>false);
        }
        if (staged) {
          plan.restore();
          await reloadPreset(worker);
        }
        if (unloaded && incumbent) await activateContext(worker,incumbent.id,restoreValue);
      } catch {
        throw new ContextError('context_restore_failed');
      }
      if (error instanceof ContextError || error instanceof MemoryAdmissionError) throw error;
      throw new ContextError('context_load_failed');
    } finally { contextOperations.delete(worker.slot); }
  }

  async function contextChangeResponse(req,res,trace,input,persistent) {
    if (!contextConfiguration) throw new RoutedRequestError(404,'context_not_supported','Diese Servereinrichtung unterstützt keine Kontextverwaltung.');
    const requirePermission = () => {
      if (!hasContextPermission(req)) throw new RoutedRequestError(403,'context_management_forbidden',
        req.socket.encrypted ? 'Dieser API-Schlüssel ist nicht für die Profilverwaltung freigegeben.' : 'Profilverwaltung erfordert HTTPS.');
    };
    requirePermission();
    if (!validContext(input?.contextTokens) || typeof input.model !== 'string'
      || (Object.hasOwn(input,'expectedContextTokens') && !validContext(input.expectedContextTokens))) {
      throw new ContextError('context_invalid');
    }
    const route = routes.get(input.model);
    if (!route) throw new RoutedRequestError(404,'model_not_found','Die angefragte Modell-ID wurde nicht gefunden.');
    trace.model = route.id;
    markWorker(trace,route.worker);
    const result = await onWorker(route.worker,()=>exclusive(()=>{
      if (!res.destroyed) {
        requirePermission();
        if (advancedIn(route.worker.slot) || routes.get(input.model)?.worker!==route.worker) throw profileBusy();
        return changeContext(route.worker,route.id,input.contextTokens,input.expectedContextTokens,persistent);
      }
    }));
    if (result) sendJson(res,200,result);
  }

    const advancedAllowed = req => !!(req.socket.encrypted && authorizeAdvanced?.(req));
    const requireAdvanced = req => {
      if (!advancedAllowed(req)) throw new ProfileError(403,'profile_management_forbidden',
        'Die erweiterte Profilverwaltung erfordert HTTPS und einen dafür freigegebenen API-Schlüssel.');
    };

    const advancedIn = slot => [...advancedLoads.values()].find(record=>record.slots.includes(slot));
    const profileBusy = () => new ProfileError(409,'profile_busy',
      'Ein betroffener GPU-Platz verarbeitet eine Anfrage oder verwendet eine temporäre Einstellung.');
    const missingProfile = () => new RoutedRequestError(404,'model_not_found','Die angefragte Modell-ID wurde nicht gefunden.');
    const onWorkers = (selected, task) => selected.reduceRight((next,worker)=>()=>onWorker(worker,next),task)();
    const profileLimit = (route) => profileMetadata?.modelLimit?.(route.worker,route.id);
    const reasoningCapability = (route) => profileMetadata?.(route.worker,{id:route.id})?.capabilities?.reasoning;
    const workerOptions = worker => ({...memoryOptions(worker),shared:true});
    const contextFromPreset = (worker,id) => Number(readProfiles(worker.presetPath).get(id.toLowerCase())?.get('ctx-size')) || 0;

    function selectProfile(id) {
      const route=typeof id==='string' && routes.get(id);
      if (!route) throw missingProfile();
      return route;
    }

    async function reloadProfilePresets(text,slots) {
      await reload(updateRoutes,{text,slots});
    }

    async function applyLocalProfiles(input, canceled) {
      const {splitPresets} = require('./gpu-runtime.cjs');
      const {ids, expected, updated, files, modelRoot} = input ?? {};
      if (!Array.isArray(ids) || !ids.length || ids.some(id => typeof id !== 'string' || !id || id.length > 160) ||
          !/^[0-9a-f]{64}$/.test(expected ?? '') || typeof updated !== 'string' || !Array.isArray(files)) {
        throw new ProfileError(400,'profile_setting_invalid','Die lokale Profiländerung ist ungültig.');
      }
      const changed = new Set(ids.map(id => id.toLowerCase()));
      const file = path.join(localProfileRoot,'config','models.ini');
      const original = fs.readFileSync(file,'utf8');
      const verifyOriginal = () => {
        if (fs.readFileSync(file,'utf8') !== original) throw profileChanged();
      };
      const profileChanged = () => new ProfileError(409,'profile_changed',
        'Die Profilkonfiguration wurde zwischenzeitlich geändert. Bitte erneut öffnen.');
      if (createHash('sha256').update(original).digest('hex') !== expected) throw profileChanged();
      const before = splitPresets(original,workerSlots).assignments;
      const after = splitPresets(updated,workerSlots).assignments;
      const originalProfiles = parseProfiles(original);
      const newProfiles = parseProfiles(updated);
      const deleting = [...changed].every(id=>!after.has(id));
      const adding = [...changed].every(id=>!before.has(id) && after.has(id));
      const outside = [...new Set([...before.keys(),...after.keys()])].filter(id => !changed.has(id));
      const outsideChanged = outside.some(id => before.get(id) !== after.get(id) ||
        JSON.stringify([...(originalProfiles.get(id) ?? [])]) !== JSON.stringify([...(newProfiles.get(id) ?? [])]));
      const invalidTarget = !adding && [...changed].some(id => !before.has(id) || deleting === after.has(id) ||
        (!deleting && originalProfiles.get(id)?.get('model') !== newProfiles.get(id)?.get('model')));
      if (outsideChanged || invalidTarget || (!deleting && files.length)) {
        throw new ProfileError(400,'profile_setting_invalid','Die Änderung betrifft weitere oder unbekannte Profile.');
      }
      if (!deleting && profileManagement) for (const id of ids) {
        const desired=profileManagement.reasoningDefault(updated,id);
        const previous=profileManagement.reasoningDefault(original,id);
        const route=routes.get(id);
        if (desired!==null && desired!==previous && !reasoningCapability(route ?? {id,worker:workerForSlot(before.get(id.toLowerCase()))})?.options?.includes(desired)) {
          throw new ProfileError(400,'profile_setting_invalid','Die Reasoning-Vorgabe wurde für dieses Profil nicht bestätigt.',{field:'reasoningDefault'});
        }
      }
      const slots = [...new Set([...changed].flatMap(id => [before.get(id),after.get(id)]).filter(Boolean))];
      const affected = workers.filter(worker => slots.includes(worker.slot));
      const stagedFiles = [];
      const models = [...changed].map(id=>originalProfiles.get(id)?.get('model'));
      const profileOnly = deleting && files.length===0;
      const usesLlama = [...changed].some(id=>!originalProfiles.get(id)?.has('# nms-strata'));
      const checkedRemovalFiles = () => validateLocalRemovalFiles(modelRoot,files,models,{
        usesLlama, serverRoot:localProfileRoot, profiles:originalProfiles, deleting:changed,
      });
      if (deleting && !profileOnly) checkedRemovalFiles();
      const changePresets = text => reload(updateRoutes,{text,slots,profiles:changed});

      return onWorkers(affected,()=>exclusive(async()=>{
        if (canceled()) return;
        verifyOriginal();
        if (profileOnly) requireMissingModelFiles(modelRoot,models,usesLlama);
        if ([...advancedLoads.values()].some(entry => changed.has(entry.model.toLowerCase())) ||
            [...temporaryContexts.values()].some(entry => changed.has(entry.id.toLowerCase()))) {
          throw profileBusy();
        }
        const snapshots = await Promise.all(affected.map(list));
        const active = [];
        for (const [index, worker] of affected.entries()) {
          for (const model of snapshots[index].data.filter(item => changed.has(item.id.toLowerCase()))) {
            if (['loading','unloading'].includes(model.status?.value)) throw profileBusy();
            if (['loaded','sleeping'].includes(model.status?.value)) {
              active.push({worker,model,context:contextFromPreset(worker,model.id)});
            }
          }
        }
        // Verify all targets before unloading any of them.
        for (const {worker,model} of active) await requireIdleModel(worker,model);

        const unloaded = [];
        let presetAttempted = false;
        let presetSaved = false;
        try {
          for (const entry of active) {
            if (!await unloadIdle(entry.worker,entry.model,canceled)) throw profileBusy();
            unloaded.push(entry);
          }
          if (canceled()) throw profileBusy();
          verifyOriginal();
          presetAttempted = true;
          await changePresets(updated);
          for (const id of ids) {
            const route = [...routes.values()].find(route => route.id.toLowerCase() === id.toLowerCase());
            if (deleting ? route : route?.worker.slot !== after.get(id.toLowerCase())) {
              throw new ProfileError(503,'profile_apply_failed','Die Modellliste bestätigt die Änderung nicht.');
            }
          }
          if (canceled()) throw profileBusy();
          verifyOriginal();
          if (profileOnly) requireMissingModelFiles(modelRoot,models,usesLlama);
          const paths = deleting && !profileOnly ? checkedRemovalFiles() : [];
          replacePreset(file,updated,{backup:true,expected:original});
          presetSaved = true;
          for (const source of paths) {
            const staged = source + '.nms-removing-' + randomUUID();
            fs.renameSync(source,staged);
            stagedFiles.push({source,staged});
          }
        } catch (error) {
          try {
            for (const {source,staged} of stagedFiles.reverse()) {
              if (fs.existsSync(source)) throw Error('A model file appeared during rollback');
              fs.renameSync(staged,source);
            }
            if (presetSaved) replacePreset(file,original,{expected:updated});
            if (presetAttempted) await changePresets(original);
            for (const {worker,model,context} of unloaded) {
              if (strata?.settingsFor(worker,model.id)) await loadStrata(worker,model.id,()=>false);
              else await activateContext(worker,model.id,context);
            }
          } catch {
            throw new ProfileError(503,'profile_restore_failed','Die vorherige Modellkonfiguration konnte nicht vollständig wiederhergestellt werden.');
          }
          if (error instanceof ProfileError || error instanceof MemoryAdmissionError) throw error;
          throw new ProfileError(503,'profile_apply_failed','Die Modelländerung wurde zurückgenommen.');
        }
        const retained = [];
        for (const {staged} of stagedFiles) {
          try { fs.unlinkSync(staged); } catch { retained.push(staged); }
        }
        return {success:true,unloaded:unloaded.map(({model})=>model.id),retained};
      }));
    }

    async function restoreAdvanced(entry,canceled) {
      if (canceled()) return false;
      if (entry.slots.some(slot=>activeRequests.has(slot))) throw profileBusy();
      const worker=selectProfile(entry.model).worker;
      const model=(await list(worker)).data.find(model=>model.id===entry.model);
      if (['loading','unloading'].includes(model?.status?.value)) throw profileBusy();
      const loaded=['loaded','sleeping'].includes(model?.status?.value);
      if (loaded && !await unloadIdle(worker,model,canceled)) return false;
      try {
        await reloadProfilePresets(profileManagement.read(),entry.slots);
        advancedLoads.delete(entry.model);
        loadProgress.delete(entry.model);
        return true;
      } catch {
        if (loaded) {
          try { await activateContext(worker,entry.model,entry.context); }
          catch { throw new ProfileError(503,'profile_restore_failed','Das vorherige Modell konnte nicht wieder geladen werden.'); }
        }
        throw new ProfileError(503,'profile_apply_failed','Die temporäre Einstellung konnte nicht zurückgesetzt werden.');
      }
    }

    async function runAdvanced(req,res,trace,input,operation) {
      requireAdvanced(req);
      if (!record(input)) throw new ProfileError(400,'profile_setting_invalid','Die Profileinstellungen müssen als JSON-Objekt vorliegen.');
      if (operation==='duplicate' && typeof input.newModel!=='string') {
        throw new ProfileError(400,'profile_setting_invalid','Für die Profilkopie fehlt die neue Modell-ID.',{field:'newModel'});
      }
      const task=onWorkers(workers,()=>exclusive(async()=>{
        if (res.destroyed) return;
        requireAdvanced(req);
        const route=selectProfile(input.model);
        if (operation==='duplicate' && [...routes.keys()].some(id=>id.toLowerCase()===input.newModel.toLowerCase())) {
          throw new ProfileError(409,'profile_exists','Diese Modell-ID ist bereits vergeben.');
        }
        trace.model=route.id;
        const temporary=operation==='temporary';
        const source=route.worker;
        const plan=profileManagement.plan({
          model:route.id,settings:temporary||operation==='preflight'?input.overrides:input.settings,
          expectedRevision:input.expectedRevision,...(operation==='duplicate' && {newModel:input.newModel}),
        },profileLimit(route),operation,reasoningCapability(route)?.options);
        const target=workerForSlot(plan.slot);
        if (!target) throw new RoutedRequestError(409,'profile_gpu_unavailable','Die diesem Profil zugeordnete Grafikkarte ist nicht verfügbar.');
        markWorker(trace,target);
        const preset=target.mode==='shared'
          ? require('./gpu-runtime.cjs').splitPresets(plan.text,[target.slot],target.devices).parts[0] : plan.text;
        const profile=parseProfiles(preset).get(plan.id.toLowerCase());
        if (temporary || operation==='preflight') checkRuntimeProfile(target,profile);
        if (operation==='preflight') {
          const snapshots=await Promise.all(workers.map(list));
          const current=snapshots[indexOfWorker(target)].data.find(model=>['loaded','sleeping'].includes(model.status?.value));
          const sourceModel=source!==target && snapshots[indexOfWorker(source)].data.find(model=>
            model.id===route.id && ['loaded','sleeping'].includes(model.status?.value));
          const busy=activeRequests.has(target.slot) || (source!==target && activeRequests.has(source.slot)) ||
            snapshots.some(snapshot=>snapshot.data.some(model=>['loading','unloading'].includes(model.status?.value)));
          const previous=await estimate(target.root,profile,workerOptions(target));
          const freeMiB=(freeRam ?? (()=>Math.floor(os.freemem()/1048576)))();
          let admission='available', block;
          try { await check(target.root,profile,()=>previous,()=>freeMiB,true); }
          catch (error) {
            if (!(error instanceof MemoryAdmissionError)) throw error;
            admission=(current || sourceModel) && ['insufficient_available_ram','insufficient_shared_ram'].includes(error.code)
              ? 'recheck_after_unload' : 'blocked';
            block={code:error.code,...(error.details && {details:error.details})};
          }
          return {model:plan.id,gpuSlot:target.slot,estimated:true,admission:busy?'busy':admission,
            ...(current && {loadedModel:current.id}), freeRamMiB:freeMiB,
            estimatedRamMiB:typeof previous==='number'?previous:previous.host,
            estimatedLoadRamMiB:typeof previous==='number'?previous:previous.load,
            ...(Number.isSafeInteger(previous?.deviceMiB) && {estimatedVramMiB:previous.deviceMiB}),
            ...(Array.isArray(previous?.devices) && {devices:previous.devices}),
            ...(block && {block})};
        }

        if (!plan.backendChanged && !temporary) {
          plan.save();
          return {success:true, ...profileManagement.describe(plan.text,plan.id,profileLimit(route),reasoningCapability(route)?.options),
            applyOnNextLoad:false};
        }
        const slots=[...new Set(operation==='duplicate'?[target.slot]:[source.slot,target.slot])];
        if (slots.some(slot=>advancedIn(slot) || temporaryContexts.has(slot))) throw profileBusy();
        if (slots.some(slot=>activeRequests.has(slot))) throw profileBusy();
        const snapshots=await Promise.all(workers.map(list));
        if (snapshots.some(snapshot=>snapshot.data.some(model=>['loading','unloading'].includes(model.status?.value)))) throw profileBusy();
        const removed=[];
        let reloaded=false;
        if (temporary) loadProgress.set(plan.id,'checking');
        try {
          if (operation!=='duplicate') {
            for (const worker of workers.filter(w=>slots.includes(w.slot))) {
              const model=snapshots[indexOfWorker(worker)].data.find(candidate=>
                ['loaded','sleeping'].includes(candidate.status?.value) &&
                (candidate.id===route.id || (temporary && worker===target)));
              if (!model) continue;
              const previous=contextFromPreset(worker,model.id);
              if (temporary) loadProgress.set(plan.id,'unloading');
              if (!await unloadIdle(worker,model,()=>res.destroyed)) throw profileBusy();
              removed.push({worker,id:model.id,previous});
            }
          }
          if (temporary) {
            loadProgress.set(plan.id,'checking');
            await check(target.root,profile,(root,item)=>estimate(root,item,workerOptions(target)),freeRam,true);
          }
          if (res.destroyed) throw profileBusy();
          await reloadProfilePresets(plan.text,slots);
          reloaded=true;
          const destination=selectProfile(plan.id);
          if (destination.worker!==target || destination.id!==plan.id) throw profileBusy();
          if (temporary) {
            loadProgress.set(plan.id,'loading');
            const context=plan.settings.contextTokens ?? 0;
            const active=await activateContext(target,plan.id,context);
            advancedLoads.set(plan.id,{model:plan.id,context,slots,overrides:input.overrides});
            loadProgress.set(plan.id,'loaded');
            return {success:true,model:plan.id,gpuSlot:target.slot,activeContextTokens:active,
              contextTokens:profileManagement.describe(plan.original,plan.id,profileLimit(destination)).settings.contextTokens ?? 0,
              applyOnNextLoad:false,temporary:true};
          }
          plan.save();
          loadProgress.delete(plan.id);
          return {success:true,...profileManagement.describe(plan.text,plan.id,profileLimit(destination)),applyOnNextLoad:true};
        } catch(error) {
          if (temporary) loadProgress.set(plan.id,'failed');
          markWorker(trace,target);
          try {
            if (temporary && reloaded) {
              const candidate=(await list(target)).data.find(model=>model.id===plan.id && ['loaded','sleeping'].includes(model.status?.value));
              if (candidate) await unloadIdle(target,candidate,()=>false);
            }
            if (reloaded) await reloadProfilePresets(plan.original,slots);
            for (const {worker,id,previous} of removed) await activateContext(worker,id,previous);
          } catch {
            throw new ProfileError(503,'profile_restore_failed','Die vorherige Modellkonfiguration konnte nicht vollständig wiederhergestellt werden.');
          }
          if (error instanceof ProfileError || error instanceof MemoryAdmissionError || error instanceof ContextError) throw error;
          throw new ProfileError(503,'profile_apply_failed','Die Profileinstellungen konnten nicht übernommen werden.');
        }
      }));
      if (operation!=='preflight') profileMutation={source:task,settled:task.catch(()=>{})};
      try {
        const result=await task;
        if (result) sendJson(res,operation==='duplicate'?201:200,result);
      } finally {
        if (operation!=='preflight') {
          const pending=profileMutation;
          // Keep the most recent queued mutation visible to catalog readers.
          if (pending && pending.source===task) profileMutation=undefined;
        }
      }
    }

    async function remoteCache(req,res,url,trace) {
      if (req.method!=='GET' && req.method!=='DELETE') { req.resume(); return sendJson(res,405,{}); }
      const own=url.searchParams.get('scope')==='session';
      if (url.searchParams.has('scope') && !own && url.searchParams.get('scope')!=='profile') {
        throw new ProfileError(400,'profile_setting_invalid','Unbekannter Cache-Bereich.',{field:'scope'});
      }
      if (!own || !req.socket.encrypted || !keys().length) requireAdvanced(req);
      const model=url.searchParams.get('model');
      const route=model ? selectProfile(model) : null;
      if (!route && (req.method==='DELETE' || own)) throw missingProfile();
      const session=own && cacheSession(req);
      if (own && !session) throw new ProfileError(400,'cache_session_required','Eine gültige Cache-Session-ID ist erforderlich.');
      if (route) { trace.model=route.id; markWorker(trace,route.worker); }
      const result=await onWorkers(route?[route.worker]:[],()=>exclusive(()=>{
        if (res.destroyed) return;
        if (!own || !req.socket.encrypted || !keys().length) requireAdvanced(req);
        if (!isAllowed(req,keys())) throw new ProfileError(401,'invalid_api_key','Ein gültiger API-Schlüssel ist erforderlich.');
        if (route && selectProfile(model).worker!==route.worker) throw profileBusy();
        if (req.method==='DELETE' && activeRequests.has(route.worker.slot)) throw profileBusy();
        let output;
        try { output=promptCache.remote({action:req.method==='DELETE'?'clear':'status',id:route?.id,session}); }
        catch { throw new ProfileError(503,'cache_operation_failed','Die Cache-Dateien konnten nicht vollständig verarbeitet werden.'); }
        if (req.method==='DELETE') {
          const owner=cacheOwners.get(route.worker.slot);
          if (owner?.model===route.id && (!own || owner.session===session)) cacheOwners.delete(route.worker.slot);
        }
        return output;
      }));
      if (result) sendJson(res,200,result);
    }

  async function catalogue(results, local) {
    const placement = local ? await Promise.all(results.map(({data}, index) =>
      observeLoadedMemory(workers[index], data))) : [];
    const groups = new Map();
    const savedConfig = profileManagement?.read();
    const rows = results.flatMap((result,i)=>{
      const worker = workers[i];
      const runtimeProfiles = worker.runtimeOptions && worker.presetPath ? readProfiles(worker.presetPath) : null;
      const enabled = promptCache?.configuredProfiles(worker);
      const operation = contextOperations.get(worker.slot);
      const temporary = temporaryContexts.get(worker.slot);
      return result.data.map(model=>{
        const advanced = advancedLoads.get(model.id);
        const saved = operation?.id===model.id ? operation.saved : temporary?.id===model.id ? temporary.saved :
          advanced ? profileManagement.describe(savedConfig,model.id).settings.contextTokens ?? 0 : undefined;
        const metadata = {...(profileMetadata ? profileMetadata(worker,model,saved) : {}),
          ...(savedConfig && labels(savedConfig,model.id))};
        const runtimeSettings = runtimeProfiles?.get(model.id.toLowerCase());
        if (model.nmsRuntime === "strata") {
          metadata.nmsRuntime = "strata";
          const exactTokenPreflight = model.status?.value === 'loaded' &&
            strata.lookup(worker,model.id)?.exactTokenPreflight === true;
          metadata.nmsOperations={...strataOperations,exactTokenPreflight,reasoningVerification:typeof strata.verifyReasoning==='function'};
          // llama.cpp probes and cache records do not describe the Strata engine.
          for (const key of ['capabilities','generationDefaults','nmsReasoningSource','contextOptions','limits']) delete metadata[key];
          const reasoning = strata.reasoningFor?.(worker,model.id);
          if (reasoning) {
            metadata.capabilities = {reasoning};
            metadata.nmsReasoningSource = 'runtime_probe';
          }
          const context = strata.settingsFor(worker,model.id)?.settings?.context;
          if (context > 0) metadata.limits = {configuredContextTokens:context};
        }
        if (runtimeSettings && model.nmsRuntime !== "strata") {
          metadata.runtimeSettings = runtimeProfile.settingsForApi(runtimeSettings,worker.runtimeOptions,model.status?.value === 'loaded');
          const assigned=Number(runtimeSettings.get('# nms-gpu-slot'));
          if (assigned) {
            metadata.nmsConfiguredGpuSlot=assigned;
            if (worker.mode==='separate' && !workerSlots.includes(assigned)) metadata.nmsGpuAssignmentMissing=true;
          }
        }
        if (worker.devices?.length>1) metadata.nmsGpuDevices=worker.devices;
        const responsesEfforts = responsesReasoningOptions(metadata);
        if (responsesEfforts.length) {
          metadata.capabilities = {...metadata.capabilities,reasoning:{...metadata.capabilities.reasoning,responsesEfforts}};
        }
        Object.assign(metadata,modelDisplayFields(metadata.displayName ?? model.displayName,model.id,metadata.quantization ?? model.quantization));
        if (savedConfig) {
          const value=profileManagement.reasoningDefault(savedConfig,model.id);
          if (metadata.capabilities?.reasoning?.options?.includes(value)) {
            metadata.generationDefaults={...metadata.generationDefaults,reasoning:value};
          }
        }
        const modelKey = profileMetadata?.modelKey?.(worker,model.id);
        if (modelKey && metadata.contextOptions) {
          if (!groups.has(modelKey)) groups.set(modelKey,[]);
          groups.get(modelKey).push({id:model.id,contextTokens:metadata.contextOptions.configuredTokens});
        }
        return {model,worker,enabled,metadata,modelKey,temporary,advanced,memory:placement[i]};
      });
    });
    const data = await Promise.all(rows.map(async ({model,worker,enabled,metadata,modelKey,temporary,advanced,memory})=>{
      if (metadata.contextOptions) {
        const profiles = (groups.get(modelKey) ?? []).filter(other=>other.id!==model.id);
        if (profiles.length) metadata.contextProfiles = profiles;
        if (model.status?.value==='loaded' && contextConfiguration && !contextOperations.has(worker.slot)) {
          const route = '/props?model='+encodeURIComponent(model.id)+'&autoload=false';
          const props = await fetchJson(worker.port,route,headers()).catch(()=>null);
          const active = props?.default_generation_settings?.n_ctx;
          if (Number.isSafeInteger(active) && active > 0) metadata.limits = {...metadata.limits,activeContextTokens:active};
        }
        if ((temporary?.id===model.id || advanced) && ['loaded','sleeping'].includes(model.status?.value)) {
          metadata.contextOptions.temporary = true;
        }
      }
      metadata.nmsGpuSlot=worker.slot;
      if (memory?.id===model.id) metadata.nmsLoadedMemory=memory.report;
      if (local && model.nmsRuntime === 'strata' && model.status?.value === 'loaded') {
        const instance = strata.lookup(worker,model.id);
        if (Number.isSafeInteger(instance?.child?.pid) && instance.child.pid > 0) metadata.nmsStrataControlPid = instance.child.pid;
        const sample = instance && await sampleStrata(instance, 4000);
        if (sample?.placement) metadata.nmsStrataPlacement = sample.placement;
        if (sample?.usageTotals) metadata.nmsUsage = sample.usageTotals;
      } else if (local && ['loaded','sleeping'].includes(model.status?.value)) {
        const session = modelSessions.get(worker)?.get(model.id);
        if (session) metadata.nmsUsage = session.totals;
      }
      if (enabled && model.nmsRuntime !== "strata") metadata.nmsPromptCacheEnabled=enabled.has(model.id.toLowerCase());
      return local ? {...model,...metadata} : networkModel(model,metadata);
    }));
    return data;
  }

  const routeRequest = (req,res) => {
    let url;
    try { url=new URL(req.url || '/', 'http://127.0.0.1'); }
    catch { beginTrace(req,res,emit);req.resume();return sendJson(res,400,{error:{code:'invalid_request_path',message:'Ungültiger Anfragepfad.'}}); }
    normalizeWorkerRead(req,url);
    const trace = beginTrace(req,res,emit);
    (async () => {
      if (retiredManagementPath(url.pathname)) return sendMissingRoute(req,res);
      const requestKeys = keys();
      const localCatalogue=privateCatalogueRequests.has(req);
      const anthropic = [anthropicMessagesPath, '/v1/messages/count_tokens'].includes(url.pathname);
      if (!localCatalogue && !isAllowed(req, requestKeys, anthropic)) {
        req.resume();
        return sendJson(res,401,{error:{code:'invalid_api_key',message:'Ein gültiger API-Schlüssel ist erforderlich.'}});
      }
      if (!passiveDuringMaintenance(req,url) && !maintenance.admit(req,res)) return;
      const canonical=versionedRoute(url.pathname);
      let pathModel;
      if (canonical) {
        if (!canonical.allow.split(', ').includes(req.method)) {
          req.resume();
          res.setHeader('Allow',canonical.allow);
          return sendJson(res,405,{error:{code:'method_not_allowed',message:'Diese HTTP-Methode ist hier nicht verfügbar.'}});
        }
        if (canonical.id!==undefined) {
          pathModel=modelPathIdentity(canonical.id);
          if (url.searchParams.getAll('model').some(value=>value!==pathModel)) {
            req.resume();
            return sendJson(res,400,{error:{code:'invalid_model_request',message:'Die Modell-ID muss zur Modell-ID im Pfad passen.'}});
          }
          url.searchParams.set('model',pathModel);
        }
        url.pathname=canonical.path;
        req.url=url.pathname+url.search;
      }
      const readModelRequest=limit=>scopedModelRequest(req,pathModel,limit);
      const isStrataRoute = id => {
        const route = routes.get(id);
        return route && strata?.settingsFor(route.worker,route.id);
      };
      const strataProfile = pathModel && isStrataRoute(pathModel);
      if (strataProfile && [preflightPath, contextPath, cachePath, managePath, duplicatePath].includes(url.pathname)) {
        throw new RoutedRequestError(501,'strata_profile_operation_unavailable','Diese Profiloperation ist mit Strata noch nicht verfügbar.');
      }
      if (url.pathname === tokenPreflightPath && req.method !== 'POST') {
        req.resume();
        res.setHeader('Allow','POST');
        return sendJson(res,405,{error:{code:'method_not_allowed',message:'Für die Tokenprüfung bitte POST verwenden.'}});
      }
      if (url.pathname === '/nms/prompt-cache' || url.pathname === activityPath) { req.resume(); return sendJson(res,404,{}); }
      const requestPath = decodeURIComponent((req.url || '/').split('?',1)[0]).replace(/\/+/g,'/');
      if (requestPath === localProfilePath || requestPath === localCataloguePath && !localCatalogue) {
        req.resume(); return sendJson(res,404,{});
      }
      if (promptCache && req.method === 'POST' && /^\/slots\//.test(requestPath) &&
          workers.some(worker=>promptCache.enabledFor(worker))) {
        req.resume();
        return sendJson(res,403,{error:{code:'prompt_cache_managed',message:'Cache-Dateien werden von Nemory Model Server verwaltet.'}});
      }
      if (profileManagement && url.pathname === cachePath && promptCache) return await remoteCache(req,res,url,trace);
      if ((strataProfile || profileManagement || canVerifyReasoning) && url.pathname === loadStatusPath && req.method==='GET') {
        const route=selectProfile(url.searchParams.get('model'));
        const model=(await list(route.worker)).data.find(model=>model.id===route.id);
        const phase=loadProgress.get(route.id);
        const verification=strataProfile ? (strata.reasoningFor?.(route.worker,route.id)
          ? {state:'complete',verified:true,reused:true} : strata.lookup(route.worker,route.id)?.reasoningVerification ??
            (strata.verifyReasoning ? undefined : strataReasoningUnavailable))
          : canVerifyReasoning ? reasoningStatus(route.worker,route.id) : undefined;
        res.setHeader('Cache-Control','no-store');
        return sendJson(res,200,{model:route.id,gpuSlot:route.worker.slot,state:model?.status?.value ?? 'unknown',
          ...(phase && (phase!=='loaded' || model?.status?.value==='loaded') && {phase}),
          ...(verification && {reasoningVerification:verification})});
      }
      if (profileManagement && url.pathname===managePath && req.method==='GET') {
        requireAdvanced(req);
        await profileMutation?.settled;
        requireAdvanced(req);
        const route=selectProfile(url.searchParams.get('model'));
        return sendJson(res,200,{...profileManagement.describe(profileManagement.read(),route.id,profileLimit(route),reasoningCapability(route)?.options),
          ...(advancedLoads.has(route.id) && {temporaryOverrides:advancedLoads.get(route.id).overrides})});
      }
      if (profileManagement && (url.pathname===managePath || url.pathname===duplicatePath || url.pathname===preflightPath)) {
        const operation=url.pathname===managePath?'edit':url.pathname===duplicatePath?'duplicate':'preflight';
        if (req.method!==(operation==='edit'?'PATCH':'POST')) { req.resume(); return sendJson(res,405,{}); }
        requireAdvanced(req);
        const {payload}=await readModelRequest(8192);
        return await runAdvanced(req,res,trace,payload,operation);
      }
      if (url.pathname === contextPath) {
        if (req.method !== 'PATCH') { req.resume(); return sendJson(res,405,{}); }
        const {payload} = await readModelRequest(8192);
        return await contextChangeResponse(req,res,trace,payload,true);
      }
      if (req.method === 'GET') {
        if (url.pathname === '/v1/models' || localCatalogue) {
          if (url.searchParams.get('reload') === '1' && !controlRequests.has(req)) {
            return sendJson(res,403,{error:{code:'catalogue_reload_local_only',message:'Profile können nur lokal in der Windows-App neu eingelesen werden.'}});
          }
          if (!canonical?.detail && url.searchParams.get('reload') === '1' && reload && !reloadInFlight) {
            reloadInFlight=onWorkers(workers,()=>exclusive(async ()=>{
              for (const entry of [...advancedLoads.values()]) await restoreAdvanced(entry,()=>false);
              if (temporaryContexts.size && activeRequests.size) throw new MemoryAdmissionError('model_switch_busy','Ein temporäres Profil wird gerade verwendet.');
              for (const worker of workers) await restoreTemporary(worker,()=>false);
              await reload(updateRoutes);
              temporaryContexts.clear();
            })).finally(()=>{reloadInFlight=undefined});
          }
          if (reloadInFlight) await reloadInFlight;
          await profileMutation?.settled;
          const results = await Promise.all(workers.map(list));
          const data=await catalogue(results,localCatalogue);
          return localCatalogue ? sendJson(res,200,{object:'list',data}) : sendNetworkCatalogue(res,data,canonical?.detail?pathModel:undefined);
        }
        if (url.pathname === '/health') {
          if (!workers.every(workerAvailable)) throw Error('GPU-Instanz ist beendet.');
          await Promise.all(workers.map(worker=>fetchJson(worker.port,'/health',headers())));
          return sendJson(res,200,{status:'ok'});
        }
        if (url.pathname === '/server-info.json') return sendJson(res,200,serverInfo({
          ...info,
          api_key_required:requestKeys.length > 0,
          capabilities:{...info.capabilities,promptCache:promptCache ? {sessionHeader:cacheSessionHeader,scope:'chat'} : null,
            tokenPreflight:{path:profilePath+'/token-preflight',requiresLoadedModel:true},
            ...(contextConfiguration && {contextManagement:{
              savePath:profilePath+'/context',loadPath:profilePath+'/load',requiresHttps:true,authorized:hasContextPermission(req),
            }}),
            ...(profileManagement && {profileManagement:{
              authorized:advancedAllowed(req),requiresHttps:true,settingsPath:profilePath,duplicatePath:profilePath+'/duplicate',
              preflightPath:profilePath+'/load-preflight',loadPath:profilePath+'/load',unloadPath:profilePath+'/unload',loadStatusPath:profilePath+'/load-status',
              ...(promptCache && {cachePath:'/v1/cache',profileCachePath:profilePath+'/cache',cacheSessionHeader}),
            }}),
            ...(canVerifyReasoning && {reasoningVerification:{loadOption:'verifyReasoning',loadPath:profilePath+'/load',
              loadStatusPath:profilePath+'/load-status',statusField:'reasoningVerification'}}),
          },
        }));
      }

      let selected=url.searchParams.get('model');
      let bytes, payload;
      const explicitLoad=req.method==='POST' && url.pathname==='/models/load';
      if (req.method === 'POST') {
        const input=await readModelRequest();
        bytes=input.bytes;
        payload=input.payload;
        selected=input.model || selected;
        if (explicitLoad && isStrataRoute(selected) &&
            (Object.hasOwn(payload ?? {},'overrides') || Object.hasOwn(payload ?? {},'contextTokens'))) {
          throw new RoutedRequestError(501,'strata_profile_operation_unavailable','Diese Profiloperation ist mit Strata noch nicht verfügbar.');
        }
        if (explicitLoad && Object.hasOwn(payload ?? {},'verifyReasoning')) {
          if (typeof payload.verifyReasoning!=='boolean') {
            throw new RoutedRequestError(400,'invalid_model_request','verifyReasoning muss true oder false sein.');
          }
          if (payload.verifyReasoning && (Object.hasOwn(payload,'overrides') || Object.hasOwn(payload,'contextTokens'))) {
            throw new RoutedRequestError(400,'invalid_model_request','Die Reasoning-Prüfung benötigt die gespeicherten Profileinstellungen.');
          }
          if (payload.verifyReasoning && !canVerifyReasoning && !isStrataRoute(selected)) {
            throw new RoutedRequestError(501,'reasoning_verification_unavailable',reasoningErrors.unavailable);
          }
        }
        if (url.pathname==='/models/load' && input.payload && Object.hasOwn(input.payload,'overrides')) {
          if (!profileManagement) throw new ProfileError(404,'profile_management_unavailable','Die erweiterte Profilverwaltung ist hier nicht verfügbar.');
          if (Object.hasOwn(input.payload,'contextTokens')) throw new ProfileError(400,'profile_setting_invalid','Kontextgröße bitte nur einmal angeben.',{field:'contextTokens'});
          return await runAdvanced(req,res,trace,input.payload,'temporary');
        }
        if (url.pathname === '/models/load' && input.payload && Object.hasOwn(input.payload,'contextTokens')) {
          return await contextChangeResponse(req,res,trace,input.payload,false);
        }
      }
      if (res.destroyed) return;
      if (reloadInFlight) await reloadInFlight;
      const route = selected ? routes.get(selected) : null;
      if (selected && !route) {
        if (trace) delete trace.model;
        throw new RoutedRequestError(404, 'model_not_found', 'Die angefragte Modell-ID wurde nicht gefunden.');
      }
      const usesModel = req.method === 'POST' || ['/props','/slots','/metrics'].includes(url.pathname);
      if (usesModel && !route && workers.length > 1 && (req.method === 'POST' || url.pathname !== '/props'))
        throw new RoutedRequestError(400, 'model_required', 'Bitte eine Modell-ID für den GPU-Betrieb angeben.');
      let worker=route?.worker ?? workers[0];
      markWorker(trace,worker);
      if (!workerAvailable(worker)) throw Error('GPU-Instanz ist beendet.');
      const responsesEffortRequested = req.method === 'POST' &&
        (responsesEndpoints.has(url.pathname) || (responsesTokenPaths.has(url.pathname) && isLlamaWorker(worker))) &&
        payload?.reasoning?.effort != null;
      if (responsesEffortRequested && !route) {
        throw new RoutedRequestError(400,'model_required','Für reasoning.effort muss eine Modell-ID angegeben werden.');
      }
      const prepareResponsesBody = () => {
        if (!responsesEffortRequested) return bytes;
        const isStrata = strata?.settingsFor(worker,route.id);
        const metadata = isStrata
          ? {nmsReasoningSource:'runtime_probe',capabilities:{reasoning:strata.reasoningFor?.(worker,route.id)}}
          : profileMetadata?.(worker,{id:route.id});
        const effective=translateResponsesEffort(payload,metadata,!!isStrata);
        if (effective===payload) return bytes;
        payload=effective;
        return Buffer.from(JSON.stringify(effective));
      };
      if (req.method==='GET' && url.searchParams.get('autoload')==='false' && ['/props','/slots'].includes(url.pathname)) {
        if (route && strata?.settingsFor(worker,route.id) && !strata.lookup(worker,route.id)) {
          throw new RoutedRequestError(409,'model_not_loaded','Das Strata-Modell ist nicht geladen.');
        }
        // Status polling can run alongside verification without claiming the worker or waking the model.
        return proxyRequest(worker,req,res,bytes,url.pathname,route?.id);
      }
      if (req.method === 'POST' && tokenReadPaths.has(url.pathname)) {
        return await onWorker(worker,async () => {
          if (res.destroyed) return;
          if (route && routes.get(selected)?.worker !== worker) throw profileBusy();
          const models = (await list(worker)).data;
          const loaded = models.filter(model => model.status?.value === 'loaded');
          const id = route?.id ?? (url.pathname !== tokenPreflightPath && loaded.length === 1 ? loaded[0].id : undefined);
          if (!id) throw new RoutedRequestError(400,'model_required','Bitte eine Modell-ID für die Tokenprüfung angeben.');
          if (state(models,id) !== 'loaded') {
            throw new RoutedRequestError(409,'model_not_loaded','Für die Tokenprüfung muss das Modell bereits geladen sein.');
          }
          if (res.destroyed) return;
          const isStrata = strata?.settingsFor(worker,id);
          const instance = isStrata && strata.lookup(worker,id);
          if (isStrata && url.pathname !== '/v1/messages/count_tokens' &&
              (url.pathname !== tokenPreflightPath || instance?.exactTokenPreflight !== true)) {
            throw new RoutedRequestError(501,'strata_endpoint_unavailable','Diese API-Funktion ist für Strata in NMS noch nicht verfügbar.');
          }
          trace.model = id;
          if (url.pathname === tokenPreflightPath) {
            const effective=applyReasoningDefault(worker,id,payload);
            return sendJson(res,200,await tokenPreflight(worker,id,effective,trace,instance));
          }
          url.searchParams.set('model',id);
          url.searchParams.set('autoload','false');
          req.url = url.pathname + url.search;
          const forwardedBody=prepareResponsesBody();
          const toolAdapter=await namespaceAdapterFor(worker,id,req,url.pathname,payload,true);
          if (res.destroyed) return;
          // Keep the worker locked through the read without counting it as an active chat.
          return await new Promise(resolve => {
            const release = () => {
              res.off('finish',release);
              res.off('close',release);
              resolve();
            };
            res.once('finish',release);
            res.once('close',release);
            proxyRequest(worker,req,res,forwardedBody,url.pathname,id,payload,toolAdapter);
          });
        });
      }
      const modelPost = req.method === 'POST' && !['/models/unload','/props'].includes(url.pathname);
      const canLoad = modelPost || (req.method === 'GET' && url.searchParams.has('model') && url.searchParams.get('autoload') !== 'false');
      const wantsStrata = route && strata?.settingsFor(worker,route.id);
      if (wantsStrata && url.pathname === '/metrics' && !controlRequests.has(req)) {
        return sendMissingRoute(req,res);
      }
      if (wantsStrata && url.pathname === '/models/unload' && !strata.lookup(worker,route.id)) {
        return sendJson(res,200,{success:true});
      }
      if (wantsStrata && !['/models/load','/models/unload','/props','/slots','/metrics',
        '/v1/messages/count_tokens',tokenPreflightPath,...strataGenerationPaths].includes(url.pathname)) {
        throw new RoutedRequestError(501,'strata_endpoint_unavailable','Diese API-Funktion ist für Strata in NMS noch nicht verfügbar.');
      }
      if (!route && strata && modelPost && (strata.lookup(worker) ||
          [...routes.values()].some(entry=>entry.worker===worker && strata.settingsFor(worker,entry.id)))) {
        throw new RoutedRequestError(400,'model_required','Bitte die API-Modell-ID des Strata-Profils angeben.');
      }
      let cachesEnabled = !wantsStrata && promptCache && route && promptCache.enabledFor(worker);
      if (explicitLoad && payload?.verifyReasoning && route) {
        const existing=reasoningQueue.get(worker.slot);
        const status=existing?.id===route.id && reasoningStatus(worker,route.id);
        const check=reasoningChecks.get(worker.slot);
        if (status?.state==='checking' && check && !check.signal.aborted) {
          trace.model=route.id;
          return sendJson(res,200,{success:true,reasoningVerification:status});
        }
      }
      if ((wantsStrata || strata?.lookup(worker) || sharedProfiles || cachesEnabled || contextConfiguration || profileManagement || canVerifyReasoning) && route) {
        const canceled = () => res.destroyed;
        const locked = advancedIn(worker.slot) ? workers : [worker];
        const queuedAt = performance.now();
        markTime(trace,'workerQueuedAtMs');
        return await onWorkers(locked,async () => {
          if (canceled()) return;
          if (diagnosticRoutes.has(trace.endpoint)) trace.workerWaitMs = Math.round(performance.now()-queuedAt);
          if (routes.get(selected)?.worker!==worker) throw profileBusy();
          const forwardedBody = prepareResponsesBody();
          const explicitUnload = req.method==='POST' && url.pathname==='/models/unload';
          const extended=advancedIn(worker.slot);
          if (extended && (explicitLoad || (explicitUnload && route.id===extended.model) ||
              (canLoad && (await list(worker)).data.every(model=>model.id!==route.id || !['loaded','sleeping'].includes(model.status?.value))))) {
            if (locked.length!==workers.length) throw profileBusy();
            if (!await exclusive(()=>restoreAdvanced(extended,canceled))) return;
            if (explicitUnload) { sendJson(res,200,{success:true}); return; }
            worker=selectProfile(selected).worker;
            markWorker(trace,worker);
            cachesEnabled=promptCache && promptCache.enabledFor(worker);
          }
          if (explicitLoad) {
            if (temporaryContexts.has(worker.slot) && !await exclusive(()=>restoreTemporary(worker,canceled))) return;
            if (await trackedLoad(worker,route.id,canceled)) {
              let verification;
              if (payload?.verifyReasoning) {
                if (!wantsStrata) verification=queueReasoning(worker,route.id,trace.requestId);
                else if (!strata.verifyReasoning) verification=strataReasoningUnavailable;
                else {
                  const instance=strata.lookup(worker,route.id);
                  const verified=await strata.verifyReasoning(worker,route.id,canceled);
                  verification=verified ? {state:'complete',verified:true}
                    : {state:'complete',outcome:'inconclusive',verified:false};
                  if (instance) instance.reasoningVerification=verification;
                }
              }
              sendJson(res,200,{success:true,...(verification && {reasoningVerification:verification})});
            }
            return;
          }
          if (req.method === 'POST' && url.pathname === '/models/unload') {
            if (temporaryContexts.get(worker.slot)?.id===route.id) {
              if (await exclusive(()=>restoreTemporary(worker,canceled))) sendJson(res,200,{success:true});
              return;
            }
            const model = (await list(worker)).data.find(model => model.id === route.id);
            if (['loaded','sleeping'].includes(model?.status?.value)) {
              if (await exclusive(() => unloadIdle(worker,model,canceled))) {
                loadProgress.delete(route.id);
                sendJson(res,200,{success:true});
              }
              return;
            }
          }
          if (canLoad) {
            const allowAutoload = url.searchParams.get('autoload') !== 'false';
            const current = state((await list(worker)).data,route.id);
            const needsLoad = current === 'sleeping' ? modelPost : current !== 'loaded' && allowAutoload;
            const temporary = temporaryContexts.get(worker.slot);
            if (needsLoad) {
              const started = performance.now();
              markTime(trace,'modelLoadStartedAtMs');
              try {
                if (temporary && (temporary.id!==route.id || current==='unloaded') &&
                    !await exclusive(()=>restoreTemporary(worker,canceled))) return;
                if (!await trackedLoad(worker,route.id,canceled)) return;
              } finally {
                if (diagnosticRoutes.has(trace.endpoint)) trace.modelLoadMs = Math.round(performance.now()-started);
              }
            }
            url.searchParams.set('autoload','false');
            req.url = url.pathname + url.search;
          }
          if (canceled()) return;
          if (cachesEnabled && modelPost) {
            if (['/v1/chat/completions','/chat/completions'].includes(url.pathname)&&promptCache.enabledFor(worker,route.id)) {
              await prepareChatCache(req,res,worker,route.id);
            } else {
              cacheOwners.delete(worker.slot);
            }
          }
          if (canceled()) return;
          const toolAdapter=await namespaceAdapterFor(worker,route.id,req,url.pathname,payload);
          if (canceled()) return;
          // Claim the request before allowing another request on this worker to switch models.
          holdRequest(worker,res);
          if (wantsStrata && !strata.lookup(worker,route.id)) {
            throw new RoutedRequestError(409,'model_not_loaded','Das Strata-Modell ist nicht geladen.');
          }
          proxyRequest(worker,req,res,forwardedBody,url.pathname,route.id,payload,toolAdapter);
        });
      } else if (!route && workers.length===1 && modelPost && inferenceEndpoints.has(url.pathname) &&
          (profileManagement || contextConfiguration || canVerifyReasoning)) {
        // A request without an explicit model can still use the current worker.
        return await onWorker(worker,async()=>{
          if (res.destroyed) return;
          const toolAdapter=await namespaceAdapterFor(worker,undefined,req,url.pathname,payload);
          if (res.destroyed) return;
          holdRequest(worker,res);
          proxyRequest(worker,req,res,bytes,url.pathname,undefined,payload,toolAdapter);
        });
      }
      const forwardedBody = prepareResponsesBody();
      if (canLoad && budget) {
        const rules = budget(worker);
        if (rules.size) {
          const models = (await list(worker)).data;
          if (!route && models.length > 1) throw new RoutedRequestError(400,'model_required_for_memory_check','Bitte eine Modell-ID für die RAM-Prüfung angeben.');
          const id = route?.id ?? models[0]?.id;
          const profile=id && rules.get(id.toLowerCase());
          const current=models.find(model=>model.id===id);
          if (profile && !['loaded','loading'].includes(current?.status?.value)) await checkOnce(id,profile,worker);
        }
      }
      if (!res.destroyed) {
        const toolAdapter=await namespaceAdapterFor(worker,route?.id,req,url.pathname,payload);
        if (!res.destroyed) proxyRequest(worker,req,res,forwardedBody,url.pathname,route?.id,payload,toolAdapter);
      }
    })().catch(error => {
      if (error instanceof RoutedRequestError || error instanceof ContextError || error instanceof ProfileError ||
          error instanceof ResponsesToolError) return sendJson(res,error.status,{error:{code:error.code,message:error.message,details:error.details}});
      if (error instanceof MemoryAdmissionError) return sendJson(res,503,{
        error:{type:'memory_admission',code:error.code,message:error.message,details:error.details}
      });
      sendJson(res,503,{error:{code:'gpu_backend_unavailable',message:'Eine Modellserver-Instanz ist nicht erreichbar.'}});
    });
  };
  routeRequest.loadStartupProfiles = async () => {
    for (const worker of workers) {
      if (maintenance.pending || !worker.startupProfile) continue;
      try {
        await onWorker(worker, () => trackedLoad(worker, worker.startupProfile));
      }
      catch (error) { console.error('Startprofil für GPU ' + worker.slot + ' übersprungen: ' + error.message); }
    }
  };
  routeRequest.drainGpu = maintenance.handle;
  routeRequest.stopReasoningChecks = () => {
    for (const timer of reasoningTimers.values()) clearTimeout(timer);
    reasoningTimers.clear();
    for (const job of reasoningQueue.values()) finishReasoning(job,'unavailable');
    for (const controller of reasoningChecks.values()) controller.abort({stopping:true});
  };
  routeRequest.modelActivity = (req,res) => {
    beginTrace(req,res,emit,true);
    res.setHeader('Cache-Control','no-store');
    // Keep short requests visible until the desktop can sample the indicator.
    const phases = [...loadProgress.values()];
    sendJson(res,200,{working:inferenceRequests > 0 || performance.now() - lastInferenceEnd < 900,
      ...(req.headers['x-nms-activity-rates'] === '1' && {
        rates:generationRates(),
        ...(unloadingWorkers.size || phases.includes('unloading') ? {phase:'unloading'} :
          phases.some(phase=>['queued','checking','loading'].includes(phase)) ? {phase:'loading'} : {}),
      })});
  };
  routeRequest.promptCacheAdmin = (req,res) => {
    beginTrace(req,res,emit);
    (async () => {
      if (!isAllowed(req,keys())) { req.resume(); return sendJson(res,401,{}); }
      const {bytes} = await bufferModelRequest(req);
      if (bytes.length > 8192) return sendJson(res,400,{});
      const action = JSON.parse(bytes);
      if (!['status','clear','limit'].includes(action.action)) return sendJson(res,400,{});
      if (maintenance.pending && action.action!=='status') return sendJson(res,503,{error:{code:'gpu_mode_switching'}});
      const result = await exclusive(() => promptCache.admin(action));
      sendJson(res,200,result);
    })().catch(()=>sendJson(res,400,{error:'Prompt-Cache konnte nicht verwaltet werden.'}));
  };
  if (localProfileRoot && reload) routeRequest.localProfiles = (req,res) => {
    beginTrace(req,res,emit);
    if (maintenance.pending) { req.resume(); return sendJson(res,503,{error:{code:'gpu_mode_switching'}}); }
    (async () => {
      const {payload} = await bufferModelRequest(req,8*1024*1024);
      await profileMutation?.settled;
      if (maintenance.pending) return sendJson(res,503,{error:{code:'gpu_mode_switching'}});
      const task = applyLocalProfiles(payload,()=>res.destroyed);
      profileMutation = {source:task,settled:task.catch(()=>{})};
      try {
        const result = await task;
        if (result) sendJson(res,200,result);
      } finally {
        if (profileMutation?.source === task) profileMutation = undefined;
      }
    })().catch(error => {
      if (error instanceof ProfileError || error instanceof RoutedRequestError || error instanceof MemoryAdmissionError) {
        return sendJson(res,error.status ?? 503,{error:{code:error.code,message:error.message}});
      }
      sendJson(res,503,{error:{code:'profile_apply_failed',message:'Die lokale Modelländerung konnte nicht übernommen werden.'}});
    });
  };
  return routeRequest;
}

async function startGateway(config, securityDir, customGuard, {legacyControl=false}={}) {
  validate(config);
  const options={key:fs.readFileSync(path.join(securityDir,'server-key.pem')),cert:fs.readFileSync(path.join(securityDir,'server-cert.pem')),minVersion:'TLSv1.2'};
  const cert=new X509Certificate(options.cert);
  if(config.localEnabled && !cert.checkIP('127.0.0.1')) throw new Error('Das HTTPS-Zertifikat gilt nicht für 127.0.0.1.');
  if(config.lanEnabled && !cert.checkIP(config.lanAddress)) throw new Error('Das HTTPS-Zertifikat gilt nicht für die gewählte Netzwerkadresse.');
  const hosts=[];if(config.localEnabled) hosts.push('127.0.0.1'); if(config.lanEnabled && !hosts.includes(config.lanAddress))hosts.push(config.lanAddress);
  const servers=[];
  const root=path.dirname(securityDir);
  const keys=()=>routerKeys(path.join(root,'config'),securityDir);
  let legacyInfo;
  if (!customGuard) {
    try { legacyInfo = JSON.parse(fs.readFileSync(path.join(root,'public/server-info.json'),'utf8')); } catch {}
  }
  const legacyWorker = {presetPath:path.join(root,'config/models.ini'),backend:'cuda',build:legacyInfo?.build};
  const proxy=withMemoryAdmission(handler(config.internalPort,emitApi,legacyWorker,createProfileMetadata(root)),{
    root, keys, models:auth=>routerModels(config.internalPort,auth),
  });
  const legacyMaintenance=legacyControl && !customGuard ? maintenanceGate(()=>false,emitApi) : null;
  const guard=customGuard || ((req,res)=>{
    let url;
    try { url=new URL(req.url || '/','http://127.0.0.1'); }
    catch { beginTrace(req,res);req.resume();return sendJson(res,400,{error:{code:'invalid_request_path',message:'Ungültiger Anfragepfad.'}}); }
    normalizeWorkerRead(req,url);
    if (retiredManagementPath(url.pathname)) { beginTrace(req,res);return sendMissingRoute(req,res); }
    if (req.method==='GET' && url.pathname==='/v1/models' && url.searchParams.get('reload')==='1') {
      beginTrace(req,res);req.resume();
      return sendJson(res,403,{error:{code:'catalogue_reload_local_only',message:'Profile können nur lokal in der Windows-App neu eingelesen werden.'}});
    }
    if (req.method === 'GET' && url.pathname==='/v1/server') {
      beginTrace(req,res);
      req.resume();
      try {
        const requestKeys=keys();
        if (!isAllowed(req,requestKeys)) return sendJson(res,401,{error:{message:'Ein gültiger API-Schlüssel ist erforderlich.'}});
        return sendJson(res,200,serverInfo({name:'Nemory Model Server',...legacyInfo,api_key_required:requestKeys.length>0}));
      } catch {
        return sendJson(res,503,{error:{message:'Die Serverinformationen sind nicht erreichbar.'}});
      }
    }
    if (legacyMaintenance && !passiveDuringMaintenance(req,url)) {
      try {
        if (isAllowed(req,keys()) && !legacyMaintenance.admit(req,res)) return;
      } catch {
        beginTrace(req,res);req.resume();
        return sendJson(res,503,{error:{code:'gateway_config_unavailable',message:'Die Zugangskonfiguration ist nicht verfügbar.'}});
      }
    }
    const canonical=versionedRoute(url.pathname);
    if (canonical?.path==='/models/load' || canonical?.path==='/models/unload') {
      beginTrace(req,res);
      (async ()=>{
        if (req.method!=='POST') {
          req.resume();res.setHeader('Allow','POST');
          return sendJson(res,405,{error:{code:'method_not_allowed',message:'Diese HTTP-Methode ist hier nicht verfügbar.'}});
        }
        if (!isAllowed(req,keys())) {
          req.resume();return sendJson(res,401,{error:{code:'invalid_api_key',message:'Ein gültiger API-Schlüssel ist erforderlich.'}});
        }
        const id=modelPathIdentity(canonical.id);
        if (url.searchParams.getAll('model').some(value=>value!==id)) {
          req.resume();return sendJson(res,400,{error:{code:'invalid_model_request',message:'Die Modell-ID muss zur Modell-ID im Pfad passen.'}});
        }
        const input=await scopedModelRequest(req,id,8192);
        if (input.payload.verifyReasoning!==undefined && typeof input.payload.verifyReasoning!=='boolean') {
          return sendJson(res,400,{error:{code:'invalid_model_request',message:'verifyReasoning muss true oder false sein.'}});
        }
        if (input.payload.verifyReasoning) {
          return sendJson(res,501,{error:{code:'reasoning_verification_unavailable',message:'Für dieses Profil ist keine Reasoning-Prüfung verfügbar.'}});
        }
        if (Object.hasOwn(input.payload,'contextTokens') || Object.hasOwn(input.payload,'overrides')) {
          return sendJson(res,404,{error:{code:'profile_management_unavailable',message:'Die Profilverwaltung ist hier nicht verfügbar.'}});
        }
        req.url=canonical.path;
        req.headers['content-type']='application/json';
        return proxy(req,res,input.bytes);
      })().catch(error=>sendJson(res,error.status??503,{error:{code:error.code??'gpu_backend_unavailable',
        message:error.status?error.message:'Die Modellserver-Instanz ist nicht erreichbar.'}}));
      return;
    }
    return proxy(req,res);
  });
  try {
    let profileKey;
    if (customGuard) {
      profileKey = randomBytes(32).toString('hex');
      const control = http.createServer((req,res)=>{
        controlRequests.add(req);
        if (req.method==='GET' && req.url===localCataloguePath) {
          if (isAllowed(req,[profileKey])) {
            privateCatalogueRequests.add(req);
            return guard(req,res);
          }
          beginTrace(req,res);req.resume();
          return sendJson(res,401,{error:{code:'invalid_api_key',message:'Der lokale Modellkatalog ist nicht autorisiert.'}});
        }
        if (req.method === 'GET' && req.url === activityPath && guard.modelActivity) return guard.modelActivity(req,res);
        if (req.method === 'POST' && req.url === '/nms/prompt-cache' && guard.promptCacheAdmin) return guard.promptCacheAdmin(req,res);
        if (req.method === 'POST' && req.url === localProfilePath && profileKey) {
          if (isAllowed(req,[profileKey])) return guard.localProfiles(req,res);
          req.resume();
          return sendJson(res,401,{error:{code:'invalid_api_key',message:'Lokale Profiländerung ist nicht autorisiert.'}});
        }
        if (['POST','DELETE'].includes(req.method) && req.url===gpuDrainPath && guard.drainGpu) {
          if (isAllowed(req,[profileKey])) { req.resume(); return void guard.drainGpu(req,res); }
          beginTrace(req,res);req.resume();
          return sendJson(res,401,{error:{code:'invalid_api_key'}});
        }
        return guard(req,res);
      });
      control.requestTimeout=0;
      control.on('clientError',rejectMalformedHttp);
      servers.push(control);
      await new Promise((resolve,reject)=>{control.once('error',reject);control.listen(config.internalPort,'127.0.0.1',()=>{control.removeListener('error',reject);resolve();});});
    }
    for (const host of hosts) for(const protocol of ['http','https']) {
      const server=protocol==='http'?http.createServer(guard):https.createServer(options,guard);
      server.requestTimeout=0;server.headersTimeout=60000;
      server.on('clientError',rejectMalformedHttp);
      servers.push(server);
      const port=protocol==='http'?config.httpPort:config.httpsPort;
      await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(port,host,()=>{server.removeListener('error',reject);resolve();});});
      console.log(`${protocol.toUpperCase()} bereit auf ${host}:${port}`);
    }
    if (legacyMaintenance) {
      const token=randomBytes(32).toString('hex');
      const control=http.createServer((req,res)=>{
        req.resume();
        if (req.url!==gpuDrainPath || !['POST','DELETE'].includes(req.method)) return sendMissingRoute(req,res);
        if (!isAllowed(req,[token])) return sendJson(res,401,{error:{code:'invalid_api_key'}});
        void legacyMaintenance.handle(req,res);
      });
      servers.push(control);
      await new Promise((resolve,reject)=>{control.once('error',reject);control.listen(0,'127.0.0.1',()=>{control.removeListener('error',reject);resolve();});});
      replacePreset(path.join(securityDir,'legacy-gateway-control.json'),JSON.stringify({port:control.address().port,pid:process.pid,token}));
    }
    if (profileKey) replacePreset(path.join(securityDir,'local-profile-control.token'),profileKey);
  } catch(err) {await Promise.all(servers.map(s=>new Promise(r=>s.close(()=>r()))));throw err;}
  return servers;
}
if (require.main===module) {
  const configPath=process.argv[2], securityDir=process.argv[3], managed=process.argv[4]==='--gpu-supervisor';
  let logs;
  (async()=>{
    const config=JSON.parse(fs.readFileSync(configPath,'utf8'));
    const configDir=path.dirname(configPath);
    const root=path.dirname(configDir);
    if (process.argv.includes('--rotating-logs')) {
      logs = require('./log-retention.cjs').createLogWriter(root);
      global.console = new (require('node:console').Console)(logs.sink('https-out.log'), logs.sink('https-error.log'));
      setInterval(logs.clean, 5 * 60 * 1000).unref();
    }
    const headers=()=>routerHeaders(configDir,securityDir);
    const keys=()=>routerKeys(configDir,securityDir);
    const remember=makeRecorder(configDir);
    const gpu=managed ? require('./gpu-runtime.cjs') : null;
    let workers=[], servers=[], trackers=[], stopDiscovery=()=>{}, stopWatching=()=>{};
    let stopping=false, lastTrackerWarning=0, customGuard, strata;
    const stop=async()=>{
      if (stopping) return;
      stopping=true;
      customGuard?.stopReasoningChecks();
      stopWatching();
      stopDiscovery();
      trackers.forEach(stopTracker=>stopTracker());
      for (const server of servers) server.close();
      try { await strata?.stop(); }
      finally { if (gpu) await gpu.stopWorkers(workers,headers); }
      logs?.close();
      process.exit(0);
    };
    try {
      if (gpu) {
        validate(config);
        const settings=gpu.readConfig(root);
        if (!settings.workers.length) throw Error('Keine GPU für den Modellserver ausgewählt.');
        const promptCache=createPromptCache(root,{headers,fetchJson:gpu.jsonRequest,warn:message=>console.error(message)});
        workers=await gpu.startWorkers(root,config,settings,headers,keys().length>0,promptCache,logs);
        workers.forEach(worker=>{worker.root=root});
        try { upgradeReasoningProofs(root,workers); }
        catch { console.warn('Reasoning-Nachweise konnten beim Start nicht übernommen werden.'); }
        const info={name:'Nemory Model Server',product:'nemory-model-server',software:'llama.cpp llama-server',build:workers.map(w=>w.build).join(' / '),
          platform:'Windows x64',api_base:'/v1',gpuMode:settings.mode,
          gpus:workers.flatMap(({devices,slot,build})=>devices.map(device=>({...device,build,workerSlot:slot})))};
        const profileMetadata=createProfileMetadata(root);
        strata=require("./strata-runtime.cjs").createStrataRuntime(root,{request:gpu.jsonRequest,ownsListener:gpu.ownsListener});
        customGuard=await multiGpuHandler(workers,{keys,headers,info,strata,fetchJson:gpu.jsonRequest,budget:w=>readBudgets(w.presetPath),localProfileRoot:root,
          contextConfiguration:createContextConfiguration(root,profileMetadata.modelLimit),
          authorizeManagement:req=>managementPermission(root,req.headers,keys()),
          authorizeAdvanced:req=>managementPermission(root,req.headers,keys(),'advanced-profile-management'),
          profileManagement:createProfileManagement(root,workers.map(worker=>worker.slot),settings.mode==='separate'),
          sharedProfiles:workers.length>1 || settings.mode==='shared' ? worker=>readProfiles(worker.presetPath) : undefined,
          promptCache,profileMetadata,verifyReasoning:verifyIdleReasoning,reload:(update,options)=>gpu.reloadWorkers(root,workers,headers,update,promptCache,options)});
      }
      const legacyControl=!managed && path.resolve(securityDir)===path.resolve(root,'security');
      servers=await startGateway(config,securityDir,customGuard,{legacyControl});
      const trackedWorkers=managed ? workers : [{port:config.internalPort}];
      trackers=trackedWorkers.map(({port,slot,mode})=>{
        const history=mode==='shared'?'last-model-shared.json':slot?'last-model-gpu-'+slot+'.json':null;
        const rememberSlot=history ? makeRecorder(configDir,history) : null;
        return startTracker({port,headers,record:id=>{remember(id);rememberSlot?.(id)},onError:()=>{
          if(Date.now()-lastTrackerWarning>60000){lastTrackerWarning=Date.now();console.error('Modellstatus konnte nicht gespeichert werden.')}
        }});
      });
      stopDiscovery=startDiscovery(config,servers.filter(server=>[config.httpPort,config.httpsPort].includes(server.address()?.port)));
      if (gpu) {
        stopWatching=gpu.watchStop(root,stop);
        void customGuard.loadStartupProfiles();
      }
      if (!servers.length) setInterval(()=>{},3600000);
      process.on('SIGINT',stop);
      process.on('SIGTERM',stop);
    } catch(error) {
      if (gpu) await gpu.stopWorkers(workers,headers);
      for (const server of servers) server.close();
      throw error;
    }
  })().catch(e=>{console.error('Gateway-Fehler: '+e.message);logs?.close();process.exit(1);});
}
module.exports={startGateway,validate,handler,routerHeaders,discoveryArgs,withMemoryAdmission,multiGpuHandler,serverInfo};
