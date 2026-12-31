import { useId, useState } from "react";
import { Play, Square } from "lucide-react";
import { getAppLanguage, t } from "./language";
import { profileDisplayLabel, profileRuntimeName, type ProfileRuntime } from "./catalog";
import { formatGiB, formatMemoryCapacity, UsageBar } from "./OverviewStatus";
import { ToggleSwitch } from "./ToggleSwitch";

export type GpuMode = "single" | "separate" | "shared";
export type GpuWorker = { backend: "cuda" | "vulkan"; device: string; slot?: number };
export type GpuDevice = { backend: GpuWorker["backend"]; id: string; name: string };
export type GpuSettings = { workers: GpuWorker[]; mode?: GpuMode; sharedWorkers?: GpuWorker[] };
export type GpuConfiguration = { settings: GpuSettings; devices: GpuDevice[]; errors: string[]; sharedAvailable?: boolean };
export type ActiveGpu = GpuWorker & { slot: number; workerSlot?: number; build: string; name?: string };
export type GpuProfile = { id: string; displayName?: string | null; quantization?: string | null; runtime?: ProfileRuntime | null; state: string; gpuSlot?: number | null; gpuAssignmentMissing?: boolean; loadedContext: number | null; slotBusy?: boolean | null; modelFileIssues?: {path:string;blocking:boolean}[] };
export type GpuAdapterActivity = {
  name: string; vendor: number; percent: number | null;
  dedicatedTotalBytes: number; dedicatedUsedBytes: number | null; sharedUsedBytes: number | null;
};
type GpuApiEvent = {
  state: string; model?: string | null; gpuSlot?: number | null; gpuDevice?: string | null;
  inputTokens?: number | null; outputTokens?: number | null;
};

export function gpuLabel(backend: GpuWorker["backend"]) {
  return backend === "cuda" ? "NVIDIA (CUDA)" : "Vulkan";
}

export const gpuModeNames = {single:"Eine GPU",separate:"Je GPU ein Modell",shared:"Ein Modell auf mehreren GPUs"} as const;
export const gpuMode = (settings?:GpuSettings) => settings?.mode ?? ((settings?.workers.length??0)>1?"separate":"single");
export const gpuSlot = (worker:GpuWorker,index:number) => worker.slot??index+1;

export function GpuModePicker({configuration,active,busy,onMode}: {
  configuration:GpuConfiguration;active:GpuMode;busy:boolean;onMode:(mode:GpuMode)=>void;
}) {
  const group = useId();
  const enough = configuration.settings.workers.length >= 2;
  const hint = !enough
    ? t("Für die anderen Modi mindestens zwei GPUs einrichten.")
    : !configuration.sharedAvailable
      ? t("Für den gemeinsamen Betrieb müssen alle Karten von derselben Laufzeit erkannt werden.")
      : undefined;
  return <section className="overview-gpu-mode" aria-labelledby="gpu-operation-title">
    <h2 id="gpu-operation-title">{t("GPU-Betrieb")}</h2>
    <div className="overview-gpu-options" role="radiogroup" aria-labelledby="gpu-operation-title"
      aria-describedby={hint ? `${group}-hint` : undefined}>
      {(["single", "separate", "shared"] as const).map(mode => <ToggleSwitch key={mode}
        label={t(gpuModeNames[mode])} checked={mode === active} radioGroup={group}
        disabled={busy || (mode !== "single" && !enough) || (mode === "shared" && !configuration.sharedAvailable)}
        onChange={checked => { if (checked && mode !== active) onMode(mode); }} />)}
    </div>
    {(busy || hint) && <p className="hint" id={`${group}-hint`} role={busy ? "status" : undefined}>
      {busy ? t("GPU-Betriebsmodus wird übernommen …") : hint}
    </p>}
  </section>;
}

const adapterName=(name:string)=>name.split(" (")[0].toLowerCase().replace(/[^a-z0-9]/g,"");

export function GpuModeSettings({ configuration, busy, onRefresh, onSave }: {
  configuration: GpuConfiguration;
  busy: boolean;
  onRefresh: () => void;
  onSave: (settings: GpuSettings) => void;
}) {
  const current = configuration.settings.workers;
  const [selection,setSelection]=useState(current.length?current.map(worker=>worker.device):[""]);
  const selected=selection.map(id=>configuration.devices.find(d=>d.id===id));
  const available=(device:GpuDevice,except:number)=>!selected.some((other,index)=>index!==except&&other&&
    (other.id===device.id || (other.backend!==device.backend && adapterName(other.name)===adapterName(device.name))));
  const valid=selection.length===1 && !selection[0] || selected.every(device=>!!device);
  const changed=current.map(worker=>worker.device).join(",")!==selection.join(",");
  const deviceOption = ({ id, backend, name }: GpuDevice) => <option key={id} value={id}>{gpuLabel(backend)} · {id} · {name}</option>;
  function apply() {
    const workers=selected.flatMap(device=>device?[{backend:device.backend,device:device.id}]:[]);
    let mode=gpuMode(configuration.settings);
    if(workers.length<=1)mode="single";
    if(current.length<2 && workers.length>1)mode="separate";
    onSave({workers,mode});
  }
  return <section className="update-section" aria-labelledby="gpu-mode-heading">
    <h2 id="gpu-mode-heading">{t("Grafikkarten für den Modellserver")}</h2>
    {selection.map((id,index)=>{
      const saved=current.find(worker=>worker.device===id);
      const label=t("GPU {0}",[saved?.slot??index+1]);
      return <div className="gpu-device-choice" key={index}>
        <label className="field">{label}
          <select aria-label={label} value={id} disabled={busy} onChange={event=>{
            const value=event.currentTarget.value;
            setSelection(values=>values.map((entry,i)=>i===index?value:entry));
          }}>
            <option value="">{t(selection.length===1?"Automatisch (NVIDIA-Standard)":"Bitte auswählen")}</option>
            {id&&!selected[index]&&<option value={id}>{id} · {t("Nicht verfügbar")}</option>}
            {configuration.devices.filter(device=>available(device,index)).map(deviceOption)}
          </select>
        </label>
        {id && <button type="button" className="button" disabled={busy} aria-label={t("{0} entfernen",[label])}
          onClick={()=>setSelection(values=>values.length===1?[""]:values.filter((_,i)=>i!==index))}>{t("Entfernen")}</button>}
      </div>;
    })}
    <p className="hint">{t("Wähle bis zu fünf Grafikkarten. Profile ohne Zuordnung verwenden die erste Karte.")}</p>
    <div className="buttons">
      <button type="button" className="button" disabled={busy||selection.length>=5||!selection.every(Boolean)||!configuration.devices.some(device=>available(device,-1))}
        onClick={()=>setSelection(values=>[...values,""])}>{t("GPU hinzufügen")}</button>
      <button type="button" className="button" disabled={busy} onClick={onRefresh}>{t("GPU-Geräte prüfen")}</button>
      <button type="button" className="primary" disabled={busy || !valid || !changed} onClick={apply}>{t("GPU-Auswahl übernehmen")}</button>
    </div>
    {configuration.errors.map(error=><p className="hint" key={error}>{error}</p>)}
  </section>;
}

const activeModel = (profiles: GpuProfile[]) => profiles.find(p =>
  ["loaded","loading","sleeping","unloading"].includes(p.state));

export function GpuMetrics({ activity, detailed = false }: { activity?: Omit<GpuAdapterActivity, "name" | "vendor">; detailed?: boolean }) {
  const dedicatedTotal = activity?.dedicatedTotalBytes ?? 0;
  const dedicatedUsed = activity?.dedicatedUsedBytes;
  const count = new Intl.NumberFormat(getAppLanguage());
  const shared = activity?.sharedUsedBytes;
  return <div className="overview-gpu-metrics">
    <div>
      <small>{t("Auslastung")}</small>
      <strong>{activity?.percent == null ? t("Nicht verfügbar") : t("{0} %", [count.format(activity.percent)])}</strong>
      <div className={detailed ? "overview-stat-plot" : undefined}><UsageBar used={activity?.percent ?? null} total={100}/></div>
    </div>
    <div>
      <small>{t(dedicatedTotal > 0 || shared == null ? "VRAM" : "Gemeinsamer RAM")}</small>
      {dedicatedTotal > 0 && dedicatedUsed != null ? <strong>{formatMemoryCapacity(dedicatedUsed, dedicatedTotal)}</strong>
        : dedicatedTotal === 0 && shared != null
        ? <strong>{t("{0} GiB", [formatGiB(shared)])}</strong>
        : <strong>{t("Nicht verfügbar")}</strong>}
      <div className={detailed ? "overview-stat-plot" : undefined}>
        <UsageBar used={dedicatedTotal > 0 ? dedicatedUsed ?? null : null} total={dedicatedTotal || 1}/>
      </div>
    </div>
    <small className="overview-gpu-shared">{dedicatedTotal > 0 && shared != null && shared > 0
      ? t("Gemeinsam genutzter GPU-Speicher: {0} GiB", [formatGiB(shared)]) : null}</small>
  </div>;
}

function GpuModelSlot({ gpu, profiles, activity, busy, onAction, status, sharedCount, showMetrics }: {
  gpu: ActiveGpu;
  profiles: GpuProfile[];
  activity?: GpuAdapterActivity;
  busy: boolean;
  onAction: (id: string, action: "load" | "unload") => void;
  status: (state: string) => string;
  sharedCount?: number;
  showMetrics?: boolean;
}) {
  const [selection, setSelection] = useState("");
  const active = activeModel(profiles);
  const selected = profiles.find(p => p.id === selection) ?? active ?? profiles[0];
  const canUnload = selected && ["loaded","sleeping"].includes(selected.state);
  const missingFile = selected?.modelFileIssues?.find(issue => issue.blocking);
  const working = active?.slotBusy === true;
  const modelStatus = active?.state === "loaded"
    ? working ? t("Aktiv") : active.slotBusy === false ? t("Bereit") : t("Belegung unbekannt")
    : active ? status(active.state) : t("Bereit");
  const count = new Intl.NumberFormat(getAppLanguage());
  return <article className="access-card gpu-model-slot" aria-labelledby={"overview-gpu-" + gpu.slot}>
    <h3 id={"overview-gpu-" + gpu.slot}>{sharedCount?t("Ein Modell auf {0} GPUs",[sharedCount]):<>{t("GPU {0}",[gpu.slot])} · {activity?.name ?? gpu.name ?? gpuLabel(gpu.backend)}</>}</h3>
    <p className="overview-gpu-status">
      {gpu.backend === "cuda" ? "CUDA" : "Vulkan"}{!sharedCount&&<> · {gpu.device}</>}
      <span><i className={working ? "dot gpu-busy-dot" : "dot"} />{modelStatus}</span>
    </p>
    {!sharedCount&&showMetrics&&<GpuMetrics activity={activity} />}
    <p>{active ? <>{profileDisplayLabel(active)} · {profileRuntimeName(active.runtime)} · {status(active.state)}{active.loadedContext != null &&
      <> · {t("{0} Token", [count.format(active.loadedContext)])}</>}</> : t("Kein Modell geladen")}</p>
    <label className="field">{sharedCount?t("Gemeinsames Modell"):t("Modell für GPU {0}",[gpu.slot])}
      <select value={selected?.id ?? ""} disabled={!profiles.length} onChange={event=>setSelection(event.target.value)}>
        {!profiles.length && <option value="">{t("Keine Profile zugeordnet")}</option>}
        {profiles.map(profile=><option key={profile.id} value={profile.id} title={profile.id}>{profileDisplayLabel(profile)} · {profileRuntimeName(profile.runtime)}</option>)}
      </select>
    </label>
    {missingFile && <p className="hint" title={missingFile.path}>{t("Modelldatei fehlt")}</p>}
    <div className="buttons">
      <button className="button" aria-label={sharedCount?t("Gemeinsames Modell laden"):t("Auf GPU {0} laden",[gpu.slot])}
        disabled={busy || !selected || !!missingFile || ["loaded","loading","unloading"].includes(selected.state)}
        onClick={()=>selected && onAction(selected.id,"load")}><Play size={15}/>{t("Laden")}</button>
      <button className="button" aria-label={sharedCount?t("Gemeinsames Modell entladen"):t("Von GPU {0} entladen",[gpu.slot])} disabled={busy || !canUnload}
        onClick={()=>selected && onAction(selected.id,"unload")}><Square size={15}/>{t("Entladen")}</button>
    </div>
  </article>;
}

export function GpuOverview({ gpus, profiles, adapters, busy, onAction, status, shared, showMetrics = true }: {
  gpus: ActiveGpu[];
  profiles: GpuProfile[];
  adapters: GpuAdapterActivity[];
  busy: boolean;
  onAction: (id: string, action: "load" | "unload") => void;
  status: (state: string) => string;
  shared?: boolean;
  showMetrics?: boolean;
}) {
  const eligible=profiles.filter(profile=>!profile.gpuAssignmentMissing);
  if (shared && gpus.length>1) return <>
    <GpuModelSlot gpu={gpus[0]} profiles={eligible} busy={busy} onAction={onAction} status={status} sharedCount={gpus.length}/>
    {showMetrics&&<div className="gpu-overview-grid">{gpus.map(gpu=><article className="access-card gpu-model-slot" key={gpu.slot}>
      <h3>{t("GPU {0}",[gpu.slot])} · {gpu.name??gpu.device}</h3>
      <GpuMetrics activity={matchAdapter(gpu,adapters)}/>
    </article>)}</div>}
  </>;
  return <div className="gpu-overview-grid">{gpus.map(gpu=>
    <GpuModelSlot key={gpu.slot+":"+gpu.device} gpu={gpu} busy={busy} showMetrics={showMetrics}
      activity={matchAdapter(gpu, adapters)}
      profiles={eligible.filter(model=>model.gpuSlot===gpu.slot)} onAction={onAction} status={status}/>)}</div>;
}

function latestGpuUsage(gpu: ActiveGpu, latestFirst: GpuApiEvent[]) {
  return latestFirst.find(event => event.state === "finished" && event.gpuSlot === gpu.slot &&
    event.gpuDevice === gpu.device && event.model && event.inputTokens != null && event.outputTokens != null);
}

export function matchAdapter(gpu: ActiveGpu, adapters: GpuAdapterActivity[]) {
  const vendor = gpu.backend==="cuda" || /nvidia|geforce/i.test(gpu.name??"") ? 0x10de
    : /amd|radeon/i.test(gpu.name??"") || !gpu.name ? 0x1002 : undefined;
  const candidates = vendor?adapters.filter(adapter=>adapter.vendor===vendor):adapters;
  if (vendor && candidates.length===1) return candidates[0];
  if (!gpu.name) return undefined;
  const matches = candidates.filter(adapter => adapterName(adapter.name) === adapterName(gpu.name!));
  return matches.length === 1 ? matches[0] : undefined;
}

export function GpuLiveOverview({ gpus, profiles, adapters, events }: {
  gpus: ActiveGpu[];
  profiles: GpuProfile[];
  adapters: GpuAdapterActivity[];
  events: GpuApiEvent[];
}) {
  const count = new Intl.NumberFormat(getAppLanguage());
  const gib = new Intl.NumberFormat(getAppLanguage(), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  const formatMemory = (bytes: number) => gib.format(bytes / 1024 ** 3);
  const recentFirst = [...events].reverse();
  const singleGpu = gpus.length === 1;
  return <section aria-label={t("GPU-Live-Anzeige")} className="gpu-overview-grid gpu-live-grid" data-single-gpu={singleGpu || undefined}>
    {gpus.map(gpu => {
      const model = activeModel(profiles.filter(profile => profile.gpuSlot === (gpu.workerSlot??gpu.slot)));
      const activity = matchAdapter(gpu, adapters);
      const usage = latestGpuUsage(gpu, recentFirst);
      const modelStatus = model?.state === "loading" ? t("Lädt") : model?.state === "unloading" ? t("Entlädt") :
        model?.state === "sleeping" ? t("Ruhezustand") : model?.slotBusy === true ? t("In Bearbeitung") :
        model?.slotBusy === false ? t("Bereit") : t("Belegung unbekannt");
      const dedicated = activity?.dedicatedUsedBytes;
      const shared = activity?.sharedUsedBytes;
      return <div className="access-card gpu-live-card" key={gpu.slot + ":" + gpu.device}>
        <b>{t("GPU {0}", [gpu.slot])} · {activity?.name ?? gpu.name ?? gpuLabel(gpu.backend)}</b>
        <p>{model ? <><strong>{profileDisplayLabel(model)}</strong> · {profileRuntimeName(model.runtime)} · {modelStatus}</> : t("Kein Modell geladen")}</p>
        {model?.loadedContext != null && <p>{t("Aktiver Kontext:")} {t("{0} Token", [count.format(model.loadedContext)])}</p>}
        <p>{activity?.percent == null ? t("Auslastung: Nicht verfügbar") : t("Auslastung: {0} %", [count.format(activity.percent)])}</p>
        {activity && dedicated != null && <p>{activity.dedicatedTotalBytes > 0
          ? t("Dedizierter Grafikspeicher: {0} / {1} GiB", [formatMemory(dedicated), formatMemory(activity.dedicatedTotalBytes)])
          : t("Dedizierter Grafikspeicher: {0} GiB belegt", [formatMemory(dedicated)])}</p>}
        {shared != null && <p>{t("Gemeinsam genutzter GPU-Speicher: {0} GiB", [formatMemory(shared)])}</p>}
        <div className="gpu-live-tokens">
          <b>{usage?.model ? t("Letzte Tokenwerte · {0}", [usage.model]) : t("Letzte verfügbare Tokenwerte")}</b>
          <p>{usage && usage.inputTokens != null && usage.outputTokens != null
            ? t("{0} Eingabe · {1} Ausgabe", [count.format(usage.inputTokens), count.format(usage.outputTokens)])
            : t("Noch keine Tokenwerte verfügbar")}</p>
          <small>{t("Tokenwerte bei Antworten mit Nutzungsdaten")}</small>
        </div>
      </div>;
    })}
    <p className="gpu-live-scope">{singleGpu
      ? t("Auslastung und Speicherbelegung gelten für die gesamte GPU.")
      : t("Auslastung und Speicherbelegung gelten jeweils für die gesamte Karte.")}</p>
  </section>;
}
