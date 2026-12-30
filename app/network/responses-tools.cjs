'use strict';

const {createHash}=require('node:crypto');
const list=value=>Array.isArray(value)?value:[];
const validName=value=>typeof value==='string' && /^[A-Za-z0-9_-]{1,64}$/.test(value);

class ResponsesToolError extends Error {
  constructor(message) {
    super(message);
    this.status=400;
    this.code='invalid_responses_tools';
  }
}

const hasNamespace=item=>item?.namespace!=null && item.namespace!=='';
const hasNamespaceTools=body=>list(body?.tools).some(tool=>tool?.type==='namespace') ||
  list(body?.input).some(item=>item?.type==='function_call' && hasNamespace(item));

async function probeNamespaceTools(count) {
  const tool={type:'function',name:'nms_probe',description:'Read the fixture value.',
    parameters:{type:'object',properties:{}}};
  const group={type:'namespace',name:'nms_probe_group',description:'Synthetic capability check.'};
  const base={input:'Read the fixture value.',tool_choice:'auto'};
  const grouped={...base,tools:[{...group,tools:[tool]}]};
  const extended={...base,tools:[{...group,tools:[{
    ...tool,description:tool.description+' Read only.'.repeat(48),
  }]}]};
  try {
    // The count endpoint renders the request without running the model. Use both a
    // longer schema and a namespace-specific choice to detect silently ignored tools.
    const results=await Promise.allSettled([
      count(base),count(grouped),count(extended),
      count({...grouped,tool_choice:{type:'function',namespace:group.name,name:tool.name}}),
    ]);
    if (!results.every(result=>result.status==='fulfilled' &&
        Number.isSafeInteger(result.value) && result.value>=0)) return false;
    const [bare,normal,long,selected]=results.map(result=>result.value);
    return normal>bare && long>normal && selected>bare;
  } catch { return false; }
}

function adaptNamespaceTools(body) {
  if (!hasNamespaceTools(body)) return;
  const tools=list(body?.tools);
  const history=list(body?.input);

  const aliases=new Map();
  const plain=new Set();
  for (const item of [...tools,...history]) {
    if (item?.type==='function' || (item?.type==='function_call' && !hasNamespace(item))) plain.add(item.name);
  }
  const flatName=(namespace,name)=>{
    if (!validName(namespace) || !validName(name)) {
      throw new ResponsesToolError('Ungültiger Name für ein gruppiertes Responses-Werkzeug.');
    }
    const hash=createHash('sha256').update(JSON.stringify([namespace,name])).digest('hex').slice(0,32);
    const alias='nms_'+name.slice(0,27)+'_'+hash;
    const known=aliases.get(alias);
    if (plain.has(alias) || (known && (known.name!==name || known.namespace!==namespace))) {
      throw new ResponsesToolError('Die Namen der Responses-Werkzeuge kollidieren.');
    }
    aliases.set(alias,{name,namespace});
    return alias;
  };
  const flattened=tools.flatMap(tool=>{
    if (tool?.type!=='namespace') return [tool];
    if (!Array.isArray(tool.tools) || !validName(tool.name)) {
      throw new ResponsesToolError('Ungültige Responses-Werkzeuggruppe.');
    }
    return tool.tools.map(member=>{
      if (member?.type!=='function' || hasNamespace(member)) {
        throw new ResponsesToolError('Eine Responses-Werkzeuggruppe darf nur Funktionen enthalten.');
      }
      const description=[tool.description,member.description].filter(value=>typeof value==='string' && value).join('\n\n');
      return {...member,name:flatName(tool.name,member.name),...(description && {description})};
    });
  });
  const declared=new Set();
  for (const tool of flattened) {
    if (tool?.type!=='function') continue;
    if (declared.has(tool.name)) throw new ResponsesToolError('Ein Responses-Werkzeug ist mehrfach definiert.');
    declared.add(tool.name);
  }
  const input=Array.isArray(body.input)?history.map(item=>{
    if (item?.type!=='function_call' || !hasNamespace(item)) return item;
    const {namespace,name,...rest}=item;
    return {...rest,name:flatName(namespace,name)};
  }):body.input;
  const choiceFunction=choice=>{
    const name=choice?.name ?? choice?.function?.name;
    const flat=hasNamespace(choice) ? flatName(choice.namespace,name) : name;
    if (choice?.type!=='function' || !declared.has(flat)) {
      throw new ResponsesToolError('Die Werkzeugauswahl verweist auf keine eindeutige Responses-Funktion.');
    }
    return {type:'function',function:{name:flat}};
  };
  let choice=body.tool_choice;
  if (choice?.type==='function') choice=choiceFunction(choice);
  if (choice?.type==='allowed_tools') {
    const allowed=choice.allowed_tools ?? choice;
    if (!['auto','required'].includes(allowed.mode) || !Array.isArray(allowed.tools)) {
      throw new ResponsesToolError('Ungültige Auswahl erlaubter Responses-Werkzeuge.');
    }
    choice={type:'allowed_tools',allowed_tools:{mode:allowed.mode,tools:allowed.tools.map(choiceFunction)}};
  }
  const request={...body,input,...(Array.isArray(body.tools)&&{tools:flattened}),
    ...(choice!==undefined&&{tool_choice:choice})};

  const restoreNamed=item=>{
    const original=aliases.get(item?.name);
    if (!original) return;
    Object.assign(item,original);
    return true;
  };
  const restoreResponse=response=>{
    let changed=false;
    for (const item of list(response?.output)) {
      if (item?.type==='function_call' && restoreNamed(item)) changed=true;
    }
    if (response && Object.hasOwn(response,'tools') && Array.isArray(body.tools)) {
      response.tools=body.tools;
      changed=true;
    }
    if (response && Object.hasOwn(response,'tool_choice') && choice!==body.tool_choice) {
      response.tool_choice=body.tool_choice;
      changed=true;
    }
    return changed;
  };
  function restoreEvent(event,type) {
    if (event?.response) return restoreResponse(event.response);
    if (event?.item?.type==='function_call' && /^response\.output_item\.(added|done)$/.test(type)) {
      return restoreNamed(event.item);
    }
    if (/^response\.function_call_arguments\.(delta|done)$/.test(type)) return restoreNamed(event);
  }
  return {request,restoreEvent,restoreResponse};
}

module.exports={adaptNamespaceTools,hasNamespaceTools,probeNamespaceTools,ResponsesToolError};
