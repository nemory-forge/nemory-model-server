import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Cpu, HardDrive, MemoryStick } from "lucide-react";
import { getAppLanguage, t } from "./language";

type Capacity = { available: number; total: number };
type SystemActivity = {
  cpuPercent: number | null;
  memory: Capacity | null;
  disk: (Capacity & { drive: string | null; readBytesPerSecond: number | null }) | null;
};
type MetricSample = { at: number; value: number | null };
export type MetricHistory = MetricSample[];
const historyMs = 60_000;
const gibibyte = 1024 ** 3;
const tebibyte = 1024 ** 4;

export function appendSample(history: MetricHistory, value: number | null, at = Date.now()): MetricHistory {
  return [...history.filter(sample => sample.at > at - historyMs && sample.at < at), { at, value }];
}

export function formatGiB(bytes: number) {
  return new Intl.NumberFormat(getAppLanguage(), { minimumFractionDigits: 1, maximumFractionDigits: 1 })
    .format(bytes / gibibyte);
}

export function Sparkline({ history, max }: { history: MetricHistory; max?: number }) {
  if (history.filter(sample => sample.value !== null).length < 2) return null;
  const end = history[history.length - 1].at;
  const span = Math.max(1, end - history[0].at);
  const ceiling = max ?? Math.max(1, ...history.map(sample => sample.value ?? 0));
  let hasPrevious = false;
  const path = history.map(({at, value}) => {
    if (value === null) {
      hasPrevious = false;
      return "";
    }
    const x = (1 - (end - at) / span) * 100;
    const y = 22 - Math.min(1, value / ceiling) * 20;
    const point = [hasPrevious ? "L" : "M", x.toFixed(2), y.toFixed(2)].join(" ");
    hasPrevious = true;
    return point;
  }).join(" ");
  return <svg className="overview-sparkline" data-idle={history.every(sample => !sample.value) || undefined}
    viewBox="0 0 100 24" preserveAspectRatio="none" aria-hidden="true">
    <path d={path} vectorEffect="non-scaling-stroke" />
  </svg>;
}

export function UsageBar({ used, total }: { used: number; total: number }) {
  if (total <= 0) return null;
  return <div className="overview-meter" aria-hidden="true">
    <span style={{ width: Math.min(100, Math.max(0, used / total * 100)) + "%" }} />
  </div>;
}

function freeSpaceLabel(bytes: number) {
  const formatter = new Intl.NumberFormat(getAppLanguage(), { maximumFractionDigits: 1 });
  return bytes >= tebibyte
    ? t("{0} TiB frei", [formatter.format(bytes / tebibyte)])
    : t("{0} GiB frei", [formatter.format(bytes / gibibyte)]);
}

export function SystemStatus({ modelRoot }: { modelRoot: string }) {
  const [sample, setSample] = useState<SystemActivity | null>(null);
  const [cpuHistory, setCpuHistory] = useState<MetricHistory>([]);
  const [diskHistory, setDiskHistory] = useState<MetricHistory>([]);

  useEffect(() => {
    let active = true;
    let pending = false;
    async function poll() {
      if (pending) return;
      pending = true;
      const value = await invoke<SystemActivity>("system_activity", { modelRoot: modelRoot || null }).catch(() => null);
      pending = false;
      if (!active) return;
      const at = Date.now();
      setSample(value);
      setCpuHistory(history => appendSample(history, value?.cpuPercent ?? null, at));
      setDiskHistory(history => appendSample(history, value?.disk?.readBytesPerSecond ?? null, at));
    }
    void poll();
    const timer = setInterval(() => void poll(), 2500);
    return () => { active = false; clearInterval(timer); };
  }, [modelRoot]);

  const memory = sample?.memory;
  const disk = sample?.disk;
  const usedMemory = memory ? memory.total - memory.available : 0;
  const locale = new Intl.NumberFormat(getAppLanguage(), { maximumFractionDigits: 1 });
  const unavailable = t("Nicht verfügbar");
  return <section className="overview-system" aria-labelledby="system-status-heading">
    <h2 id="system-status-heading">{t("Systemstatus")}</h2>
    <div className="overview-system-grid">
      <div className="access-card overview-stat">
        <h3><Cpu size={17} aria-hidden="true" />{t("CPU")}</h3>
        <div className="overview-metric-line">
          <strong>{sample?.cpuPercent == null ? unavailable : t("{0} %", [locale.format(sample.cpuPercent)])}</strong>
          <Sparkline history={cpuHistory} max={100} />
        </div>
      </div>
      <div className="access-card overview-stat">
        <h3><MemoryStick size={17} aria-hidden="true" />{t("Arbeitsspeicher")}</h3>
        <strong>{memory ? t("{0} / {1} GiB", [formatGiB(usedMemory), formatGiB(memory.total)]) : unavailable}</strong>
        {memory && <UsageBar used={usedMemory} total={memory.total} />}
      </div>
      <div className="access-card overview-stat">
        <h3><HardDrive size={17} aria-hidden="true" />{disk?.drive ? t("Modelllaufwerk {0}", [disk.drive]) : t("Modelllaufwerk")}</h3>
        <strong>{disk ? freeSpaceLabel(disk.available) : unavailable}</strong>
        {disk && <div className="overview-metric-line">
          <small>{disk.readBytesPerSecond == null ? t("Leseaktivität nicht verfügbar") :
            t("Lesen {0} MB/s", [locale.format(disk.readBytesPerSecond / 1e6)])}</small>
          <Sparkline history={diskHistory} />
        </div>}
      </div>
    </div>
  </section>;
}
