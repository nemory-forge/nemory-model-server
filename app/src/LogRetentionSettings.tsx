import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { getAppLanguage, t } from "./language";

type Limits = {days: number; limitMiB: number};
type LogStatus = Limits & {activeBytes: number; archiveBytes: number; archiveFiles: number; retained: number};
type Draft = {days: string; limitMiB: string};

function size(bytes: number) {
  const gib = bytes >= 1024 ** 3;
  const kib = bytes > 0 && bytes < 1024 ** 2;
  const value = bytes / 1024 ** (gib ? 3 : kib ? 1 : 2);
  return new Intl.NumberFormat(getAppLanguage(), {maximumFractionDigits: 1}).format(value) +
    (gib ? " GiB" : kib ? " KiB" : " MiB");
}

export function LogRetentionSettings({serverRoot, disabled, confirmAction}: {
  serverRoot: string;
  disabled: boolean;
  confirmAction: (message: string, title: string, confirmLabel: string) => Promise<boolean>;
}) {
  const [values, setValues] = useState<{root: string; status: LogStatus}>();
  const [draft, setDraft] = useState<(Draft & {root: string})>();
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{text: string; error?: boolean}>();
  const current = values?.root === serverRoot ? values.status : undefined;
  const edited = draft?.root === serverRoot ? draft : undefined;
  const days = edited?.days ?? String(current?.days ?? "");
  const limit = edited?.limitMiB ?? String(current?.limitMiB ?? "");

  useEffect(() => {
    if (!serverRoot || busy) return;
    let active = true;
    let pending = false;
    async function read() {
      if (pending) return;
      pending = true;
      try {
        const status = await invoke<LogStatus>("get_log_retention", {serverRoot});
        if (active) setValues({root: serverRoot, status});
      } catch {
        if (active) setValues(previous => previous?.root === serverRoot ? previous : undefined);
      } finally { pending = false; }
    }
    void read();
    const timer = setInterval(read, 15000);
    return () => { active = false; clearInterval(timer); };
  }, [serverRoot, busy]);

  async function run(action: "save" | "clear", settings?: Limits) {
    setBusy(true);
    setMessage(undefined);
    try {
      const status = await invoke<LogStatus>(
        action === "save" ? "set_log_retention" : "clear_log_archives",
        settings ? {serverRoot, days:settings.days, limitMib:settings.limitMiB} : {serverRoot});
      setValues({root: serverRoot, status});
      if (action === "save") setDraft(undefined);
      setMessage(status.retained
        ? {text: t("Einige Logarchive konnten nicht gelöscht werden."), error:true}
        : {text: t(action === "save" ? "Log-Aufbewahrung gespeichert." : "Logarchive gelöscht.")});
    } catch { setMessage({text: t("Log-Aktion fehlgeschlagen."), error:true}); }
    finally { setBusy(false); }
  }

  const dayCount = Number(days), limitMiB = Number(limit);
  const invalid = !Number.isInteger(dayCount) || dayCount < 1 || dayCount > 365 ||
    !Number.isInteger(limitMiB) || limitMiB < 32 || limitMiB > 10240;
  const locked = disabled || busy || !current;
  return <section aria-labelledby="log-retention-title">
    <h2 id="log-retention-title">{t("Protokolle")}</h2>
    <p>{t("Der Server archiviert laufende Logs ab 32 MiB und entfernt die ältesten Archive, wenn eine Grenze erreicht ist.")}</p>
    <div className="settings-grid">
      <label className="field">{t("Aufbewahrungsdauer (Tage)")}
        <input type="number" min={1} max={365} step={1} value={days} disabled={locked}
          onChange={event => setDraft({root:serverRoot, days:event.target.value, limitMiB:limit})}/>
      </label>
      <label className="field">{t("Archivlimit (MiB)")}
        <input type="number" min={32} max={10240} step={1} value={limit} disabled={locked}
          onChange={event => setDraft({root:serverRoot, days, limitMiB:event.target.value})}/>
      </label>
    </div>
    <p>{current ? t("Belegt: {0} insgesamt · {1} laufende Logs · {2} Archive", [
      size(current.activeBytes + current.archiveBytes), size(current.activeBytes), size(current.archiveBytes),
    ]) : t("Logstatus nicht verfügbar.")}</p>
    <div className="actions">
      <button type="button" className="button" disabled={locked || invalid ||
        (dayCount === current?.days && limitMiB === current?.limitMiB)}
        onClick={() => void run("save", {days:dayCount, limitMiB})}>{t("Log-Aufbewahrung übernehmen")}</button>
      <button type="button" className="button danger" disabled={locked || !current?.archiveFiles} onClick={async () => {
        if (await confirmAction(t("Alle archivierten Logs dauerhaft löschen? Laufende Logs bleiben erhalten."),
          t("Logarchive löschen"), t("Löschen"))) await run("clear");
      }}>{t("Logarchive jetzt löschen")}</button>
    </div>
    {message && <p role={message.error ? "alert" : "status"}>{message.text}</p>}
  </section>;
}
