import { useEffect, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Cpu, HardDrive, MemoryStick } from "lucide-react";
import { getAppLanguage, t } from "./language";
import { profileDisplayLabel } from "./catalog";

type Capacity = { available: number; total: number };
type SystemActivity = {
  cpuPercent: number | null;
  memory: Capacity | null;
  disk: (Capacity & { drive: string | null; readBytesPerSecond: number | null }) | null;
};
const gibibyte = 1024 ** 3;
const tebibyte = 1024 ** 4;

export function formatGiB(bytes: number) {
  return new Intl.NumberFormat(getAppLanguage(), { minimumFractionDigits: 1, maximumFractionDigits: 1 })
    .format(bytes / gibibyte);
}

export function formatMemoryCapacity(used: number, total: number) {
  if (total >= gibibyte) return t("{0} / {1} GiB", [formatGiB(used), formatGiB(total)]);
  const mib = (bytes: number) => (bytes / 1024 ** 2).toLocaleString(getAppLanguage(), { maximumFractionDigits: 1 });
  return t("{0} / {1} MiB", [mib(used), mib(total)]);
}

type Allocation = { weightsMiB: number; contextMiB: number; computeMiB: number };
export type LoadedMemory = {
  gpus: (Allocation & { gpuSlot: number })[];
  host: Allocation;
  mapped: boolean;
  partial: boolean;
  mappedMiB?: number;
  lazyFileMiB?: number;
  solidState?: boolean;
  promptCacheLimitMiB?: number;
};
export type StrataPlacement = {
  gpuMappedMiB?: number; gpuExperts?: number; hostExperts?: number; gpuExpertSlots?: number; totalExperts?: number;
  expertCacheMiB?: number; conversationCacheMiB?: number; conversationCacheSlots?: number; conversationCacheEnabled?: boolean;
  conversationCacheDiskEnabled?: boolean; conversationCacheDiskMiB?: number; conversationCacheDiskLimitMiB?: number;
  fileReadMb?: number;
};
export type StrataProcessActivity = { controlPid: number; residentBytes: number; dedicatedBytes?: number | null };
type MemoryProfile = {
  id: string;
  displayName?: string | null;
  quantization?: string | null;
  loadedMemory?: LoadedMemory | null;
  strataPlacement?: StrataPlacement | null;
  strataControlPid?: number | null;
  runtime?: string | null;
  gpuSlot?: number | null;
  promptCacheOnDisk?: boolean | null;
};
const allocated = (part: Allocation) => part.weightsMiB + part.contextMiB + part.computeMiB;
function formatMemoryMib(mib: number) {
  if (mib > 0 && mib < 102.4) {
    return t("{0} MiB", [mib.toLocaleString(getAppLanguage(), { maximumFractionDigits: 2 })]);
  }
  return t("{0} GiB", [formatGiB(mib * 1024 ** 2)]);
}

export function ModelMemoryOverview({profiles, gpuSlots, diskCache, strataProcess, onInspect}: {
  profiles: MemoryProfile[];
  gpuSlots: number[];
  diskCache: {id: string; bytes: number}[] | null;
  strataProcess?: StrataProcessActivity | null;
  onInspect?: () => void;
}) {
  return <section className="overview-memory" aria-labelledby="model-memory-title">
    <h2 id="model-memory-title">{t("Modellspeicher")}</h2>
    {!profiles.length ? <p>{t("Kein Modell geladen")}</p> : <div className="access-card overview-memory-card">
      {profiles.map(profile => {
        const memory = profile.loadedMemory;
        const strata = profile.strataPlacement;
        const isStrata = profile.runtime === "strata";
        const process = isStrata && strataProcess?.controlPid === profile.strataControlPid ? strataProcess : null;
        const allocations = memory ? [...memory.gpus, memory.host] : [];
        const total = allocations.reduce((sum, part) => sum + allocated(part), 0);
        const source = t(memory?.solidState === true ? "SSD" : "Laufwerk");
        const lazy = memory?.lazyFileMiB ?? 0;
        const segments = isStrata ? [
          {label:t("VRAM"), mib:process?.dedicatedBytes == null ? null : process.dedicatedBytes / 1024 ** 2, color:"gpu-0"},
          {label:t("PC-RAM"), mib:process?.residentBytes == null ? null : process.residentBytes / 1024 ** 2, color:"ram"},
        ] : [
          ...(memory?.gpus ?? []).map((gpu, index) => {
            const slotIndex = gpuSlots.indexOf(gpu.gpuSlot);
            return {label:t("GPU {0}", [gpu.gpuSlot]), mib:allocated(gpu), color:`gpu-${slotIndex < 0 ? index : slotIndex}`};
          }),
          {label:t("PC-RAM"), mib:memory ? allocated(memory.host) : null, color:"ram"},
        ];
        const occupied = segments.filter(segment => (segment.mib ?? 0) > 0);
        const fileAccess = strata?.fileReadMb == null ? t("Nicht verfügbar")
          : t("{0} MB",[strata.fileReadMb.toLocaleString(getAppLanguage(),{maximumFractionDigits:1})]);
        const diskBytes = diskCache?.find(cache => cache.id === profile.id.toLowerCase())?.bytes ?? 0;
        return <article className="overview-memory-model" key={profile.id}>
          {(profiles.length > 1 || total > 0) && <div className="overview-memory-heading">
            {profiles.length > 1 && <b>{profileDisplayLabel(profile)}</b>}
            {total > 0 && <span>{t(memory?.partial ? "{0} erfasst" : "{0} zugewiesen", [formatMemoryMib(total)])}</span>}
          </div>}
          <div className="overview-memory-bar" aria-hidden="true">{occupied.map(({color,mib}) =>
            <span key={color} data-memory={color} style={{flexGrow:mib ?? 0}}/>)}</div>
          <ul className="overview-memory-legend">{segments.map(({label,mib,color}) =>
            <li key={color}><i data-memory={color} aria-hidden="true"/>
              {`${label} · ${mib == null ? t("Nicht verfügbar") : formatMemoryMib(mib)}`}
            </li>)}</ul>
          <details onToggle={event=>{if(event.currentTarget.open)onInspect?.()}}>
            <summary>
              <span>{t("Speicherdetails")}</span>
              {isStrata && <small className="overview-strata-summary">
                <span>{t("Strata-Expert-Cache")} · {strata?.expertCacheMiB == null
                  ? t("Nicht gemeldet") : formatMemoryMib(strata.expertCacheMiB)}</span>
                <span title={t("Dateizugriff der letzten Anfrage")}>{t("Dateizugriff")} · {fileAccess}</span>
              </small>}
              {!isStrata && lazy > 0 && <small>{t("{0} · {1} bei Bedarf", [source,formatMemoryMib(lazy)])}</small>}
            </summary>
            {isStrata ? <StrataMemoryDetails process={process} placement={strata} fileAccess={fileAccess}/> : <>
              <dl>
              {memory && <>
                <dt>{t("Modellgewichte im zugewiesenen Speicher")}</dt><dd>{formatMemoryMib(allocations.reduce((sum, part)=>sum+part.weightsMiB, 0))}</dd>
                <dt>{t("Kontextpuffer (einschließlich KV-Cache)")}</dt><dd>{formatMemoryMib(allocations.reduce((sum, part)=>sum+part.contextMiB, 0))}</dd>
                <dt>{t("Rechen- und Ausgabepuffer")}</dt><dd>{formatMemoryMib(allocations.reduce((sum, part)=>sum+part.computeMiB, 0))}</dd>
                {!!memory.mappedMiB && <><dt>{t("Dateigebundene Bereiche (mmap)")}</dt><dd>{formatMemoryMib(memory.mappedMiB)}</dd></>}
              </>}
              {!memory && <><dt>{t("Modellgewichte im zugewiesenen Speicher")}</dt><dd>{t("Nicht verfügbar")}</dd></>}
              <dt>{t("Prompt-Cache · RAM-Limit")}</dt><dd>{memory?.promptCacheLimitMiB === 0 ? t("Aus") :
                memory?.promptCacheLimitMiB != null ? formatMemoryMib(memory.promptCacheLimitMiB) : t("Nicht verfügbar")}</dd>
              <dt>{t("Prompt-Cache · auf Laufwerk gespeichert")}</dt><dd>{diskBytes > 0 ? formatMemoryMib(diskBytes / 1024 ** 2) :
                profile.promptCacheOnDisk === false ? t("Aus") : diskCache ? formatMemoryMib(0) : t("Nicht verfügbar")}</dd>
              </dl>
              {memory?.mapped && <p>{t(memory.solidState === true ? "SSD-Datei eingebunden (mmap)" : "Modelldatei eingebunden (mmap)")}</p>}
              {memory?.mapped && <p>{t("Dateizuordnungen und der Prompt-Cache werden separat angezeigt. Der physisch belegte RAM-Anteil der Dateizuordnung ist nicht verfügbar.")}</p>}
            </>}
          </details>
        </article>;
      })}
    </div>}
  </section>;
}

function StrataMemoryDetails({process, placement, fileAccess}: {
  process?: StrataProcessActivity | null;
  placement?: StrataPlacement | null;
  fileAccess: string;
}) {
  const unavailable = t("Nicht verfügbar");
  const bytes = (value?: number | null) => value == null ? unavailable : formatMemoryMib(value / 1024 ** 2);
  const mib = (value?: number | null) => value == null ? t("Nicht gemeldet") : formatMemoryMib(value);
  const count = (value?: number | null) => value == null ? unavailable : value.toLocaleString(getAppLanguage());
  return <dl>
    <dt>{t("VRAM des Strata-Prozesses")}</dt><dd>{bytes(process?.dedicatedBytes)}</dd>
    <dt>{t("Physischer RAM des Strata-Prozesses")}</dt><dd>{bytes(process?.residentBytes)}</dd>
    <dt>{t("Dateizugriff der letzten Anfrage")}</dt><dd>{fileAccess}</dd>
    {placement?.gpuExperts != null && <><dt>{t("GPU-Experten")}</dt><dd>{count(placement.gpuExperts)}</dd></>}
    {placement?.hostExperts != null && <><dt>{t("RAM-Experten")}</dt><dd>{count(placement.hostExperts)}</dd></>}
    {placement?.gpuExpertSlots != null && <><dt>{t("GPU-Expertenslots")}</dt><dd>{count(placement.gpuExpertSlots)}</dd></>}
    {placement?.totalExperts != null && <><dt>{t("Experten im Modell")}</dt><dd>{count(placement.totalExperts)}</dd></>}
    {placement?.gpuMappedMiB != null && <>
      <dt>{t("Von Strata gemeldeter GPU-Speicherbereich")}</dt><dd>{mib(placement.gpuMappedMiB)}</dd>
    </>}
  </dl>;
}

export function strataConversationCacheLabel(placement?: StrataPlacement | null) {
  const budget = placement?.conversationCacheMiB;
  if (budget === 0 || placement?.conversationCacheEnabled === false) return t("Aus");
  return budget == null ? t("Nicht gemeldet") : t("{0} MiB", [budget.toLocaleString(getAppLanguage())]);
}

export function UsageBar({ used, total }: { used: number | null; total: number }) {
  if (total <= 0) return null;
  return <div className="overview-meter" aria-hidden="true">
    {used != null && <span style={{ width: Math.min(100, Math.max(0, used / total * 100)) + "%" }} />}
  </div>;
}

function freeSpaceLabel(bytes: number) {
  const formatter = new Intl.NumberFormat(getAppLanguage(), { maximumFractionDigits: 1 });
  return bytes >= tebibyte
    ? t("{0} TiB frei", [formatter.format(bytes / tebibyte)])
    : t("{0} GiB frei", [formatter.format(bytes / gibibyte)]);
}

export function SystemStatus({ modelRoot, live = false, gpuCards }: { modelRoot: string; live?: boolean; gpuCards?: ReactNode }) {
  const [sample, setSample] = useState<SystemActivity | null>(null);

  useEffect(() => {
    let active = true;
    let pending = false;
    async function poll() {
      if (pending || (live && document.hidden)) return;
      pending = true;
      const value = await invoke<SystemActivity>("system_activity", { modelRoot: modelRoot || null }).catch(() => null);
      pending = false;
      if (!active) return;
      setSample(value);
    }
    void poll();
    const timer = setInterval(() => void poll(), live ? 1000 : 2500);
    return () => { active = false; clearInterval(timer); };
  }, [modelRoot, live]);

  const memory = sample?.memory;
  const disk = sample?.disk;
  const usedMemory = memory ? memory.total - memory.available : 0;
  const locale = new Intl.NumberFormat(getAppLanguage(), { maximumFractionDigits: 1 });
  const unavailable = t("Nicht verfügbar");
  return <section className="overview-system" aria-labelledby="system-status-heading">
    <h2 id="system-status-heading">{t("Systemstatus")}</h2>
    <div className={live ? "overview-system-grid monitoring-system-grid" : "overview-system-grid"}>
      <div className="access-card overview-stat">
        <h3><Cpu size={17} aria-hidden="true" />{t("CPU")}</h3>
        <strong>{sample?.cpuPercent == null ? unavailable : t("{0} %", [locale.format(sample.cpuPercent)])}</strong>
        <div className="overview-stat-plot"><UsageBar used={sample?.cpuPercent ?? null} total={100} /></div>
      </div>
      <div className="access-card overview-stat">
        <h3><MemoryStick size={17} aria-hidden="true" />{t("Arbeitsspeicher")}</h3>
        <strong>{memory ? t("{0} / {1} GiB", [formatGiB(usedMemory), formatGiB(memory.total)]) : unavailable}</strong>
        <div className="overview-stat-plot"><UsageBar used={memory ? usedMemory : null} total={memory?.total ?? 1} /></div>
      </div>
      <div className="access-card overview-stat">
        <h3><HardDrive size={17} aria-hidden="true" />{disk?.drive ? t("Modelllaufwerk {0}", [disk.drive]) : t("Modelllaufwerk")}</h3>
        <strong>{disk ? freeSpaceLabel(disk.available) : unavailable}</strong>
        <div className="overview-stat-plot" title={t("Belegter Speicherplatz")}>
          <UsageBar used={disk ? disk.total - disk.available : null} total={disk?.total ?? 1} />
        </div>
        {disk && <small>{disk.readBytesPerSecond == null ? t("Leseaktivität nicht verfügbar") :
          t("Lesen {0} MB/s", [locale.format(disk.readBytesPerSecond / 1e6)])}</small>}
      </div>
      {gpuCards}
    </div>
  </section>;
}
