import {invoke} from "@tauri-apps/api/core";
import {useEffect, useState} from "react";
import {t} from "./language";
import fields from "../network/runtime-profile-settings.json";

type Field = keyof typeof fields;
export type RuntimeTuning = Partial<Record<Field, string | number | boolean>>;
export type RuntimeOptions = {
  available: boolean;
  fields: Field[];
  loadModes?: string[];
  cacheTypeK?: string[];
  cacheTypeV?: string[];
  speculativeTypes?: string[];
};

export function useRuntimeOptions(serverRoot: string, gpuSlot: number) {
  const key = JSON.stringify([serverRoot, gpuSlot]);
  const [response, setResponse] = useState<{key:string; options:RuntimeOptions|null}>();
  useEffect(()=>{
    if (!serverRoot) return;
    let active = true;
    void invoke<RuntimeOptions>("get_profile_runtime_options",{serverRoot,gpuSlot}).then(
      options=>{ if (active) setResponse({key,options:options ?? null}); },
      ()=>{ if (active) setResponse({key,options:null}); },
    );
    return ()=>{ active = false; };
  },[key,serverRoot,gpuSlot]);
  return response?.key === key ? response.options : undefined;
}

const fieldLabels: Record<Field,string> = {
  cpuFfnLayers:"Dichte FFN-Schichten auf der CPU",
  cpuMoeLayers:"MoE-Schichten mit Experten auf der CPU",
  allExpertsOnCpu:"Alle MoE-Experten auf der CPU",
  expertCacheMiB:"MoE-Expertencache im VRAM (MiB)",
  expertCacheCpuShare:"CPU-Anteil bei MoE-Cache-Fehltreffern (0–1)",
  tensorOverride:"Tensor-Zuordnung (Muster=Puffer)",
  threads:"CPU-Threads für die Ausgabe",
  promptThreads:"CPU-Threads für die Eingabe",
  batchSize:"Logische Batch-Größe",
  microBatchSize:"Physische Batch-Größe",
  lazyMode:"Geeignete Tensoren bei Bedarf lesen",
  extraShard:"Externe GGUF-Gewichte (PLE)",
  speculativeType:"Methode für spekulatives Decoding",
  draftModel:"GGUF-Entwurfsmodell",
  draftMaxTokens:"Maximale Entwurfs-Tokens",
};

const choiceLabels: Record<string,string> = {
  auto:"Automatisch", on:"An", off:"Aus", "true":"An", "false":"Aus", none:"Aus",
  "draft-simple":"Separates Entwurfsmodell", "draft-mtp":"Multi-Token Prediction (MTP)",
};

export function RuntimeProfileSettings({options, tuning, disabled, moe, onChange}: {
  options: RuntimeOptions | null | undefined;
  tuning: RuntimeTuning;
  disabled: boolean;
  moe: boolean | undefined;
  onChange: (value: RuntimeTuning) => void;
}) {
  const available = options?.fields ?? [];
  const shown = (name:Field) => available.includes(name) || tuning[name]!=null;
  const update = (name:Field,value:RuntimeTuning[Field])=>{
    const next = {...tuning};
    if (value === undefined) delete next[name];
    else next[name] = value;
    onChange(next);
  };
  const control = (name:Field)=>{
    if (!shown(name)) return null;
    const spec = fields[name];
    const label = t(fieldLabels[name]);
    const saved = tuning[name];
    const supported = available.includes(name);
    const values = spec.type==="boolean" ? ["true","false"]
      : name==="speculativeType" && "values" in spec ? spec.values.filter(item=>options?.speculativeTypes?.includes(item))
      : "values" in spec ? spec.values : undefined;
    const layout = name==="extraShard" || name==="draftModel" ? " settings-wide"
      : name==="speculativeType" || name==="tensorOverride" ? " settings-row-start" : "";
    return <label className={"field" + layout} key={name}>{label}
      {values ? <select aria-label={label} value={saved == null?"":String(saved)} disabled={disabled}
        onChange={event=>{const value=event.target.value;update(name,value===""?undefined:spec.type==="boolean"?value==="true":value);}}>
        <option value="">{t("Modell-/Serverstandard")}</option>
        {saved!=null && (!supported || !values.includes(String(saved))) &&
          <option value={String(saved)} disabled>{String(saved)}</option>}
        {supported && values.map(value=><option key={value} value={value}>{choiceLabels[value]?t(choiceLabels[value]):value}</option>)}
      </select> : "minimum" in spec ?
        <input aria-label={label} type="number" min={spec.minimum} max={spec.maximum} step={spec.type==="integer"?1:"any"}
          value={typeof saved==="number"?saved:""} placeholder={t("Modell-/Serverstandard")} disabled={disabled}
          onChange={event=>update(name,event.target.value===""?undefined:event.target.valueAsNumber)}/> :
        <input aria-label={label} value={typeof saved==="string"?saved:""} disabled={disabled} maxLength={"maxLength" in spec?spec.maxLength:undefined}
          onChange={event=>update(name,event.target.value || undefined)}/>}
      {!supported && <small>{t("Mit der gewählten Laufzeit nicht bestätigt.")}</small>}
    </label>;
  };

  const moeFields = ["cpuMoeLayers","allExpertsOnCpu","expertCacheMiB","expertCacheCpuShare"] as const;
  return <>
    <h3>{t("Backend und Modellgewichte")}</h3>
    {!options?.available && <p className="hint" role="status">{t(options===undefined
      ? "Laufzeitoptionen werden gelesen …"
      : "Laufzeitoptionen sind erst mit installierter Laufzeit verfügbar.")}</p>}
    <div className="settings-grid">
      {moe!==true && control("cpuFfnLayers")}
      {moeFields.map(name=>(moe===true || tuning[name]!=null) && control(name))}
      {control("tensorOverride")}
      {control("lazyMode")}
      {(["threads","promptThreads","batchSize","microBatchSize"] as const).map(control)}
      {control("extraShard")}
      {control("speculativeType")}
      {tuning.speculativeType && tuning.speculativeType!=="none" && control("draftMaxTokens")}
      {(tuning.speculativeType==="draft-simple" || tuning.speculativeType==="draft-mtp" || tuning.draftModel!=null) && control("draftModel")}
    </div>
    {shown("extraShard") && <p className="hint">{t("Zusatzdateien müssen zum selben Modell gehören. Gib vollständige GGUF-Pfade an. Trenne mehrere PLE-Dateien mit Kommas.")}</p>}
  </>;
}
