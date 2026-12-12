import serverFields from "../network/strata-profile-settings.json";
import {invoke} from "@tauri-apps/api/core";
import {useEffect, useId, useState} from "react";
import {getAppLanguage,t} from "./language";
type Registry = {
  release: string | null;
  limited: boolean;
  settings: {name: string; type: string; status: string; backends: string[]; default: string | null; docs: string | null}[];
};

export type StrataSettings = {
  runConfig: string;
  context?: number;
  parallel?: number;
  vision?: "off" | "on" | "gpu" | "cpu";
  env: Record<string, string>;
  options: Record<string, string>;
  server?: Record<string, string | boolean | number>;
};

const common = [
  {key:"kv", label:"Strata KV-Cache", options:["int8", "q4_0", "k8v4", "fp16"],
    hint:"Speicherformat für den bisherigen Kontext. Stärkere Komprimierung spart Speicher und kann die Genauigkeit beeinflussen."},
  {key:"expert-cache", label:"Expert-Cache", presets:["auto"],
    hint:"Legt bei Expertenmodellen die Zahl der Cache-Plätze auf der GPU fest. Auto nutzt den verfügbaren Grafikspeicher."},
  {key:"vram-reserve-mib", label:"VRAM-Reserve (MiB)", presets:["512","1024","1536","2048"],
    hint:"Grafikspeicher, den Strata für Windows und andere Programme freihalten soll."},
  {key:"ram-reserve-mib", label:"RAM-Reserve (MiB)", presets:["2048","4096","6144","8192"],
    hint:"Manuelle RAM-Reserve beim Laden. Ein eigener Wert hat Vorrang vor dem Ressourcenprofil."},
  {key:"prefill", label:"Prompt-Blöcke (Prefill)", presets:["auto","512","1024","2048","4096"],
    hint:"Legt fest, wie viele Eingabe-Token Strata auf einmal verarbeitet. Größere Blöcke können schneller sein und mehr Speicher benötigen."},
  {key:"kv-resident", label:"KV-Cache im VRAM", presets:["8192","16384","32768"],
    hint:"Legt beim KV-Streaming fest, wie viele Kontext-Token im Grafikspeicher bleiben."},
  {key:"spec", label:"Drafting-Schritte", presets:["2","3","4","5","6"],
    hint:"Legt fest, wie viele Token ein aktiver Drafter pro Schritt vorschlagen darf. Das beste Ergebnis hängt vom Modell und der GPU ab."},
  {key:"spec-min-p", label:"Drafting-Mindestwahrscheinlichkeit", presets:["0.3","0.5","0.7"],
    hint:"Mindestwahrscheinlichkeit für vorgeschlagene Tokens bei unterstützten MTP-Modellen."},
] as const;

const choiceLabels: Record<string,string> = {
  model:"Modellstandard", on_request:"Nur auf Anfrage", start:"Anfang", end:"Ende",
  off:"Aus", low:"Niedrig", high:"Hoch", xhigh:"Sehr hoch",
};
type DraftMode = "" | "auto" | "mtp" | "dflash2" | "off";
type ProfileFeatures = {
  family:string|null; controlVersion:string|null; vision:boolean; visionDevice?:boolean; mtp:boolean; dflash2?:boolean; dflash2Supported?:boolean; loop:boolean; effort:boolean;
  nativeQwen4?:boolean; resourceProfiles?:boolean; defaults:Record<string,string|number|null>; serverDefaults?:StrataSettings["server"];
};

type MemoryEstimate = {
  context:number; vramGiB:number; ramGiB:number; freeVramGiB:number; freeRamGiB:number;
  ssd:boolean; pleGiB:number; aboveRuntimeLimit:boolean;
};

export function StrataProfileSettings({serverRoot, value, disabled, onChange}: {
  serverRoot: string;
  value: StrataSettings;
  disabled: boolean;
  onChange: (value: StrataSettings) => void;
}) {
  const fieldId = useId();
  const [query, setQuery] = useState("");
  const [registry, setRegistry] = useState<{root:string; query:string; result:Registry|null}>();
  const [advancedOpen,setAdvancedOpen] = useState(false);
  const [capabilities,setCapabilities]=useState<{path:string; root:string; features:ProfileFeatures|null}>();
  const features=capabilities?.path===value.runConfig && capabilities.root===serverRoot ? capabilities.features : null;
  useEffect(()=>{
    if (!value.runConfig || !serverRoot) return;
    let active = true;
    const timer=setTimeout(()=>{
      const finish=(features:ProfileFeatures|null)=>{
        if(active)setCapabilities({path:value.runConfig,root:serverRoot,features});
      };
      void invoke<ProfileFeatures>("strata_profile_features",{serverRoot,runConfig:value.runConfig}).then(finish,()=>finish(null));
    },250);
    return ()=>{active=false;clearTimeout(timer);};
  },[value.runConfig,serverRoot]);
  const needle = query.trim().toUpperCase();
  const result = registry?.root===serverRoot && registry.query===needle ? registry.result : undefined;
  useEffect(() => {
    if (!advancedOpen || needle.length<2) return;
    let active = true;
    const timer=setTimeout(()=>{
      const finish=(result:Registry|null)=>{if(active)setRegistry({root:serverRoot,query:needle,result});};
      void invoke<Registry>("search_strata_settings",{serverRoot,query:needle}).then(finish,()=>finish(null));
    },250);
    return () => {active = false;clearTimeout(timer);};
  }, [advancedOpen,needle,serverRoot]);
  const [name, setName] = useState("");
  const legacyMtp = value.server?.mtp;
  const canDflash2 = features?.dflash2Supported ?? features?.dflash2;
  const memoryQuery = JSON.stringify(value);
  const [memory, setMemory] = useState<{root:string; query:string; estimate:MemoryEstimate|null}>();
  const preview = memory?.root === serverRoot && memory.query === memoryQuery ? memory.estimate : undefined;
  const canEstimate = features?.resourceProfiles === true;
  useEffect(() => {
    if (!canEstimate || disabled) return;
    let active = true;
    const timer = setTimeout(() => {
      const finish = (estimate:MemoryEstimate|null) => {
        if (active) setMemory({root:serverRoot, query:memoryQuery, estimate});
      };
      void invoke<MemoryEstimate>("estimate_strata_memory",{serverRoot,settings:JSON.parse(memoryQuery)})
        .then(finish, () => finish(null));
    }, 350);
    return () => {active = false; clearTimeout(timer);};
  }, [canEstimate,disabled,serverRoot,memoryQuery]);
  const format = (number:number, digits:number) => number.toLocaleString(getAppLanguage(),{maximumFractionDigits:digits});
  const savedDraftMode = value.server?.drafting;
  const draftMode = typeof savedDraftMode === "string" ? savedDraftMode : legacyMtp === true ? "mtp" : legacyMtp === false ? "off" : "";
  const setDraftMode = (mode:DraftMode) => {
    const server = {...value.server};
    delete server.mtp;
    if (mode) server.drafting=mode;
    else delete server.drafting;
    if (mode==="dflash2" && server.loop===true) server.loop=false;
    onChange({...value,server});
  };
  const resourceProfile = value.server?.resource_profile;
  const defaultLabel = (setting: string | number | boolean | null | undefined) => setting == null
    ? t("Profilstandard")
    : t("Standard ({0})",[typeof setting === "boolean" ? t(setting?"An":"Aus") : t(choiceLabels[String(setting)] ?? String(setting))]);
  const knownOptions = common.filter(field=>
    (field.key!=="ram-reserve-mib" || features?.resourceProfiles || Object.prototype.hasOwnProperty.call(value.options,field.key))
    && (!features?.nativeQwen4 || !["expert-cache","kv-resident","spec-min-p"].includes(field.key)));
  const edit = (group: "env" | "options", key: string, setting?: string) => {
    const next = {...value[group]};
    if (setting === undefined) delete next[key];
    else next[key] = setting;
    onChange({...value, [group]: next});
  };
  return <>
    <h3>Strata</h3>
    {features && <p className="hint">{[features.family,features.controlVersion ? t("Control {0}",[features.controlVersion]) : null].filter(Boolean).join(" · ")}</p>}
    {typeof features?.defaults.context === "number" && <p className="hint">{t("Kontext im Strata-Profilstandard · {0} Token",[
      features.defaults.context.toLocaleString(getAppLanguage()),
    ])}</p>}
    {canEstimate && <div className="access-card strata-memory-preview">
      <label className="toggle-row"><input type="checkbox" checked={value.server?.automatic_context === true}
        disabled={disabled} onChange={event => {
          const server = {...value.server};
          if (event.target.checked) server.automatic_context = true;
          else delete server.automatic_context;
          onChange({...value,server});
        }}/>{t(serverFields.automatic_context.label)}</label>
      <small>{t(serverFields.automatic_context.hint)}</small>
      <p><b>{t("Geschätzter Speicherbedarf vor dem Laden")}</b></p>
      {preview ? <>
        <p>{t("{0} Token · ca. {1} GiB VRAM · ca. {2} GiB RAM",[
          format(preview.context,0),format(preview.vramGiB,1),format(preview.ramGiB,1),
        ])}</p>
        <small>{t("Gerade frei: {0} GiB VRAM · {1} GiB RAM.",[format(preview.freeVramGiB,1),format(preview.freeRamGiB,1)])}</small>
        {preview.ssd && <p className="hint">{t("Bei diesem Speicherstand sind zusätzliche SSD-Zugriffe zu erwarten.")}</p>}
        {preview.pleGiB > 0 && <p className="hint">{t("PLE-Datei auf der SSD: {0} GiB.",[format(preview.pleGiB,1)])}</p>}
        {preview.aboveRuntimeLimit && <p className="hint">{t("Die gewählte Kontextgröße liegt über der Grenze dieser Strata-Engine.")}</p>}
      </> : <p className="hint">{t(preview === null ? "Strata-Speichervorschau konnte nicht berechnet werden." : "Wird geprüft …")}</p>}
    </div>}
    <div className="settings-grid">
      {(features?.resourceProfiles || resourceProfile) && <label className="field">{t("Ressourcenprofil")}
        <select aria-label={t("Ressourcenprofil")} value={typeof resourceProfile === "string" ? resourceProfile : ""} disabled={disabled}
          onChange={event=>{
            const server = {...value.server};
            if (event.target.value) server.resource_profile=event.target.value;
            else delete server.resource_profile;
            onChange({...value,server});
          }}>
          <option value="">{t("Profilstandard")}</option>
          <option value="work">{t("Platz für andere Programme")}</option>
          <option value="performance">{t("Volle Leistung")}</option>
        </select>
        <small>{t("Platz für andere Programme hält etwa 20 % des RAM frei. Volle Leistung hält 2 GiB frei. Strata nutzt den verfügbaren Grafikspeicher für den Expert-Cache.")}</small>
      </label>}
      <label className="field">{t("Vorausraten")}
        <select aria-label={t("Vorausraten")} aria-describedby={fieldId+"-drafting"} value={draftMode} disabled={disabled}
          onChange={event=>setDraftMode(event.target.value as DraftMode)}>
          <option value="">{t("Profilstandard")}</option>
          <option value="auto">{t("Automatisch")}</option>
          <option value="mtp" disabled={features?.mtp!==true}>MTP</option>
          <option value="dflash2" disabled={canDflash2!==true || (value.parallel ?? 1)>1}>DFlash2</option>
          <option value="off">{t("Aus")}</option>
        </select>
        <small id={fieldId+"-drafting"}>{t("MTP nutzt die Zusatzschicht des Modells. DFlash2 nutzt ein eigenes Draft-Paket. Beide können die Ausgabe beschleunigen.")}</small>
        {features?.mtp===false && <small>{t("Keine vorbereitete MTP-Zusatzdatei zugeordnet.")}</small>}
        {canDflash2===false && <small>{t("DFlash2 ist für dieses Strata-Profil nicht verfügbar.")}</small>}
        {canDflash2 && features?.dflash2===false && <small>{t("Beim Speichern lädt Nemory das DFlash2-Paket automatisch herunter, wenn es fehlt.")}</small>}
        {canDflash2 && (value.parallel ?? 1)>1 && <small>{t("Stelle für DFlash2 eine parallele Anfrage ein.")}</small>}
        {draftMode==="dflash2" && <small>{t("DFlash2 verwendet bei diesem Profil einen Anfrageplatz und schaltet Strata Loop aus.")}</small>}
      </label>
      <label className="field">{t("Parallele Anfragen")}
        <input type="number" min="1" max="64" list={fieldId+"-parallel"} aria-label={t("Parallele Anfragen")} aria-describedby={fieldId+"-parallel-help"}
          value={draftMode==="dflash2" ? 1 : value.parallel ?? ""} placeholder={defaultLabel(features?.defaults.parallel)}
          disabled={disabled || draftMode==="dflash2"}
          onChange={event => onChange({...value, parallel: event.target.value ? event.target.valueAsNumber : undefined})} />
        <datalist id={fieldId+"-parallel"}>{[1,2,4,8].map(slots=><option key={slots} value={slots}/>)}</datalist>
        <small id={fieldId+"-parallel-help"}>{t("Anzahl der Anfragen, die das Modell gleichzeitig verarbeitet. Zusätzliche Plätze brauchen mehr Speicher.")}</small>
      </label>
      <label className="field">Vision
        <select value={value.vision ?? ""} disabled={disabled}
          onChange={event => onChange({...value, vision: (event.target.value || undefined) as StrataSettings["vision"]})}>
          <option value="">{t("Modell-/Serverstandard")}</option>
          <option value="off">{t("Aus")}</option><option value="on" disabled={features?.vision!==true}>{t("An")}</option>
          {(features?.visionDevice || value.vision === "cpu") && <option value="cpu">{t("CPU")}</option>}
          {(features?.visionDevice || value.vision === "gpu") && <option value="gpu">{t("GPU")}</option>}
        </select>
        <small>{t("Erlaubt Bild-Eingaben mit einem passenden Vision-Zusatzmodell.")}</small>
        {features && !features.vision && <small>{t("Vision-Zusatzdatei fehlt oder wurde nicht zugeordnet.")}</small>}
      </label>
      {draftMode === "dflash2" && <label className="field">{t("DFlash2-Mindestvertrauen")}
        <input type="number" aria-label={t("DFlash2-Mindestvertrauen")} min={0} max={1} step={0.05} disabled={disabled}
          value={value.options["draft-conf"] ?? ""} placeholder={defaultLabel(0.5)} list={fieldId+"-draft-confidence"}
          onChange={event=>edit("options","draft-conf",event.target.value || undefined)} />
        <datalist id={fieldId+"-draft-confidence"}>{[0.35,0.5,0.65].map(confidence=><option key={confidence} value={confidence}/>)}</datalist>
        <small>{t("Unterhalb dieses Werts hört DFlash2 früher mit dem Vorschlagen auf. Niedrigere Werte können mehr Vorschläge ergeben.")}</small>
      </label>}
      {knownOptions.map(field => <label className="field" key={field.key}>{t(field.label)}
        {"options" in field ? <select aria-label={t(field.label)} value={value.options[field.key] ?? ""} disabled={disabled}
          onChange={event => edit("options", field.key, event.target.value || undefined)}>
          <option value="">{defaultLabel(features?.defaults[field.key])}</option>
          {(features?.family==="qwen4-35b-a3b" && features.defaults.kv ? [...field.options,"fp8"] : field.options)
            .map(option => <option key={option}>{option}</option>)}
        </select> : <>
          <input aria-label={t(field.label)} value={value.options[field.key] ?? ""} placeholder={defaultLabel(features?.defaults[field.key])}
            list={fieldId+"-"+field.key} disabled={disabled}
            onChange={event => edit("options", field.key, event.target.value || undefined)} />
          <datalist id={fieldId+"-"+field.key}>{field.presets.map(preset=><option key={preset} value={preset}/>)}</datalist>
        </>}
        <small>{t(field.hint)}</small>
      </label>)}
    </div>
    <details onToggle={event=>setAdvancedOpen(event.currentTarget.open)}>
      <summary>{t("Erweiterte Strata-Einstellungen")}</summary>
      {features?.mtp && features.loop && <p className="hint">{t("Qwen4 verwendet MTP nur, wenn Strata Loop ausgeschaltet ist.")}</p>}
      <div className="settings-grid">
        {Object.entries(serverFields).map(([key, field]) => {
          const saved = value.server?.[key];
          if (key==="mtp" || key==="drafting" || key==="resource_profile" || key==="automatic_context") return null;
          if (key==="effort" && features?.effort!==true && saved===undefined) return null;
          const update = (setting: string | number | boolean | undefined) => {
            const server = {...value.server};
            if (setting === undefined) delete server[key]; else server[key] = setting;
            onChange({...value,server});
          };
          const choices = "values" in field ? field.values : field.type === "boolean" ? ["true","false"] : null;
          return <label className="field" key={key}>{t(field.label)}
            {choices ? <select aria-label={t(field.label)} value={saved === undefined ? "" : String(saved)} disabled={disabled || key==="loop" && draftMode==="dflash2"}
              onChange={event => update(!event.target.value ? undefined : field.type === "boolean" ? event.target.value === "true" : event.target.value)}>
              <option value="">{defaultLabel(features?.serverDefaults?.[key])}</option>
              {choices.map(option => <option key={option} value={option}
                disabled={option==="true" && key==="loop" && features?.loop!==true}>
                {option === "true" ? t("An") : option === "false" ? t("Aus") : t(choiceLabels[option] ?? option)}
              </option>)}
            </select> : "min" in field ? <input aria-label={t(field.label)} type="number" min={field.min} max={field.max} step={field.type === "integer" ? "1" : "any"}
              value={typeof saved === "number" ? saved : ""} placeholder={defaultLabel(features?.serverDefaults?.[key])} disabled={disabled}
              list={"presets" in field ? fieldId+"-"+key : undefined}
              onChange={event => update(event.target.value ? event.target.valueAsNumber : undefined)}/> :
              <input aria-label={t(field.label)} value={typeof saved === "string" ? saved : ""} placeholder={defaultLabel(features?.serverDefaults?.[key])} disabled={disabled}
                onChange={event => update(event.target.value || undefined)}/>}
            {"presets" in field && <datalist id={fieldId+"-"+key}>{field.presets.map(preset=><option key={preset} value={preset}/>)}</datalist>}
            {"hint" in field && <small>{t(field.hint)}</small>}
            {key==="loop" && features && !features.loop && <small>{t("Keine vorbereitete Loop-Zusatzdatei zugeordnet.")}</small>}
          </label>;
        })}
      </div>
      <label className="field">{t("Strata-Variablen suchen")}
        <input value={query} onChange={event => setQuery(event.target.value)} />
        <small>{needle.length<2 ? t("Bitte mindestens zwei Zeichen eingeben.") : result ?
          [t("{0} Treffer",[result.settings.length]),result.release ? t("Control {0}",[result.release]) : null].filter(Boolean).join(" · ")
          : t(result===null?"Strata-Register konnte nicht gelesen werden.":"Wird geprüft …")}</small>
      </label>
      {result && <p className="hint">{t("Das Register beschreibt die installierte Strata-Version. Prüfe optionale Variablen für deine Engine und dein Modell.")}</p>}
      {result?.settings.map(item => <div key={item.name} className="file-row">
        <div><b>{item.name}</b><small>{[item.type, item.status, ...item.backends, item.default, item.docs].filter(Boolean).join(" · ")}</small></div>
        <button type="button" className="button" disabled={disabled || Object.prototype.hasOwnProperty.call(value.env, item.name)}
          onClick={() => edit("env", item.name, "")}>{t("Hinzufügen")}</button>
      </div>)}
      {result?.limited && <p className="hint">{t("Suche eingrenzen, um weitere Einstellungen zu sehen.")}</p>}
      <div className="settings-grid">
        {(["env", "options"] as const).flatMap(group => Object.entries(value[group])
          .filter(([key]) => group === "env" || !(knownOptions.some(field => field.key === key) || key === "draft-conf" && draftMode === "dflash2"))
          .map(([key, setting]) => <label className="field" key={group + key}>{group === "options" ? "--" : ""}{key}
            <input value={setting} disabled={disabled} onChange={event => edit(group, key, event.target.value)} />
            <small>{t(group==="options" ? "Überschreibt dieses Engine-Argument für das Profil." : "Überschreibt diese Strata-Variable für das Profil.")}</small>
            <button type="button" className="text-button" disabled={disabled}
              onClick={() => edit(group, key)}>{t("Entfernen")}</button>
          </label>))}
      </div>
      <label className="field">{t("Weitere Engine-Option oder STRATA_-Variable")}
        <input value={name} onChange={event => setName(event.target.value)} placeholder="--option / STRATA_NAME" />
        <small>{t("Verwende hier dokumentierte Engine-Argumente oder Strata-Variablen für diese Laufzeit.")}</small>
      </label>
      <button type="button" className="button" disabled={disabled || !/^(?:--[a-z][a-z0-9-]*|STRATA_[A-Z0-9_]+)$/.test(name)}
        onClick={() => {const group = name.startsWith("--") ? "options" : "env";
          edit(group, group === "options" ? name.slice(2) : name, ""); setName("");}}>{t("Hinzufügen")}</button>
    </details>
  </>;
}
