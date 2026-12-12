import {StrataProfileSettings, type StrataSettings} from "./StrataProfileSettings";
import { getAppLanguage, t } from "./language";
import contextSettings from "../network/context-settings.json";
import { useEffect, useRef, useState } from "react";
import { Settings, X } from "lucide-react";
import { gpuLabel, gpuSlot, type GpuWorker } from "./GpuSettings";
import {CacheLimitSelect, profileCachePresets, ramCachePresets} from "./CacheLimitSelect";
import {reasoningLabel, type ProfileReasoning, type ReasoningValue} from "./catalog";
import { ProfilePresets } from "./ProfilePresets";
import { RuntimeProfileSettings, useRuntimeOptions, type RuntimeTuning } from "./RuntimeProfileSettings";

export type ProfileSettings = {gpuSlot?:number|null;context:number;gpuLayers:string;temperature:number|null;maxTokens:number|null;reasoning:string|null;flashAttention:string|null;projector:string|null;
  reasoningDefault?: ReasoningValue | null;
  topP: number | null;
  topK: number | null;
  minP: number | null;
  repeatPenalty: number | null;
  seed: number | null;
  cacheTypeK: string | null;
  cacheTypeV: string | null;
  promptCacheMib: number | null;
  savePromptCache: boolean | null;
  promptCacheDiskMib: number | null;
  fitTargetMib: number | null;
  ramBudgetMib: number | null;
  loadMode: string | null;
  tuning?: RuntimeTuning;
  strata?: StrataSettings | null;
  gpuSplit?: Record<number,number> | null;
};
export type DraftPackProgress = { stage:"checking"|"downloading"|"packing"; completed?:number; total?:number };
type Props = {serverRoot:string;offline?:boolean;gpuChoices?:GpuWorker[];sharedGpuChoices?:GpuWorker[];id:string;original:ProfileSettings;draft:ProfileSettings;busy:boolean;error:string;draftProgress?:DraftPackProgress|null;projectors:string[];modelContext:number|null;loadedContext:number|null;visionLikely:boolean;moe?:boolean;reasoningCapability?:ProfileReasoning;cachePath?:string|null;onChange:(settings:ProfileSettings)=>void;onSave:()=>void;onClose:()=>void};

const loadModeLabels: Record<string,string> = {
  auto:"Automatisch", mmap:"Direkt aus Modelldatei (mmap)", none:"Datei vollständig laden",
  mlock:"Im Arbeitsspeicher halten (mlock)", "mmap+mlock":"mmap und im Arbeitsspeicher halten", dio:"Direkt-I/O (wenn verfügbar)",
};

function SamplingNumber({label, hint, value, min, max, step, disabled, onChange}: {
  label: string; hint: string; value: number | null; min: number; max: number; step: number;
  disabled: boolean; onChange: (value: number | null) => void;
}) {
  return <label className="field">
    {t(label)}
    <input aria-label={t(label)} type="number" min={min} max={max} step={step} disabled={disabled}
      placeholder={t("Modell-/Serverstandard")} value={value ?? ""}
      onChange={event => onChange(event.target.value === "" ? null : event.target.valueAsNumber)} />
    <small>{t(hint)}</small>
  </label>;
}

export function ModelSettingsDialog({serverRoot,offline,id,original,draft,busy,error,draftProgress,projectors,modelContext,loadedContext,visionLikely,moe,reasoningCapability,gpuChoices,sharedGpuChoices,cachePath,onChange,onSave,onClose}:Props){
 const ref=useRef<HTMLDialogElement>(null);const previousFocus=useRef<HTMLElement|null>(null);
 const [showVision,setShowVision]=useState(visionLikely||!!draft.projector);
 const [cacheControls,setCacheControls]=useState(0);
 const selectedSlot=draft.gpuSlot??gpuChoices?.[0]?.slot??1;
 const runtime=useRuntimeOptions(draft.strata ? "" : serverRoot,selectedSlot);
 const sharedSlots=sharedGpuChoices?.map(gpuSlot)??[];
 const split=draft.gpuSplit && Object.keys(draft.gpuSplit).length===sharedSlots.length &&
   sharedSlots.every(slot=>draft.gpuSplit?.[slot]!=null) ? draft.gpuSplit : null;
 const loadModes=runtime?.loadModes?.filter(mode=>mode in loadModeLabels) ?? ["mmap"];
 useEffect(()=>{previousFocus.current=document.activeElement instanceof HTMLElement?document.activeElement:null;const d=ref.current;if(d){if(typeof d.showModal==="function")d.showModal();else d.setAttribute("open","")}return()=>{if(d?.open&&typeof d.close==="function")d.close();previousFocus.current?.focus()}},[]);
 const set=(change:Partial<ProfileSettings>)=>onChange({...draft,...change});
 const gpu=["auto","all","0"].includes(draft.gpuLayers)?draft.gpuLayers:"custom";
 const [manualMemory, setManualMemory] = useState(gpu !== "auto" || draft.fitTargetMib != null || draft.ramBudgetMib != null);
 const toMib = (value: number | null) => value === null ? null : Math.round(value * 1024);
 const toGib = (value: number | null | undefined) => value == null ? null : value / 1024;
 const labeledContext=/(?:^|[-_])(\d+)k(?:$|[-_])/i.exec(id);const namedSize=labeledContext?Number(labeledContext[1])*1024:null;
 const contextValue = draft.strata ? draft.strata.context ?? 0 : draft.context;
 const draftProgressLabel = draftProgress ? t({
   downloading:"DFlash2-Paket wird heruntergeladen …",
   packing:"DFlash2-Paket wird vorbereitet …",
   checking:"DFlash2-Paket wird geprüft …",
 }[draftProgress.stage]) : undefined;
 const contextMismatch=namedSize!==null&&contextValue!==namedSize;
 const aboveModelContext = (size:number) => modelContext != null && modelContext > 0 && size > modelContext;
 const updateContext = (context:number) => draft.strata
   ? set({strata:{...draft.strata,context:context || undefined}})
   : set({context});
 const formatTokens = (tokens: number) => tokens.toLocaleString(getAppLanguage() === "en" ? "en-US" : "de-DE");
 const projectorOptions=[...new Set([...projectors,...(draft.projector?[draft.projector]:[])])];
 const reasoningOptions = reasoningCapability && "parameter" in reasoningCapability ? reasoningCapability.options ?? [] : [];
 const savedReasoning = draft.reasoningDefault;
 const cacheMode = draft.cacheTypeK === "q8_0" && draft.cacheTypeV === "q8_0" ? "q8"
   : draft.cacheTypeK || draft.cacheTypeV ? "custom" : "";
 const reset=()=>{
   if (draft.strata) {
     set({strata:{runConfig:draft.strata.runConfig,env:{},options:{}}});
     return;
   }
   setManualMemory(false);
   setCacheControls(previous=>previous+1);
   set({context:0,gpuLayers:"auto",temperature:null,maxTokens:null,reasoning:null,reasoningDefault:null,flashAttention:null,
     topP:null,topK:null,minP:null,repeatPenalty:null,seed:null,cacheTypeK:null,cacheTypeV:null,
     fitTargetMib:null,ramBudgetMib:null,loadMode:null,promptCacheMib:null,savePromptCache:null,promptCacheDiskMib:null,
     ...(draft.gpuSplit && {gpuSplit:null}),
     ...(draft.tuning && {tuning:draft.tuning.extraShard ? {extraShard:draft.tuning.extraShard} : {}})});
 };
 return <dialog ref={ref} className="model-modal" aria-labelledby="settings-title" aria-describedby="settings-description" onCancel={e=>{e.preventDefault();if(!busy)onClose()}}>
  <div className="modal-head"><div className="modal-title-icon"><Settings size={19}/></div><div><div className="eyebrow">{t("MODELLPROFIL")}</div><h2 id="settings-title">{t("Modelleinstellungen")}</h2><div className="modal-model">{id}</div></div><button type="button" className="icon-button modal-close" aria-label={t("Modelleinstellungen schließen")} disabled={busy} onClick={onClose}><X size={19}/></button></div>
  <div className="modal-scroll"><p id="settings-description">{t("Die Werte gelten für diese API-Modell-ID. Andere Profile derselben Datei bleiben unverändert.")}</p>
   {error&&<div className="alert" role="alert">{error}</div>}
   <div className="field"><span>{t("Laufzeit")}</span><b>{draft.strata ? "Strata" : "llama.cpp"}</b></div>
   {!draft.strata && <ProfilePresets serverRoot={serverRoot} id={id} draft={draft} busy={busy} defaultGpuSlot={selectedSlot} onApply={set}/>}
   <h3>{t("Modell laden")}</h3><div className="settings-grid">
    <div className={draft.strata ? "field settings-wide" : "field"}>
      <label htmlFor="profile-context">{t("Kontextgröße in Token")}</label>
      <input id="profile-context" type="number" min={0} max={contextSettings.maximum} step={512} value={contextValue}
        disabled={busy} onChange={e=>updateContext(Number(e.target.value))}/>
      <div className="buttons context-presets" role="group" aria-label={t("Kontext-Schnellauswahl")}>
        {contextSettings.presets.map(size => <button type="button" className="button" key={size}
          aria-pressed={contextValue === size} data-above-model={aboveModelContext(size) || undefined}
          aria-describedby={aboveModelContext(size) ? "profile-context-preset-hint" : undefined}
          title={size ? t("{0} Token", [formatTokens(size)]) : undefined} disabled={busy} onClick={() => updateContext(size)}>
          {size === 1048576 ? t("1 Mio.") : size ? (size / 1024) + "K" : t("Standard")}
        </button>)}
      </div>
      <small>{t("Platz für Eingabe, Chatverlauf und Ausgabe zusammen. Größere Werte brauchen mehr Speicher. 0 übernimmt den Standard.")}</small>
      {modelContext != null && <small>{t("Modellangabe: {0} Token.", [formatTokens(modelContext)])}</small>}
      {aboveModelContext(contextSettings.maximum) && <small id="profile-context-preset-hint">
        {t("Gestrichelte Stufen liegen über der Modellangabe. Ob sie funktionieren, hängt von der Laufzeit und dem verfügbaren Speicher ab.")}
      </small>}
      {loadedContext != null && <small>{t("Aktuell geladen: {0} Token.", [formatTokens(loadedContext)])}</small>}
    </div>
    {!draft.strata && !!gpuChoices?.length && <label className="field">{t("Grafikkarte für dieses Profil")}
      <select value={selectedSlot} disabled={busy} onChange={event=>set({gpuSlot:Number(event.target.value)})}>
        {!gpuChoices.some((worker,index)=>gpuSlot(worker,index)===selectedSlot) &&
          <option value={selectedSlot} disabled>{t("GPU {0}",[selectedSlot])} · {t("Nicht verfügbar")}</option>}
        {gpuChoices.map((worker,index)=><option key={worker.device} value={gpuSlot(worker,index)}>{t("GPU {0}",[gpuSlot(worker,index)])} · {gpuLabel(worker.backend)} · {worker.device}</option>)}
      </select>
      <small>{t("Dieses Profil läuft auf der gewählten GPU. Die API-Modell-ID bleibt gleich.")}</small>
    </label>}
   </div>
   {draft.strata ? <StrataProfileSettings serverRoot={serverRoot} value={draft.strata} disabled={busy} onChange={strata=>set({strata})}/> : <>
   <h3>{t("Speicher")}</h3>
   <div className="settings-grid">
    <label className="field">{t("Speicherverwaltung")}
      <select aria-label={t("Speicherverwaltung")} value={manualMemory?"manual":"auto"} disabled={busy}
        onChange={event=>{
          const manual=event.target.value==="manual";
          setManualMemory(manual);
          if (!manual) set({gpuLayers:"auto",fitTargetMib:null,ramBudgetMib:null});
        }}>
        <option value="auto">{t("Automatisch (GPU + RAM)")}</option>
        <option value="manual">{t("Manuell")}</option>
      </select>
      <small>{t("llama.cpp verteilt die Rechenblöcke beim Laden. Die GPU übernimmt so viel wie möglich, den übrigen Teil berechnet die CPU mit normalem RAM.")}</small>
    </label>
    <label className="field">{t("Dateizugriff")}
      <select aria-label={t("Dateizugriff")} value={draft.loadMode ?? ""} disabled={busy}
        onChange={event=>set({loadMode:event.target.value || null})}>
        <option value="">{t("Modell-/Serverstandard")}</option>
        {loadModes.map(mode=><option key={mode} value={mode}>{t(loadModeLabels[mode])}</option>)}
        {draft.loadMode && !loadModes.includes(draft.loadMode) &&
          <option value={draft.loadMode} disabled>{t("Vorhandene benutzerdefinierte Einstellung")}</option>}
      </select>
      <small>{t("Die vorhandene GGUF-Datei bleibt die Quelle. Kontext und Rechenpuffer belegen weiterhin RAM oder VRAM.")}</small>
    </label>
    {manualMemory && <>
      <SamplingNumber label="VRAM freihalten (GiB)"
        hint="Reserve pro Grafikkarte, etwa für Windows und andere Anwendungen. Gilt bei automatischer GPU-Aufteilung."
        value={toGib(draft.fitTargetMib)} min={0} max={1024} step={0.125} disabled={busy||gpu!=="auto"}
        onChange={value=>set({fitTargetMib:toMib(value)})}/>
      <SamplingNumber label="RAM-Budget (GiB)"
        hint="Ladegrenze für den geschätzten Arbeitsspeicherbedarf. Leer übernimmt den Standard."
        value={toGib(draft.ramBudgetMib)} min={0.125} max={1024} step={0.125} disabled={busy}
        onChange={value=>set({ramBudgetMib:toMib(value)})}/>
    </>}
    <CacheLimitSelect key={"ram-"+cacheControls} label={t("Prompt-Cache im RAM")}
      value={draft.promptCacheMib ?? null} presets={ramCachePresets} disabled={busy} standard
      onChange={promptCacheMib=>set({promptCacheMib})}/>
    <label className="toggle-row profile-cache-toggle">
      <input type="checkbox" checked={!!draft.savePromptCache} disabled={busy}
        onChange={event=>set({savePromptCache:event.currentTarget.checked || null})}/>
      {t("Cache beim Modellwechsel sichern")}
    </label>
    {draft.savePromptCache && <>
      <CacheLimitSelect key={"disk-"+cacheControls} label={t("Dateilimit für diesen Cache")}
        value={draft.promptCacheDiskMib ?? 1024} presets={profileCachePresets} disabled={busy}
        onChange={promptCacheDiskMib=>set({promptCacheDiskMib})}/>
      <div className="settings-wide">
        <p className="hint">{t("Speicherort des Caches")}: {cachePath ?? t("Neben der Modelldatei")}</p>
        <p className="hint">{t("Die Cache-Datei enthält berechneten Chatkontext.")}</p>
      </div>
    </>}
   </div>
   {contextMismatch&&<div className="modal-warning">{t("Die API-ID enthält")}{" "}{labeledContext?.[1]}{t("K, der gewählte Kontext ist")}{" "}{draft.context===0?t("der Modell-/Serverstandard"):t("{0} Token", [formatTokens(draft.context)])}{t(". Die ID bleibt unverändert.")}</div>}
   {draft.context===0&&<p className="hint">{t("Der Modellstandard kann groß sein und mehr Speicher benötigen, als verfügbar ist.")}</p>}
   {(showVision||draft.projector)&&<label className="field">{t("Vision-Zusatzdatei")}<select aria-label={t("Vision-Zusatzdatei")} value={draft.projector??""} disabled={busy} onChange={e=>set({projector:e.target.value||null})}><option value="">{t("Kein eigener Profileintrag")}</option>{projectorOptions.map(path=><option key={path} value={path}>{path}</option>)}</select><small>{t("Nur eine zum Modell passende mmproj-Datei auswählen. Die Kompatibilität wird nicht automatisch bestätigt.")}</small></label>}
   <h3>{t("Antwortverhalten")}</h3><p>{t("Diese Werte gelten als Vorgaben. Nemory kann unterstützte Werte pro Anfrage überschreiben und steuert Reasoning selbst.")}</p>
   <div className="settings-grid"><label className="field">{t("Temperatur")}<input aria-label={t("Temperatur")} type="number" min={0} max={5} step={0.1} placeholder={t("Modell-/Serverstandard")} value={draft.temperature??""} disabled={busy} onChange={e=>set({temperature:e.target.value===""?null:Number(e.target.value)})}/><small>{t("Leer = Modell-/Serverstandard. Niedrige Werte ergeben meist weniger zufällige Antworten.")}</small></label>
    <label className="field">{t("Maximale Antwortlänge")}<input aria-label={t("Maximale Antwortlänge")} type="number" min={-1} max={1048576} step={1} placeholder={t("Modell-/Serverstandard")} value={draft.maxTokens??""} disabled={busy} onChange={e=>set({maxTokens:e.target.value===""?null:Number(e.target.value)})}/><small>{t("Token; leer = Standard, -1 = kein festes Profil-Limit, 0 = keine Ausgabe.")}</small></label>
    {reasoningCapability !== undefined && <label className="field">{t("Nachdenken (Reasoning)")}
      <select aria-label={t("Nachdenken (Reasoning)")} value={savedReasoning == null ? "" : JSON.stringify(savedReasoning)} disabled={busy}
        onChange={e=>set({reasoningDefault: reasoningOptions.find(option=>JSON.stringify(option)===e.target.value) ?? null})}>
        <option value="">{t("Automatisch")}</option>
        {savedReasoning != null && !reasoningOptions.includes(savedReasoning) && <option value={JSON.stringify(savedReasoning)} disabled>{reasoningLabel(savedReasoning)} · {t("Über NMS nicht auswählbar")}</option>}
        {reasoningOptions.map(option=><option key={JSON.stringify(option)} value={JSON.stringify(option)}>{reasoningLabel(option)}</option>)}
      </select>
      <small>{reasoningOptions.length ? t("Die API-Anfrage hat Vorrang. Automatisch übernimmt den Modellstandard, wenn die Anfrage keine Stufe angibt.")
        : t(reasoningCapability === false ? "Nicht unterstützt" : reasoningCapability ? ("mode" in reasoningCapability ? "Fest aktiv" : "Über NMS nicht auswählbar") : "Über NMS nicht auswählbar")}</small>
    </label>}
    <SamplingNumber label="Top-P" hint="Kleinere Werte begrenzen die Auswahl auf wahrscheinlichere nächste Textbausteine."
      value={draft.topP} min={0} max={1} step={0.01} disabled={busy} onChange={topP=>set({topP})}/>
    <SamplingNumber label="Wiederholungsstrafe" hint="Bei 1 ist die Strafe aus. Höhere Werte dämpfen Wiederholungen."
      value={draft.repeatPenalty} min={0.01} max={5} step={0.01} disabled={busy} onChange={repeatPenalty=>set({repeatPenalty})}/>
   </div>
   <details className="settings-advanced"><summary>{t("Erweitert")}</summary>
     {sharedSlots.length>1 && <>
       <h3>{t("Modellaufteilung")}</h3>
       <div className="settings-grid">
         <label className="field">{t("Verteilung auf die Grafikkarten")}
           <select value={split?"manual":"auto"} disabled={busy} onChange={event=>
             set({gpuSplit:event.target.value==="manual"?Object.fromEntries(sharedSlots.map(slot=>[slot,100])):null})}>
             <option value="auto">{t("Automatisch")}</option>
             <option value="manual">{t("Manuelles Verhältnis")}</option>
           </select>
           <small>{t("Die Werte sind relative Anteile pro Karte.")}</small>
         </label>
         {split&&sharedSlots.map(slot=><SamplingNumber key={slot} label={t("Anteil für GPU {0}",[slot])}
           hint="" min={1} max={1000} step={1} disabled={busy} value={split[slot]}
           onChange={value=>set({gpuSplit:{...split,[slot]:value??0}})}/>)}
       </div>
     </>}
     <div className="settings-grid">
       {manualMemory && <label className="field">{t("GPU-Nutzung")}
         <select aria-label={t("GPU-Nutzung")} value={gpu} disabled={busy}
           onChange={event=>{
             const mode=event.target.value;
             set(mode==="auto"?{gpuLayers:"auto"}:{gpuLayers:mode==="custom"?"1":mode,fitTargetMib:null});
           }}>
           <option value="auto">{t("Automatische GPU-Aufteilung")}</option>
           <option value="all">{t("Ganzes Modell auf der GPU")}</option>
           <option value="0">{t("Modell auf der CPU")}</option>
           <option value="custom">{t("GPU-Anteil selbst einstellen")}</option>
         </select>
         <small>{t("GPU-Offload bedeutet, dass ein Teil des Modells auf der Grafikkarte berechnet wird.")}</small>
       </label>}
       {manualMemory && gpu==="custom" && <SamplingNumber label="Rechenblöcke auf der GPU (GPU layers)"
         hint="Jeder Block ist ein Abschnitt des Modells. Mehr Blöcke auf der GPU brauchen mehr Grafikspeicher und machen die Ausgabe meist schneller."
         value={draft.gpuLayers===""?null:Number(draft.gpuLayers)} min={1} max={999} step={1} disabled={busy}
         onChange={value=>set({gpuLayers:value==null?"":String(value)})}/>}
       <label className="field settings-row-start">{t("Kontextspeicher (KV-Cache)")}
         <select aria-label={t("Kontextspeicher (KV-Cache)")} value={cacheMode} disabled={busy}
           onChange={e=>{const value=e.target.value==="q8"?"q8_0":null;set({cacheTypeK:value,cacheTypeV:value});}}>
           <option value="">{t("Modell-/Serverstandard")}</option>
           <option value="q8">{t("Speichersparend (Q8)")}</option>
           {cacheMode==="custom" && <option value="custom" disabled>{t("Vorhandene benutzerdefinierte Einstellung")}</option>}
         </select>
         <small>{t("Q8 spart Speicher für den Kontext. Dafür muss Flash Attention auf Standard, Automatisch oder An stehen.")}</small>
       </label><label className="field">Flash Attention<select aria-label="Flash Attention" value={draft.flashAttention??""} disabled={busy} onChange={e=>set({flashAttention:e.target.value||null})}><option value="">{t("Modell-/Serverstandard")}</option><option value="auto">{t("Automatisch")}</option><option value="on">{t("An")}</option><option value="off">{t("Aus")}</option></select><small>{t("Kann Speicherbedarf und Geschwindigkeit beeinflussen; Unterstützung hängt vom Modell ab.")}</small></label>
       {(["cacheTypeK","cacheTypeV"] as const).map(field=>{
         const types=runtime?.[field];
         if (!types?.length) return null;
         const label=t(field==="cacheTypeK"?"KV-Cache für Schlüssel (K)":"KV-Cache für Werte (V)");
         const value=draft[field]??"";
         return <label className={"field" + (field==="cacheTypeK" ? " settings-row-start" : "")} key={field}>{label}
           <select aria-label={label} value={value} disabled={busy} onChange={event=>set({[field]:event.target.value || null})}>
             <option value="">{t("Modell-/Serverstandard")}</option>
             {value&&!types.includes(value)&&<option value={value} disabled>{value}</option>}
             {types.map(kind=><option value={kind} key={kind}>{kind}</option>)}
           </select>
         </label>;
       })}
     </div>
     <div className="settings-grid">
       <SamplingNumber label="Top-K" hint="Begrenzt die Anzahl wahrscheinlicher Fortsetzungen. 0 schaltet Top-K aus."
         value={draft.topK} min={-1} max={2147483647} step={1} disabled={busy} onChange={topK=>set({topK})}/>
       <SamplingNumber label="Min-P" hint="Verwirft sehr unwahrscheinliche Fortsetzungen. 0 schaltet Min-P aus."
         value={draft.minP} min={0} max={1} step={0.01} disabled={busy} onChange={minP=>set({minP})}/>
       <SamplingNumber label="Zufallsstartwert (Seed)" hint="Für vergleichbare Durchläufe. Leer oder -1 verwendet einen zufälligen Startwert."
         value={draft.seed} min={-1} max={2147483647} step={1} disabled={busy} onChange={seed=>set({seed})}/>
     </div>
     <RuntimeProfileSettings options={runtime} tuning={draft.tuning??{}} disabled={busy} moe={moe} onChange={tuning=>set({tuning})}/>
     {!showVision&&!draft.projector&&<button type="button" className="text-button" onClick={()=>setShowVision(true)}>{t("Vision-Zusatzdatei konfigurieren")}</button>}</details>
   </>}
   <p className="modal-note">{t(offline?"Die Einstellungen werden beim nächsten Serverstart übernommen.":"Beim Speichern wird nur dieses Profil aktualisiert. Ist es geladen, wird es entladen und verwendet beim nächsten Laden die neuen Einstellungen. Laufende Anfragen an dieses Profil müssen zuerst abgeschlossen sein.")}</p><p className="hint">{t("„Auf Modell-/Serverstandard setzen“ setzt Kontext und GPU-Nutzung auf Standard und entfernt eigene Vorgaben für Antworten, Kontextspeicher und Flash Attention. Die Vision-Datei bleibt zugeordnet. Mit „Speichern“ wird die Änderung übernommen.")}</p>
   {JSON.stringify(draft)!==JSON.stringify(original)&&<p className="hint">{t("Nicht gespeicherte Änderungen.")}</p>}
   {busy&&!draftProgress&&<p role="status">{t("Einstellungen werden übernommen …")}</p>}
  </div>
  {draftProgress && <div className="runtime-install-progress model-draft-progress">
    <p role="status">{draftProgressLabel}</p>
    <progress aria-label={draftProgressLabel} max={draftProgress.total}
      value={draftProgress.stage==="downloading" ? draftProgress.completed : undefined}/>
  </div>}
  <div className="modal-actions"><button type="button" className="text-button reset-settings" disabled={busy} onClick={reset}>{t("Auf Modell-/Serverstandard setzen")}</button><span/><button type="button" className="button" disabled={busy} onClick={onClose}>{t("Abbrechen")}</button><button type="button" className="primary" disabled={busy} onClick={onSave}>{t("Speichern")}</button></div>
 </dialog>
}
