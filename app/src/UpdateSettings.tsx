import { getAppLanguage, t } from "./language";
import { AlertTriangle, Check, Download } from "lucide-react";

export type AppUpdate = {
  currentVersion: string;
  availableVersion: string | null;
  installReady?: boolean;
  notes?: string | null;
  notesEn?: string | null;
  state: "available" | "current" | "unpublished";
};

export function localizedUpdateNotes(update: AppUpdate | null) {
  const preferred = getAppLanguage() === "en" ? update?.notesEn : update?.notes;
  return preferred ?? update?.notes ?? update?.notesEn;
}

export type AppUpdateProgress =
  | { phase: "checking" | "verifying" | "awaitingRestart" | "installing" }
  | { phase: "downloading"; downloadedBytes: number; totalBytes: number | null };

export type RuntimeComponent = "llama" | "cuda";
export type RuntimeProgress =
  | { phase: "checking" | "preparing" | "installing" }
  | { phase: "downloading"; component: RuntimeComponent; downloadedBytes: number; totalBytes: number };
export type RuntimeUpdate = {
  runtimeMissing?: boolean;
  currentBuild: number | null;
  latestBuild: number;
  updateAvailable: boolean | null;
  cudaUpdateAvailable: boolean;
  cudaDigest: string;
  isPrerelease?: boolean;
};

export function AppUpdateSettings({ update, checking, installing, progress, installBlocked, onCheck, onInstall }: {
  update: AppUpdate | null;
  checking: boolean;
  installing: boolean;
  progress: AppUpdateProgress | null;
  installBlocked: boolean;
  onCheck: () => void;
  onInstall: () => void;
}) {
  const notes = localizedUpdateNotes(update);
  return <section className="update-section" aria-labelledby="app-update-heading">
    <h2 id="app-update-heading">{t("Nemory Model Server – Updates")}</h2>
    <p>{t("Die Updatequelle wird beim Start und auf Wunsch geprüft.")}</p>
    <div className="update-actions">
      <button className="button" disabled={checking || installing} onClick={onCheck}>{checking ? t("Wird geprüft …") : t("Nach Updates suchen")}</button>
      <span className={"app-update-status " + (update?.state === "current" ? "update-current" : update?.state === "available" ? "update-warning" : "update-muted")} role="status">
        {update?.state === "current" && <Check size={16} aria-hidden="true" />}
        {update?.state === "available" && <AlertTriangle size={16} aria-hidden="true" />}
        <span>
        {!update ? null : update.state === "available" ? "Version " + update.availableVersion + t(" ist verfügbar.")
          : update.state === "unpublished" ? t("Noch kein Update veröffentlicht")
          : t("Die installierte Version ist aktuell.")}
        </span>
      </span>
      {update?.state === "available" && update.installReady &&
        <button className="primary" disabled={checking || installing || installBlocked} onClick={onInstall}>{t("Aktualisieren")}</button>}
    </div>
    {progress && <AppInstallProgress progress={progress} />}
    <p className="update-version">{update && <>{t("Installierte Version:")}{" "}{update.currentVersion}
      {update.state === "available" && !update.installReady && t(" · In-App-Installation ist für diesen Build nicht eingerichtet.")}
    </>}</p>
    {notes && update?.state === "current" && update.availableVersion === update.currentVersion &&
      <details className="app-release-notes">
        <summary>{t("Änderungen in Version {0}", [update.currentVersion])}</summary>
        <p>{notes}</p>
      </details>}
  </section>;
}

function AppInstallProgress({ progress }: { progress: AppUpdateProgress }) {
  if (progress.phase === "downloading") {
    const label = t("App-Update wird heruntergeladen …");
    const { downloadedBytes, totalBytes } = progress;
    return <div className="runtime-install-progress app-update-progress">
      <div className="runtime-progress-label"><span role="status">{label}</span>
        <span className="runtime-progress-percent">{totalBytes
          ? Math.floor(100 * downloadedBytes / totalBytes) + " %"
          : Math.floor(downloadedBytes / 1048576) + " MiB"}</span></div>
      <progress aria-label={label} value={totalBytes ? downloadedBytes : undefined} max={totalBytes || undefined} />
    </div>;
  }
  const label = progress.phase === "verifying" ? t("Signatur wird geprüft …")
    : progress.phase === "awaitingRestart" ? t("Neustartbestätigung steht aus.")
    : progress.phase === "installing" ? t("Update wird installiert …") : t("Update wird vorbereitet …");
  return <div className="runtime-install-progress app-update-progress">
    <span role="status">{label}</span>
    {progress.phase !== "awaitingRestart" && <progress aria-label={label} />}
  </div>;
}

function RuntimeInstallProgress({ progress }: { progress: RuntimeProgress | null }) {
  if (progress?.phase === "downloading") {
    const packageName = progress.component === "llama" ? "llama.cpp" : "CUDA";
    const label = t("{0} wird heruntergeladen …", [packageName]);
    const percent = Math.floor(100 * progress.downloadedBytes / progress.totalBytes);
    return <div className="runtime-install-progress">
      <div className="runtime-progress-label"><span role="status">{label}</span><span className="runtime-progress-percent">{percent} %</span></div>
      <progress aria-label={label} value={progress.downloadedBytes} max={progress.totalBytes} />
    </div>;
  }
  const label = progress?.phase === "preparing" ? t("Paket wird geprüft und vorbereitet …")
    : progress?.phase === "installing" ? t("Laufzeit wird installiert …") : t("Update wird vorbereitet …");
  return <div className="runtime-install-progress runtime-progress-label" role="status">
    <span className="button-spinner" aria-hidden="true" />{label}
  </div>;
}

export function RuntimeUpdateSettings({ update, missing, busy, checking, failed, installing, progress, installBlocked, onCheck, onInstall }: {
  update: RuntimeUpdate | null;
  missing: boolean;
  busy: boolean;
  checking: boolean;
  failed: boolean;
  installing: RuntimeComponent | null;
  progress: RuntimeProgress | null;
  installBlocked: boolean;
  onCheck: () => void;
  onInstall: (component: RuntimeComponent) => void;
}) {
  if (missing) return <section className="update-section" aria-labelledby="runtime-update-heading">
    <h2 id="runtime-update-heading">{t("Laufzeiten & Updates")}</h2>
    <div className="runtime-update-layout">
      <button type="button" className="button" disabled={busy || installBlocked} onClick={() => onInstall("llama")}>{t("Laufzeit installieren")}</button>
      {installing ? <RuntimeInstallProgress progress={progress} /> :
        <span className="runtime-update-summary update-warning" role="status"><AlertTriangle size={16} aria-hidden="true" />{t("Laufzeit fehlt")}</span>}
    </div>
  </section>;
  const components: { id: RuntimeComponent; label: string; version: string; available: boolean | null }[] = [
    { id: "llama", label: "llama.cpp", version: update?.currentBuild ? "b" + update.currentBuild : "", available: update?.updateAvailable ?? null },
    { id: "cuda", label: "CUDA", version: update ? "12.4" : "", available: update?.cudaUpdateAvailable ?? null },
  ];
  const hasUpdate = components.some(row => row.available === true);
  const allCurrent = components.every(row => row.available === false);
  return <section className="update-section" aria-labelledby="runtime-update-heading">
    <h2 id="runtime-update-heading">{t("Laufzeiten & Updates")}</h2>
    <div className="runtime-update-layout">
      <button className="button" disabled={busy} onClick={onCheck}>{checking ? t("Wird geprüft …") : t("Auf Updates prüfen")}</button>
      <span className={"runtime-update-summary " + (hasUpdate ? "update-warning" : "update-current")} role="status">
        {hasUpdate ? <><AlertTriangle size={16} aria-hidden="true" /><span>{t("Laufzeit-Update verfügbar")}</span></>
          : allCurrent ? t("Laufzeiten aktuell") : null}
      </span>
      <table className="runtime-update-table" aria-label={t("Laufzeit-Updates")}>
        <colgroup><col className="runtime-component-column" /><col /></colgroup>
        <tbody>
          {components.map(row => <tr key={row.id}>
            <th scope="row">
              <span>{row.label}</span>{row.version && <small>{row.version}</small>}
            </th>
            <td>
              {installing === row.id ? <RuntimeInstallProgress progress={progress} />
                : row.available === true ? (
                  <button type="button" className="runtime-update-state runtime-update-download" disabled={busy || installBlocked}
                    aria-label={row.label + t("-Update installieren")} title={row.id === "llama" && update?.isPrerelease ? t("Vorabversion") : undefined} onClick={() => onInstall(row.id)}>
                    <AlertTriangle size={15} aria-hidden="true" />
                    <span className="runtime-state-text">{t("Update verfügbar")}{row.id === "llama" && update?.isPrerelease && <small>{t("Vorabversion")}</small>}</span>
                    <Download size={15} aria-hidden="true" />
                  </button>
                ) : row.available === false ? (
                  <span className="runtime-update-state runtime-update-current"><Check size={16} aria-hidden="true" /><span className="runtime-state-text">{t("Aktuell")}</span></span>
                ) : <span className="runtime-update-state update-muted"><span className="runtime-state-text">{checking ? t("Wird geprüft …") : failed ? t("Status nicht verfügbar") : t("Stand unbekannt")}</span></span>}
            </td>
          </tr>)}
        </tbody>
      </table>
    </div>
  </section>;
}
