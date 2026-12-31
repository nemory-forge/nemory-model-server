import istaPackage from "./ista-package.json";
import strataPackages from "./strata-packages.json";
import externalPlePackages from "./external-ple-packages.json";
import { t } from "./language";
export type Badge = { label: string; tone: string; detail: string };
export type ModelFileRole = "main" | "splitPart" | "projector" | "draft" | "ple" | "controlVector" | "auxiliary" | "unsupported";
export type CatalogFile = {path:string;size:number;sha256:string|null;role?:ModelFileRole};
export type ModelVariant = {path:string;files:CatalogFile[];size:number;complete:boolean;quant:string;recommended:boolean};
export type ProfileRuntime = "llama" | "strata";
export const profileRuntimeName = (runtime?: ProfileRuntime | null) => runtime === "strata" ? "Strata" : "llama.cpp";
export const isNativeStrata = (path: string) => /\.strata$/i.test(path);
export function strataPackageFiles(files:CatalogFile[], repo:string|undefined, main:string) {
  const recipe=strataPackages.find(row=>row.repo.toLowerCase()===repo?.toLowerCase());
  if (!recipe || !isNativeStrata(main)) return undefined;
  const byIdentity=(file:CatalogFile)=>files.find(found=>found.path===file.path&&found.size===file.size&&found.sha256===file.sha256);
  const primary=recipe.models.find(model=>model.path===main);
  const required=recipe.alternatives.map(byIdentity).find(file=>file!==undefined);
  return {required, optional:recipe.optional.flatMap(file=>byIdentity(file)??[]), complete:!!primary && !!byIdentity(primary) && !!required};
}
export const canAutoChat = (task?: string | null) => !!task && ['text-generation','conversational'].includes(task.toLowerCase());
export const canChat = (task?: string | null) => canAutoChat(task) || task?.toLowerCase() === 'image-text-to-text';
export const isVisionProjector = (path: string) => /mmproj/i.test(path.split(/[\\/]/).pop() ?? '');

export function isDraftFile(path: string): boolean {
  const name = path.split(/[\\/]/).pop()?.toLowerCase() ?? '';
  return name.startsWith('eagle3-') || name.includes('-eagle3-') ||
    name.startsWith('draft-') || name.includes('-draft-') || name.includes('speculator') ||
    /(?:^|[-_.])dflash2?(?:[-_.]|$)/.test(name);
}

// The Hub's task metadata describes a repository, not a tested GGUF or server.
const tasks: Record<string, [string, string, string]> = {
  'text-generation': ['Textgenerierung / LLM', 'text', 'Erzeugt Text; Chat-Eignung ist nicht bestätigt.'],
  'text2text-generation': ['Text → Text', 'text', 'Verarbeitet Text zu Text; Chat-Eignung ist nicht bestätigt.'],
  'conversational': ['Chat', 'text', 'Als Chatmodell gekennzeichnet; mit diesem Server nicht geprüft.'],
  'feature-extraction': ['Embeddings', 'embedding', 'Erzeugt Merkmalsvektoren; kein gewöhnliches Chatmodell.'],
  'sentence-similarity': ['Ähnlichkeit / Embeddings', 'embedding', 'Für Textähnlichkeit gekennzeichnet.'],
  'text-ranking': ['Reranking', 'embedding', 'Für die Bewertung und Sortierung von Texten gekennzeichnet.'],
  'text-reranking': ['Reranking', 'embedding', 'Für die Bewertung und Sortierung von Texten gekennzeichnet.'],
  'text-classification': ['Textklassifizierung', 'embedding', 'Ordnet Text Kategorien zu; kein gewöhnliches Chatmodell.'],
  'image-text-to-text': ['Bild + Text', 'vision', 'Verarbeitet Bilder und Text; eine passende Vision-Zusatzdatei kann nötig sein.'],
  'image-to-text': ['Bild → Text', 'vision', 'Verarbeitet Bilder zu Text; die Unterstützung ist ungeprüft.'],
  'visual-question-answering': ['Bildfragen / Vision', 'vision', 'Für Fragen zu Bildern gekennzeichnet.'],
  'text-to-image': ['Bildgenerierung', 'vision', 'Erzeugt Bilder; kein gewöhnliches Text-Chatmodell.'],
  'image-to-image': ['Bildbearbeitung', 'vision', 'Verarbeitet Bilder zu Bildern.'],
  'image-classification': ['Bildklassifizierung', 'vision', 'Ordnet Bilder Kategorien zu.'],
  'automatic-speech-recognition': ['Sprache → Text', 'audio', 'Erkennt gesprochene Sprache; kein gewöhnliches Text-Chatmodell.'],
  'audio-text-to-text': ['Audio + Text → Text', 'audio', 'Verarbeitet Audio und Text.'],
  'audio-to-text': ['Audio → Text', 'audio', 'Verarbeitet Audio zu Text.'],
  'text-to-speech': ['Text → Sprache', 'audio', 'Erzeugt gesprochene Sprache aus Text.'],
  'text-to-audio': ['Text → Audio', 'audio', 'Erzeugt Audio aus Text.'],
  'audio-to-audio': ['Audio → Audio', 'audio', 'Verarbeitet Audio zu Audio.'],
  'audio-classification': ['Audioklassifizierung', 'audio', 'Ordnet Audio Kategorien zu.'],
  'video-text-to-text': ['Video + Text', 'vision', 'Verarbeitet Video und Text.'],
};

export function modelType(pipeline?: string | null, tags?:string[]|null): Badge {
  const knownTags=['image-text-to-text','image-to-text','visual-question-answering','conversational','text-generation','feature-extraction','sentence-similarity'];
  const taskName=pipeline?.toLowerCase()??knownTags.find(t=>tags?.some(v=>v.toLowerCase()===t));
  const task = taskName ? tasks[taskName] : undefined;
  return task
    ? {label: t(task[0]), tone: task[1], detail: t("Hugging Face {0}: {1}. {2} Kompatibilität nicht getestet.", [pipeline?t("Aufgabe"):t("Tag"), taskName, t(task[2])])}
    : {label: t("Modelltyp unbekannt"), tone: 'unknown', detail: pipeline ? t("Unbekannter Hugging-Face-Modelltyp: {0}.", [pipeline]) : t("Hugging Face nennt keinen erkannten Modelltyp.")};
}

export function fileBadges(path: string, role?: ModelFileRole): Badge[] {
  const name = path.split(/[\\/]/).pop()?.toLowerCase() ?? '';
  const badges: Badge[] = [];
  if (role === "projector" || !role && isVisionProjector(path)) badges.push({label:t("Vision-Zusatzdatei"),tone:'warning',detail:t("Aus dem Dateinamen erkannt: benötigt ein passendes Hauptmodell und ist kein eigenständiges Chatmodell.")});
  if (role === "draft" || !role && isDraftFile(path)) badges.push({label:t("EAGLE-/Draft-Zusatzmodell"),tone:'warning',detail:t("Aus dem Dateinamen vermutet: benötigt ein passendes Hauptmodell und ist kein eigenständiges Chatmodell.")});
  if (role === "ple" || role === "controlVector" || role === "auxiliary" || requiresExternalWeights(path)
    || !role && isAuxiliaryModelFile(path) && !isVisionProjector(path) && !isDraftFile(path)) {
    badges.push({label:t("Mögliche Spezial-/Zusatzdatei"),tone:'warning',detail:t("Der Dateiname deutet auf ein Spezialmodell oder separate Komponenten hin. Die Vollständigkeit ist nicht automatisch bestimmbar.")});
  }
  const shard = /-(\d{5})-of-(\d{5})\.gguf$/i.exec(name);
  if (shard) badges.push({label:t("Teil {0} von {1}", [Number(shard[1]), Number(shard[2])]),tone:'warning',detail:t("Aus dem Dateinamen erkannt: alle Teile müssen vollständig im selben Ordner liegen.")});
  if (!badges.length) badges.push({label:t("Einzeldatei · ungeprüft"),tone:'text',detail:t("Nach dem Dateinamen keine bekannte Zusatz- oder Teildatei. Das belegt weder Vollständigkeit noch Kompatibilität.")});
  return badges;
}

export const requiresExternalWeights = (path:string) => /(?:^|[-_])no[-_]ple(?:[-_.]|$)/i.test(path.split(/[\\/]/).pop() ?? "");
export function isExternalWeightFile(path:string) {
  const [name="",directory=""]=path.split(/[\\/]/).reverse();
  return !requiresExternalWeights(path) && (/^(?:ple|engram|n-?gram)$/i.test(directory)
    || /(?:^|[-_])(?:ple|engram|n-?gram)(?:[-_.]|$)/i.test(name));
}

export function isAuxiliaryModelFile(path:string, role?:ModelFileRole):boolean {
  if (role) return role !== "main" && role !== "splitPart";
  const name=path.split(/[\\/]/).pop()?.toLowerCase()??"";
  if (name.endsWith(".safetensors")) return true;
  if (/(?:^|[-_.])(?:control[-_.]vector|refusal[-_.]direction|cvec)(?:[-_.]|$)/.test(name)) return true;
  if (isNativeStrata(name)) return name.split(/[-_.]/).some(part => ["mtp","vision","mmproj","draft","dflash","dflash2","engram","ple","loop","tokenizer"].includes(part));
  return isExternalWeightFile(path)||name.includes('mmproj')||isDraftFile(path)||name.startsWith('mtp-')||name.includes('-mtp-')||name.endsWith('-mtp.gguf')||name.includes('tokenizer')||name.includes('vocab')||name.includes('lora')||name.includes('adapter');
}
export function verifiedIstaRecipe(repo?: string, revision?: string) {
  return repo?.toLowerCase() === istaPackage.repo.toLowerCase() && /^[a-f0-9]{40}$/i.test(revision ?? "")
    ? istaPackage : undefined;
}

export function externalPleRecipe(repo: string|undefined, revision: string|undefined, main: string) {
  const recipe = externalPlePackages.find(row => row.repo.toLowerCase() === repo?.toLowerCase() && row.revision === revision);
  const model = recipe?.models.find(file => file.path === main);
  return recipe && model ? {model, alternatives:recipe.alternatives} : undefined;
}

export function modelVariants(files:CatalogFile[], repo?: string, revision?: string):ModelVariant[]{
  const recipe = verifiedIstaRecipe(repo,revision);
  const byPath=new Map(files.map(f=>[f.path,f]));const result:ModelVariant[]=[];
  for(const file of files){
    if(isAuxiliaryModelFile(file.path,file.role)||file.role==="splitPart")continue;
    const match=/^(.*)-(\d{5})(-of-)(\d{5})(\.gguf)$/i.exec(file.path);let parts=[file];let complete=true;
    const ista = recipe?.models.find(model => model.path === file.path);
    const special = ista && recipe ? {model:ista, alternatives:recipe.alternatives} : externalPleRecipe(repo,revision,file.path);
    if (special) {
      const expected = special.alternatives.find(pin => {
        const entry = byPath.get(pin.path);
        return entry?.size === pin.size && entry.sha256 === pin.sha256;
      });
      const table = expected && byPath.get(expected.path);
      if (table) parts.push(table);
      complete = file.sha256 === special.model.sha256 && file.size === special.model.size
        && !!table;
    } else if(match){const count=Number(match[4]);if(Number(match[2])!==1||count<2||count>256)continue;parts=[];for(let n=1;n<=count;n++){const p=byPath.get(`${match[1]}-${String(n).padStart(5,'0')}${match[3]}${match[4]}${match[5]}`);if(p)parts.push(p);else complete=false}}
    if(isNativeStrata(file.path)){
      const strata=strataPackageFiles(files,repo,file.path);
      if(strata){
        if(strata.required)parts.push(strata.required);
        complete=strata.complete;
      }
    }
    complete=complete&&parts.every(p=>Number.isFinite(p.size)&&p.size>0&&!!p.sha256&&/^[a-f0-9]{64}$/i.test(p.sha256));
    const quant=file.path.match(/(?:UD-)?(?:IQ\d+_[A-Za-z0-9_]+|Q\d+_[A-Za-z0-9_]+|BF16|F16|F32)(?=\.gguf|-\d{5}-of-)/i)?.[0]
      ?? (isNativeStrata(file.path) ? "Strata" : t("Quantisierung unbekannt"));
    result.push({path:file.path,files:parts,size:parts.reduce((n,f)=>n+(f.size||0),0),complete,quant,recommended:false});
  }
  const rank=(v:ModelVariant)=>{const q=v.quant.toUpperCase(),fit=v.size<=14*1024**3;if(!v.complete)return 99;if(fit&&q.includes('Q4_K_M'))return 0;if(fit&&q.includes('IQ3_S'))return 1;if(fit&&q.includes('Q4_K_S'))return 2;if(fit&&q.includes('Q4_0'))return 3;if(fit&&q.includes('Q5_K_M'))return 4;if(fit&&q.includes('Q8_0'))return 5;return 10};
  result.sort((a,b)=>rank(a)-rank(b)||a.size-b.size||a.path.localeCompare(b.path));
  if(result.length&&result[0].complete&&(rank(result[0])<10||result.length===1||
    (isNativeStrata(result[0].path)&&strataPackageFiles(files,repo,result[0].path)?.complete===true)))result[0].recommended=true;
  return result;
}
export function projectorFiles(files:CatalogFile[],modelPath?:string):CatalogFile[]{
 const dir=(path:string)=>path.replace(/\\/g,'/').split('/').slice(0,-1).join('/');
 return files.filter(f=>(f.role ? f.role==="projector" : isVisionProjector(f.path))&&(!modelPath||dir(f.path)===""||dir(f.path)===dir(modelPath))).sort((a,b)=>{const rank=(x:CatalogFile)=>(!x.sha256||!Number.isFinite(x.size)||x.size<=0?100:0)+(/(?:^|[-_.])f16(?:[-_.]|$)/i.test(x.path.split(/[\\/]/).pop()??'')?0:/q8/i.test(x.path)?1:2);return rank(a)-rank(b)||a.size-b.size});
}

export function quantizationHint(path:string):string {
  const name=path.split(/[\\/]/).pop()?.toUpperCase() ?? '';
  if (isAuxiliaryModelFile(path)) return t("Zusatzdatei: gehört zu einem passenden Hauptmodell.");
  if (/Q4_K_M(?:[-_.]|$)/.test(name)) return t("Q4_K_M: Häufig ein guter erster Kompromiss zwischen Speicherbedarf und Qualität.");
  if (/(?:^|[-_])(?:UD-)?IQ3_S(?:[-_.]|$)/.test(name)) return t("IQ3_S: Stärker komprimiert; spart Speicher, kann Qualität kosten.");
  if (/(?:^|[-_])Q[23]_/.test(name)) return t("Stärkere Komprimierung braucht oft weniger Speicher; Qualität und Geschwindigkeit hängen vom Modell ab.");
  if (/(?:^|[-_])Q[678]_/.test(name) || /(?:BF16|F16|F32)(?:[-_.]|$)/.test(name)) return t("Höhere Genauigkeit benötigt meist mehr Speicher; ob es in den verfügbaren VRAM passt, ist nicht geprüft.");
  return t("Quantisierung und Eignung vor dem Download anhand von Dateiname und Modellkarte prüfen.");
}

export type ReportedCapabilities = {
  vision?: boolean | null;
  tools?: boolean | null;
  reasoningControl?: boolean | null;
  audioInput?: boolean | null;
};

export type ReasoningValue = string | boolean;
export type ProfileReasoning = false | { mode: "fixed" } | { parameter: string; options?: ReasoningValue[]; default?: ReasoningValue };

export function reasoningLabel(value: ReasoningValue): string {
  const labels: Record<string,string> = {none:"Aus",off:"Aus",false:"Aus",on:"An",true:"An",low:"Niedrig",
    minimal:"Minimal",medium:"Mittel",high:"Hoch",xhigh:"Sehr hoch",auto:"Automatisch"};
  return t(labels[String(value)] ?? String(value));
}

export function reasoningSummary(capability?: ProfileReasoning, configured?: ReasoningValue | null): string {
  if (capability === false) return t("Nicht unterstützt");
  if (capability && "mode" in capability) return t("Fest aktiv");
  if (!capability?.options?.length) return t("Über NMS nicht auswählbar");
  const options = capability.options.map(reasoningLabel).join(", ");
  const standard = configured ?? capability.default;
  return standard == null ? options : t("{0} · Standard: {1}", [options,reasoningLabel(standard)]);
}

export type ConfirmedCapabilities = {
  toolCalls?: boolean;
  jsonSchema?: boolean;
  reasoning?: ProfileReasoning;
  vision?: boolean;
  audioInput?: boolean;
  audioOutput?: boolean;
};

export function isGgufSourceLabel(name: unknown): boolean {
  return typeof name === "string" && /^(?:BF16|F(?:P)?(?:16|32))[\s._-]+(?:src|source)$/i.test(name.trim());
}

export function profileDisplayLabel(profile: { id: string; displayName?: string | null; quantization?: string | null; path?: string | null }): string {
  const name = profile.displayName?.trim();
  const quantization = profile.quantization?.trim();
  const sourceLabel = isGgufSourceLabel(name);
  const filename = sourceLabel
    ? profile.path?.split(/[\\/]/).pop()?.replace(/(?:-\d{5}-of-\d{5})?\.gguf$/i,"")
    : undefined;
  const suffix = quantization && `-${quantization}`;
  const fileTitle = filename && suffix && filename.toLowerCase().endsWith(suffix.toLowerCase())
    ? filename.slice(0,-suffix.length)
    : filename;
  const title = sourceLabel ? fileTitle : name;
  const base = title && title !== profile.id ? title : profile.id.replace(/-\d+k(?=$|-\d+$)/i, "");
  const normalized = (value: string) => value.toUpperCase().replace(/[-_ ]+/g,"_");
  return quantization && !normalized(base).endsWith(normalized(quantization)) ? `${base} · ${quantization}` : base;
}

export type CatalogCapability = "tools" | "reasoning" | "vision";
export type CapabilityState = "supported" | "unsupported" | "unknown";
export type CapabilityKey = "vision" | "tools" | "reasoning" | "jsonSchema" | "audioInput" | "audioOutput";
type CapabilityHints = Partial<Record<CapabilityKey, boolean>>;
type CardCapabilities = Partial<Record<CapabilityKey, boolean | null>>;
export type HubCard = {
  readme: string | null;
  hubTemplate?: CapabilityHints;
  baseModel?: {repo: string; pipeline?: string | null; readme?: string | null; tags: string[]; hubTemplate?: CapabilityHints} | null;
};
type BaseModelSource = Pick<NonNullable<HubCard["baseModel"]>, "repo" | "pipeline" | "tags">;
type CardEvidence = {card?: CardCapabilities; hubTemplate?: CapabilityHints; baseModel?: BaseModelSource & {capabilities: CapabilityHints}};
type CapabilityEvidence = {
  reported?: ReportedCapabilities | null;
  confirmed?: ConfirmedCapabilities | null;
  template?: CapabilityHints | null;
  readme?: string | null;
  projector?: "available" | "unavailable" | "configured" | "missing" | "unreadable";
  catalog?: boolean;
  profileSchema?: boolean;
} & CardEvidence;

export const capabilityLabels: Record<CapabilityState, string> = {
  supported: "Unterstützt", unsupported: "Nicht unterstützt", unknown: "Unbekannt",
};

export function modelCardCapabilities(readme?: string | null): CardCapabilities {
  const prose = (readme ?? "").replace(/<!--[\s\S]*?(?:-->|$)/g, "").replace(/(?:^|\n)[ \t]*([~]{3,}|[\x60]{3,})[^\n]*\n[\s\S]*?(?:\n[ \t]*\1[ \t]*(?=\r?\n|$)|$)/g, "");
  const lines = prose.split(/\r?\n/).filter(line => !/^\s*>/.test(line)).map(line => line.replace(/^\s*\*\s+/, "- ").replace(/[*\x60]/g, ""));
  const affirmative = (line: string) => !/\b(?:not|no|without|unsupported|lacks?)\b/i.test(line);
  const claims: Record<CapabilityKey, {label:string; prose:RegExp; special?:RegExp}> = {
    vision: {
      label:"vision|image (?:input|understanding)|visual (?:input|understanding)",
      prose:/\b(?:supports?|accepts?)\s+(?:native\s+)?(?:image (?:inputs?|understanding)|visual inputs?|images as (?:an? )?inputs?)\b/i,
    },
    tools: {
      label:"(?:tool|function)[ -](?:calling|use)",
      prose:/\b(?:(?:supports?|excels in|native support for|native capabilities for)\s+(?:native\s+)?(?:structured\s+)?(?:tool|function)[ -](?:calling|use)|agent(?:ic)? capabilities\b[^.]*\benabling\b[^.]*\bintegration with external tools)\b/i,
    },
    reasoning: {
      label:"reasoning|thinking(?: mode)?",
      prose:/\b(?:supports?|enables?|provides?)\s+(?:a |both |native )?(?:reasoning|thinking(?: mode)?)(?=\s+and\b|\s*[,.;]|\s*$)|\bthinking mode is (?:enabled|on|active) by default\b/i,
    },
    jsonSchema: {
      label:"json[ -]schema(?: (?:output|support))?|schema[- ]constrained json",
      prose:/\b(?:supports?|generates?|enforces?)\s+(?:outputs? (?:constrained by|matching) (?:a )?|schema[- ]constrained output (?:via|with) )?json[ -]schema\b|\btrained\b[^.]*\bstructured outputs?\b[^.]*\bin (?:a (?:specific )?)?json[ -]schema\b/i,
    },
    audioInput: {
      label:"audio inputs?|speech inputs?|audio understanding",
      special:/^\s*#{2,6}\s+(?:ASR|automatic speech recognition)\s*\(\s*audio\s*(?:->|→)\s*text\s*\)/i,
      prose:/\b(?:supports?|accepts?)\s+(?:native\s+)?(?:audio inputs?|speech inputs?|audio understanding|audio as (?:an? )?inputs?)\b/i,
    },
    audioOutput: {
      label:"audio outputs?|speech outputs?|speech generation|text[- ]to[- ]speech",
      special:/^\s*#{2,6}\s+(?:TTS|text[- ]to[- ]speech)\s*\(\s*text\s*(?:->|→)\s*audio\s*\)/i,
      prose:/\b(?:supports?|generates?|produces?)\s+(?:native\s+)?(?:audio outputs?|speech outputs?|speech generation|text[- ]to[- ]speech)\b/i,
    },
  };
  const result: CardCapabilities = {};
  for (const [key, {label, prose, special}] of Object.entries(claims) as [CapabilityKey, typeof claims.vision][]) {
    const row = new RegExp("^\\s*[-+| ]*(?:" + label + ")\\s*[:|]\\s*(?:([✅✔☑❌✗✖])\\s*)?(supported|yes|unsupported|not supported|no)?(?=\\s*(?:[.!|]|$))", "i");
    const absent = new RegExp("\\b(?:this (?:model|variant)|the model)\\s+(?:does not support|lacks)\\s+(?:native\\s+)?(?:" + label + ")(?=\\s*(?:[.!|]|$))", "i");
    let positive = false;
    let negative = false;
    for (const line of lines) {
      const match = row.exec(line);
      const word = match?.[2]?.toLowerCase();
      const sign = match?.[1];
      const documentedReasoningControl = key === "reasoning" &&
        /\bsupports? controlling (?:thinking|reasoning) behaviou?r (?:via|with|using)\s+(?:reasoning_effort|enable_thinking)\b|\b(?:operates?|runs?) in thinking mode by default\b|\bwill think by default before (?:response|responding)\b|\b(?:you can|users can) (?:adjust|set|select|choose) (?:the |a )?reasoning (?:level|effort)\b|\breasoning (?:level|effort) can be (?:set|adjusted|selected)\b/i.test(line);
      positive ||= special?.test(line) || (affirmative(line) && prose.test(line)) ||
        (affirmative(line) && documentedReasoningControl) ||
        word === "supported" || word === "yes" || !!sign && /[✅✔☑]/.test(sign);
      negative ||= absent.test(line) || word === "unsupported" || word === "not supported" || word === "no" ||
        !!sign && /[❌✗✖]/.test(sign);
    }
    if (positive || negative) result[key] = positive && negative ? null : positive;
  }
  return result;
}

const features: [CapabilityKey, string, string, string[]][] = [
  ['vision', 'Bildeingabe (Vision)', 'vision', ['image-text-to-text', 'image-to-text', 'visual-question-answering']],
  ['tools', 'Tool-Aufrufe', 'tools', ['tool-use', 'tool-calling', 'function-calling']],
  ['reasoning', 'Reasoning', 'reasoning', ['reasoning', 'thinking', 'thinking-mode']],
  ['jsonSchema', 'JSON-Schema', 'tools', ['json-schema']],
  ['audioInput', 'Audio-Eingabe', 'audio', ['audio-text-to-text', 'automatic-speech-recognition', 'audio-classification', 'audio-to-text', 'audio-to-audio']],
  ['audioOutput', 'Audio-Ausgabe', 'audio', ['text-to-audio', 'text-to-speech', 'audio-to-audio']],
];

function resolveCapabilities(
  pipeline?: string | null,
  tags?: string[] | null,
  evidence: CapabilityEvidence = {},
  showCatalogReasoning = evidence.catalog === true,
): {state: CapabilityState; badge: Badge}[] {
  const all = new Set([pipeline, ...(tags ?? [])].filter((x): x is string => !!x).map(x => x.trim().toLowerCase()));
  const card = evidence.card ?? modelCardCapabilities(evidence.readme);
  const confirmedValues = {...evidence.confirmed, tools:evidence.confirmed?.toolCalls};
  const reportedValues = evidence.reported ?? {};
  return features.map(([key, name, tone, markers]) => {
    const result = (value: boolean | undefined, detail: string, source?: string) => {
      const state: CapabilityState = value === undefined ? "unknown" : value ? "supported" : "unsupported";
      const label = t(name) + ": " + t(capabilityLabels[state]) + (source ? " · " + source : "");
      return {state, badge:{label, tone: value === undefined ? "unknown" : value ? tone : "warning", detail}};
    };
    const documented = card[key];
    const tagged = markers.find(marker => all.has(marker));
    // Audio placeholders can come from shared templates used by text and vision models.
    const usesTemplateEvidence = key !== "audioInput" && key !== "audioOutput";
    const localTemplate = usesTemplateEvidence && evidence.template?.[key] === true;
    const hubTemplate = usesTemplateEvidence && evidence.hubTemplate?.[key] === true;
    const baseSource = evidence.baseModel;
    const base = baseSource?.capabilities[key];
    const confirmed = key in confirmedValues ? confirmedValues[key as keyof typeof confirmedValues] : undefined;
    const reported = key in reportedValues ? reportedValues[key as keyof typeof reportedValues] : undefined;
    const projectorBadge = (label: string, detail: string, ready: boolean) => ({
      state: "unknown" as const, badge: {label:t(name) + ": " + t(label), tone:ready ? "vision" : "warning", detail:t(detail)},
    });
    if (key === "vision" && evidence.projector === "unreadable") {
      return projectorBadge("Zusatzdatei fehlt", "Die zugeordnete Vision-Zusatzdatei ist nicht als lokale Datei verfügbar.", false);
    }
    if (confirmed !== undefined && confirmed !== null) {
      const fixed = typeof confirmed === "object" && "mode" in confirmed && confirmed.mode === "fixed";
      return result(confirmed !== false, t(fixed ? "Für dieses Serverprofil bestätigt. Reasoning ist fest aktiv." : "Für dieses Serverprofil und den aktuellen Laufzeitstand bestätigt."), t("Geprüft"));
    }
    if (key === "vision") {
      const projector = evidence.projector;
      const indicatesVision = documented === true || !!tagged || localTemplate || hubTemplate || base === true || reported === true;
      if (projector === "configured" && reported !== false) return projectorBadge("Zusatzdatei zugeordnet", "Eine Vision-Zusatzdatei ist zugeordnet. Bildeingaben sind noch nicht bestätigt.", true);
      if (documented !== false && documented !== null && reported !== false) {
        if (indicatesVision && projector === "available") return projectorBadge("Zusatzdatei verfügbar", "Eine Vision-Zusatzdatei wird angeboten. Ihre Eignung ist noch nicht bestätigt.", true);
        if (indicatesVision && projector === "missing") return projectorBadge("Zusatzdatei fehlt", "Für dieses Profil ist keine Vision-Zusatzdatei zugeordnet.", false);
        if (indicatesVision && projector === "unavailable") return projectorBadge("Zusatzdatei nicht gefunden", "Für diese Variante wurde keine herunterladbare Vision-Zusatzdatei erkannt.", false);
      }
    }
    if (key === "reasoning") {
      if (showCatalogReasoning) {
        const tagged = markers.some(marker => all.has(marker));
        const fromTemplate = evidence.hubTemplate?.reasoning === true;
        if (card.reasoning === false && !tagged && !fromTemplate) {
          const absent = result(false, t("In der Hugging-Face-Modellkarte beschrieben. Die Unterstützung im Serverprofil muss getrennt geprüft werden."));
          return {...absent,badge:{...absent.badge,tone:"unknown"}};
        }
        if (card.reasoning === true || (card.reasoning === undefined && tagged)) {
          return result(true, t("Die Katalogangaben stammen von Hugging Face. Ob die GGUF-Datei auf deinem Server läuft, hängt von der Laufzeit und der Hardware ab."), t("Laut Hugging Face"));
        }
        if (card.reasoning === undefined && fromTemplate) {
          return result(true, t("Die auf Hugging Face veröffentlichte Chat-Vorlage enthält diese Funktion. Die Unterstützung der ausgewählten Datei und des Serverprofils muss getrennt geprüft werden."), t("Laut Chat-Vorlage"));
        }
        if (card.reasoning === undefined && evidence.baseModel?.capabilities.reasoning === true) {
          return result(true, t("Angabe zum Basismodell {0}. Für diese GGUF-Variante ist die Funktion noch nicht bestätigt.", [evidence.baseModel.repo]), t("Laut Basismodell"));
        }
      }
      return result(undefined, t("Keine verlässliche Angabe zur Fähigkeit vorhanden."));
    }
    if (typeof reported === "boolean") {
      return result(reported, t("Gemeldet vom geladenen Profil. Die Funktion wurde damit noch nicht praktisch getestet."), t("Vom Server gemeldet"));
    }
    if (documented === null || (documented === false && (hubTemplate || localTemplate || tagged))) {
      return result(undefined, t("Hugging Face enthält widersprüchliche Angaben zu dieser Fähigkeit."));
    }
    if (localTemplate) {
      return result(true, t("Die eingebettete GGUF-Chat-Vorlage enthält diese Funktion. Ob sie im Serverprofil funktioniert, muss separat geprüft werden."), t("Laut Chat-Vorlage"));
    }
    if (hubTemplate) {
      return result(true, t("Die auf Hugging Face veröffentlichte Chat-Vorlage enthält diese Funktion. Die Unterstützung der ausgewählten Datei und des Serverprofils muss getrennt geprüft werden."), t("Laut Chat-Vorlage"));
    }
    if (documented !== undefined) {
      return result(documented, t("In der Hugging-Face-Modellkarte beschrieben. Die Unterstützung im Serverprofil muss getrennt geprüft werden."), t("Laut Modellkarte"));
    }
    if (tagged) {
      return result(true, t("Hugging-Face-Metadatum „{0}“; diese Funktion wurde am Server nicht getestet.", [tagged]), t("Laut Hugging Face"));
    }
    if (base !== undefined) {
      return result(base, t("Angabe zum Basismodell {0}. Für diese GGUF-Variante ist die Funktion noch nicht bestätigt.", [baseSource?.repo]), t("Laut Basismodell"));
    }
    const task = pipeline?.trim().toLowerCase();
    const chatTask = !task || ["text-generation","text2text-generation","conversational","image-text-to-text","audio-text-to-text","video-text-to-text","visual-question-answering"].includes(task);
    if (key === "jsonSchema" && (evidence.profileSchema || evidence.catalog) && chatTask) {
      return {state:"unknown", badge:{label:t("JSON-Schema: Laufzeitabhängig"), tone:"runtime",
        detail:t("Die Ausgabe nach JSON-Schema hängt von der Server-Laufzeit und ihrer Konfiguration ab.")}};
    }
    return result(undefined, t("Keine verlässliche Angabe zur Fähigkeit vorhanden."));
  });
}

export function capabilityBadges(pipeline?: string | null, tags?: string[] | null, evidence?: CapabilityEvidence): Badge[] {
  return resolveCapabilities(pipeline, tags, evidence).map(result => result.badge);
}

export function modelDetailBadges(pipeline: string | null | undefined, tags: string[] | null | undefined, evidence: CapabilityEvidence): Badge[] {
  return capabilityBadges(pipeline, tags, evidence).filter(badge=>badge.tone!=="unknown");
}

export function catalogModelType(pipeline?: string | null, tags?: string[] | null, base?: BaseModelSource | null): Badge {
  const own = modelType(pipeline, tags);
  if (own.tone !== "unknown") return own;
  if (!pipeline?.trim() && base) {
    const inherited = modelType(base.pipeline, base.tags);
    if (inherited.tone !== "unknown") return {...inherited,
      label:`${inherited.label} · ${t("Laut Basismodell")}`, detail:t("Typ des angegebenen Basismodells {0} laut Hugging Face.", [base.repo])};
  }
  return {...own,label:t("Modelltyp nicht ausgewiesen")};
}

export function catalogCapabilities(pipeline?: string | null, tags?: string[] | null, card?: CardEvidence) {
  const states = resolveCapabilities(pipeline,tags,card,true);
  return Object.fromEntries(features.map(([key],index)=>[key,states[index]])) as Record<CapabilityKey, (typeof states)[number]>;
}

export function catalogCardEvidence(card?: HubCard | null): CardEvidence {
  const evidence: CardEvidence = {card: modelCardCapabilities(card?.readme),hubTemplate:card?.hubTemplate};
  if (card?.baseModel) {
    const base = card.baseModel;
    const states = resolveCapabilities(base.pipeline,base.tags,{readme:base.readme,hubTemplate:base.hubTemplate},true);
    const capabilities: CapabilityHints = {};
    features.forEach(([key],index)=>{
      if(states[index].state!=="unknown")capabilities[key]=states[index].state==="supported";
    });
    evidence.baseModel = {repo:base.repo,pipeline:base.pipeline,tags:base.tags,capabilities};
  }
  return evidence;
}
