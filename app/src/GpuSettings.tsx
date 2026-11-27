import { useState } from "react";
import { Play, Square } from "lucide-react";
import { getAppLanguage, t } from "./language";

export type GpuWorker = { backend: "cuda" | "vulkan"; device: string };
export type GpuDevice = { backend: GpuWorker["backend"]; id: string; name: string };
export type GpuSettings = { workers: GpuWorker[] };
export type GpuConfiguration = { settings: GpuSettings; devices: GpuDevice[]; errors: string[] };
export type ActiveGpu = GpuWorker & { slot: number; build: string; name?: string };
export type GpuProfile = { id: string; state: string; gpuSlot?: number | null; loadedContext: number | null; slotBusy?: boolean | null };
export type GpuAdapterActivity = {
  name: string; vendor: number; percent: number | null;
  dedicatedTotalBytes: number; dedicatedUsedBytes: number | null; sharedUsedBytes: number | null;
};
type GpuApiEvent = {
  state: string; model?: string | null; gpuSlot?: number | null; gpuDevice?: string | null;
  inputTokens?: number | null; outputTokens?: number | null;
};

export function gpuLabel(backend: GpuWorker["backend"]) {
  return backend === "cuda" ? "NVIDIA (CUDA)" : "AMD Radeon (Vulkan)";
}

export function GpuModeSettings({ configuration, busy, onRefresh, onSave }: {
  configuration: GpuConfiguration;
  busy: boolean;
  onRefresh: () => void;
  onSave: (settings: GpuSettings) => void;
}) {
  const current = configuration.settings.workers;
  const [first, setFirst] = useState(current[0]?.device ?? "");
  const [second, setSecond] = useState(current[1]?.device ?? "");
  const primary = configuration.devices.find(d => d.id === first);
  const secondary = configuration.devices.find(d => d.id === second);
  const valid = (!first || !!primary) && (!second || (!!primary && !!secondary && first !== second));
  const changed = (current[0]?.device ?? "") !== first || (current[1]?.device ?? "") !== second;
  const deviceOption = ({ id, backend, name }: GpuDevice) => <option key={id} value={id}>{gpuLabel(backend)} · {id} · {name}</option>;
  function apply() {
    const workers = [primary, secondary].filter(Boolean).map(device => ({ backend:device!.backend, device:device!.id }));
    onSave({workers});
  }
  return <section className="update-section" aria-labelledby="gpu-mode-heading">
    <h2 id="gpu-mode-heading">{t("Grafikkarten für den Modellserver")}</h2>
    <label className="field">{t("GPU 1")}
      <select value={first} disabled={busy} onChange={event=>{
        const id=event.target.value;
        setFirst(id);
        if (!id || id===second) setSecond("");
      }}>
        <option value="">{t("Automatisch (NVIDIA-Standard)")}</option>
        {first && !primary && <option value={first}>{first} · {t("Nicht verfügbar")}</option>}
        {configuration.devices.map(deviceOption)}
      </select>
    </label>
    <label className="field">{t("GPU 2")}
      <select value={second} disabled={busy || !first} onChange={event=>setSecond(event.target.value)}>
        <option value="">{t("Aus")}</option>
        {second && !secondary && <option value={second}>{second} · {t("Nicht verfügbar")}</option>}
        {configuration.devices.filter(device=>device.id!==first).map(deviceOption)}
      </select>
    </label>
    <p className="hint">{t("Wähle zwei Geräte für den Parallelbetrieb. Neue und bisher nicht zugeordnete Profile starten auf GPU 1.")}</p>
    <div className="buttons">
      <button type="button" className="button" disabled={busy} onClick={onRefresh}>{t("GPU-Geräte prüfen")}</button>
      <button type="button" className="primary" disabled={busy || !valid || !changed} onClick={apply}>{t("GPU-Auswahl übernehmen")}</button>
    </div>
    {configuration.errors.map(error=><p className="hint" key={error}>{error}</p>)}
  </section>;
}

function GpuModelSlot({ gpu, profiles, busy, onAction, status }: {
  gpu: ActiveGpu;
  profiles: GpuProfile[];
  busy: boolean;
  onAction: (id: string, action: "load" | "unload") => void;
  status: (state: string) => string;
}) {
  const [selection, setSelection] = useState("");
  const active = profiles.find(p => ["loaded","loading","sleeping","unloading"].includes(p.state));
  const selected = profiles.find(p => p.id === selection) ?? active ?? profiles[0];
  const canUnload = selected && ["loaded","sleeping"].includes(selected.state);
  return <div className="access-card gpu-model-slot">
    <b>{t("GPU {0}",[gpu.slot])} · {gpuLabel(gpu.backend)} · {gpu.device}</b>
    <p>{active ? <>{active.id} · {status(active.state)}{active.loadedContext!=null && <> · {active.loadedContext.toLocaleString()} {t("Token")}</>}</> : t("Kein Modell geladen")}</p>
    <label className="field">{t("Modell für GPU {0}",[gpu.slot])}
      <select value={selected?.id ?? ""} disabled={!profiles.length} onChange={event=>setSelection(event.target.value)}>
        {!profiles.length && <option value="">{t("Keine Profile zugeordnet")}</option>}
        {profiles.map(profile=><option key={profile.id} value={profile.id}>{profile.id}</option>)}
      </select>
    </label>
    <div className="buttons">
      <button className="button" aria-label={t("Auf GPU {0} laden",[gpu.slot])}
        disabled={busy || !selected || ["loaded","loading","unloading"].includes(selected.state)}
        onClick={()=>selected && onAction(selected.id,"load")}><Play size={15}/>{t("Laden")}</button>
      <button className="button" aria-label={t("Von GPU {0} entladen",[gpu.slot])} disabled={busy || !canUnload}
        onClick={()=>selected && onAction(selected.id,"unload")}><Square size={15}/>{t("Entladen")}</button>
    </div>
  </div>;
}

export function GpuOverview({ gpus, profiles, busy, onAction, status }: {
  gpus: ActiveGpu[];
  profiles: GpuProfile[];
  busy: boolean;
  onAction: (id: string, action: "load" | "unload") => void;
  status: (state: string) => string;
}) {
  return <div className="gpu-overview-grid">{gpus.map(gpu=>
    <GpuModelSlot key={gpu.slot+":"+gpu.device} gpu={gpu} busy={busy}
      profiles={profiles.filter(model=>model.gpuSlot===gpu.slot)} onAction={onAction} status={status}/>)}</div>;
}


function matchAdapter(gpu: ActiveGpu, adapters: GpuAdapterActivity[]) {
  const vendor = gpu.backend === "cuda" ? 0x10de : 0x1002;
  const candidates = adapters.filter(adapter => adapter.vendor === vendor);
  if (candidates.length === 1) return candidates[0];
  if (!gpu.name) return undefined;
  const normalize = (name: string) => name.toLowerCase().replace(/\((?:tm|r)\)/g, "").replace(/[^a-z0-9]/g, "");
  const matches = candidates.filter(adapter => normalize(adapter.name) === normalize(gpu.name!));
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
      const model = profiles.find(profile => profile.gpuSlot === gpu.slot && ["loaded", "sleeping", "loading", "unloading"].includes(profile.state));
      const activity = matchAdapter(gpu, adapters);
      const usage = recentFirst.find(event => event.state === "finished" && event.gpuSlot === gpu.slot &&
        event.gpuDevice === gpu.device && event.model && event.inputTokens != null && event.outputTokens != null);
      const modelStatus = model?.state === "loading" ? t("Lädt") : model?.state === "unloading" ? t("Entlädt") :
        model?.state === "sleeping" ? t("Ruhezustand") : model?.slotBusy === true ? t("In Bearbeitung") :
        model?.slotBusy === false ? t("Bereit") : t("Belegung unbekannt");
      const dedicated = activity?.dedicatedUsedBytes;
      const shared = activity?.sharedUsedBytes;
      return <div className="access-card gpu-live-card" key={gpu.slot + ":" + gpu.device}>
        <b>{t("GPU {0}", [gpu.slot])} · {activity?.name ?? gpu.name ?? gpuLabel(gpu.backend)}</b>
        <p>{model ? <><strong>{model.id}</strong> · {modelStatus}</> : t("Kein Modell geladen")}</p>
        {model?.loadedContext != null && <p>{t("Aktiver Kontext:")} {count.format(model.loadedContext)} {t("Token")}</p>}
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
      : t("Auslastung und Speicherbelegung gelten für beide GPUs, jeweils für die gesamte Karte.")}</p>
  </section>;
}
