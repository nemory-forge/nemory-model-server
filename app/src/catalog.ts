import { t } from "./language";
export type Badge = { label: string; tone: string; detail: string };
export type CatalogFile = {path:string;size:number;sha256:string|null};
export type ModelVariant = {path:string;files:CatalogFile[];size:number;complete:boolean;quant:string;recommended:boolean};
export const canAutoChat = (task?: string | null) => !!task && ['text-generation','conversational'].includes(task.toLowerCase());
export const canChat = (task?: string | null) => canAutoChat(task) || task?.toLowerCase() === 'image-text-to-text';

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

export function fileBadges(path: string): Badge[] {
  const name = path.split(/[\\/]/).pop()?.toLowerCase() ?? '';
  const badges: Badge[] = [];
  if (name.includes('mmproj')) badges.push({label:t("Vision-Zusatzdatei"),tone:'warning',detail:t("Aus dem Dateinamen erkannt: benötigt ein passendes Hauptmodell und ist kein eigenständiges Chatmodell.")});
  if (name.startsWith('eagle3-') || name.includes('-eagle3-') || name.startsWith('draft-') || name.includes('-draft-') || name.includes('speculator')) badges.push({label:t("EAGLE-/Draft-Zusatzmodell"),tone:'warning',detail:t("Aus dem Dateinamen vermutet: benötigt ein passendes Hauptmodell und ist kein eigenständiges Chatmodell.")});
  if (name.startsWith('mtp-') || name.includes('-mtp-') || name.endsWith('-mtp.gguf') || name.startsWith('ple-') || name.includes('-ple-') || name.startsWith('no-ple-') || name.includes('tokenizer') || name.includes('vocab') || name.includes('lora') || name.includes('adapter')) badges.push({label:t("Mögliche Spezial-/Zusatzdatei"),tone:'warning',detail:t("Der Dateiname deutet auf ein Spezialmodell oder separate Komponenten hin. Die Vollständigkeit ist nicht automatisch bestimmbar.")});
  const shard = /-(\d{5})-of-(\d{5})\.gguf$/i.exec(name);
  if (shard) badges.push({label:t("Teil {0} von {1}", [Number(shard[1]), Number(shard[2])]),tone:'warning',detail:t("Aus dem Dateinamen erkannt: alle Teile müssen vollständig im selben Ordner liegen.")});
  if (!badges.length) badges.push({label:t("Einzeldatei · ungeprüft"),tone:'text',detail:t("Nach dem Dateinamen keine bekannte Zusatz- oder Teildatei. Das belegt weder Vollständigkeit noch Kompatibilität.")});
  return badges;
}

export function modelVariants(files:CatalogFile[]):ModelVariant[]{
  const byPath=new Map(files.map(f=>[f.path,f]));const result:ModelVariant[]=[];
  for(const file of files){
    const name=file.path.split(/[\\/]/).pop()?.toLowerCase()??'';
    if(name.includes('mmproj')||name.startsWith('eagle3-')||name.includes('-eagle3-')||name.startsWith('draft-')||name.includes('-draft-')||name.includes('speculator')||name.startsWith('mtp-')||name.includes('-mtp-')||name.endsWith('-mtp.gguf')||name.startsWith('ple-')||name.includes('-ple-')||name.startsWith('no-ple-')||name.includes('tokenizer')||name.includes('vocab')||name.includes('lora')||name.includes('adapter'))continue;
    const match=/^(.*)-(\d{5})-of-(\d{5})(\.gguf)$/i.exec(file.path);let parts=[file];let complete=true;
    if(match){const count=Number(match[3]);if(Number(match[2])!==1||count<2||count>256)continue;parts=[];for(let n=1;n<=count;n++){const p=byPath.get(`${match[1]}-${String(n).padStart(5,'0')}-of-${match[3]}${match[4]}`);if(p)parts.push(p);else complete=false}}
    complete=complete&&parts.every(p=>Number.isFinite(p.size)&&p.size>0&&!!p.sha256&&/^[a-f0-9]{64}$/i.test(p.sha256));
    const quant=file.path.match(/(?:UD-)?(?:IQ\d+_[A-Za-z0-9_]+|Q\d+_[A-Za-z0-9_]+|BF16|F16|F32)(?=\.gguf|-\d{5}-of-)/i)?.[0]??t("Quantisierung unbekannt");
    result.push({path:file.path,files:parts,size:parts.reduce((n,f)=>n+(f.size||0),0),complete,quant,recommended:false});
  }
  const rank=(v:ModelVariant)=>{const q=v.quant.toUpperCase(),fit=v.size<=14*1024**3;if(!v.complete)return 99;if(fit&&q.includes('Q4_K_M'))return 0;if(fit&&q.includes('IQ3_S'))return 1;if(fit&&q.includes('Q4_K_S'))return 2;if(fit&&q.includes('Q4_0'))return 3;if(fit&&q.includes('Q5_K_M'))return 4;if(fit&&q.includes('Q8_0'))return 5;return 10};
  result.sort((a,b)=>rank(a)-rank(b)||a.size-b.size||a.path.localeCompare(b.path));
  if(result.length&&result[0].complete&&(rank(result[0])<10||result.length===1))result[0].recommended=true;
  return result;
}
export function projectorFiles(files:CatalogFile[],modelPath?:string):CatalogFile[]{
 const dir=(path:string)=>path.replace(/\\/g,'/').split('/').slice(0,-1).join('/');
 return files.filter(f=>(f.path.split(/[\\/]/).pop()??'').toLowerCase().includes('mmproj')&&(!modelPath||dir(f.path)===dir(modelPath))).sort((a,b)=>{const rank=(x:CatalogFile)=>(!x.sha256||!Number.isFinite(x.size)||x.size<=0?100:0)+(/(?:^|[-_.])f16(?:[-_.]|$)/i.test(x.path.split(/[\\/]/).pop()??'')?0:/q8/i.test(x.path)?1:2);return rank(a)-rank(b)||a.size-b.size});
}

export function quantizationHint(path:string):string {
  const name=path.split(/[\\/]/).pop()?.toUpperCase() ?? '';
  if (/MMProj|EAGLE|DRAFT|SPECULATOR/i.test(name)) return t("Zusatzdatei: gehört zu einem passenden Hauptmodell.");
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

const features: [string, string, string[], (keyof ReportedCapabilities)?][] = [
  ['Bildeingabe (Vision)', 'vision', ['image-text-to-text', 'image-to-text', 'visual-question-answering'], 'vision'],
  ['Tool-Aufrufe', 'tools', ['tool-use', 'tool-calling', 'function-calling'], 'tools'],
  ['Reasoning', 'reasoning', ['reasoning', 'thinking'], 'reasoningControl'],
  ['JSON-Schema', 'tools', ['structured-output', 'structured-outputs', 'json-schema']],
  ['Audio-Eingabe', 'audio', ['audio-text-to-text', 'automatic-speech-recognition', 'audio-to-text', 'audio-to-audio', 'audio-classification'], 'audioInput'],
  ['Audio-Ausgabe', 'audio', ['text-to-audio', 'text-to-speech', 'audio-to-audio']],
];

export function capabilityBadges(
  pipeline?: string | null,
  tags?: string[] | null,
  evidence: { reported?: ReportedCapabilities | null; projector?: "available" | "configured" } = {},
): Badge[] {
  const all = new Set([pipeline, ...(tags ?? [])].filter((x): x is string => !!x).map(x => x.trim().toLowerCase()));
  return features.map(([name, tone, markers, serverProperty]) => {
    const reported = serverProperty ? evidence.reported?.[serverProperty] : undefined;
    if (typeof reported === "boolean") {
      const label = t(serverProperty === "reasoningControl" ? "Reasoning-Steuerung" : name);
      return {
        label: t(reported ? "{0}: Laut Server verfügbar" : "{0}: Laut Server nicht verfügbar", [label]),
        tone: reported ? tone : "warning",
        detail: serverProperty === "reasoningControl"
          ? t("Das Chat-Template meldet, ob sich der Denkmodus per API steuern lässt.")
          : t("Gemeldet vom geladenen Profil. Die Funktion wurde damit noch nicht praktisch getestet."),
      };
    }
    const found = markers.find(marker => all.has(marker));
    if (found) {
      return { label: t("{0}: Hub-Angabe", [t(name)]), tone,
        detail: t("Hugging-Face-Metadatum „{0}“; diese Funktion wurde am Server nicht getestet.", [found]) };
    }
    if (serverProperty === "vision" && evidence.projector) {
      return {
        label: t(evidence.projector === "configured" ? "Vision: Zusatzdatei zugeordnet" : "Vision: Zusatzdatei angeboten"),
        tone: "vision",
        detail: t("Die mmproj-Datei ist ein Hinweis. Ob sie zur Modellvariante passt und Bildeingaben funktionieren, muss geprüft werden."),
      };
    }
    return {
      label: t("{0}: Unbekannt", [t(name)]),
      tone: "unknown",
      detail: t("Keine verlässliche Angabe zur Fähigkeit vorhanden."),
    };
  });
}
