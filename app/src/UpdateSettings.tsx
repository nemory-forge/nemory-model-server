import { getAppLanguage, t } from "./language";
import { AlertTriangle, Check, Download } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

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

export type RuntimeComponent = "llama" | "cuda" | "vulkan" | "strata";
type StrataVersions = {controlVersion:string; engineVersion:string; qwen4Version:string; glimmerVersion?:string|null};
export type StrataUpdate = StrataVersions & {sequence:number; updateAvailable:boolean; installed:boolean; repairRequired?:boolean};
export type RuntimeProgress =
  | { phase: "checking" | "preparing" | "installing" }
  | { phase: "downloading"; component: RuntimeComponent; downloadedBytes: number; totalBytes: number };
export type VulkanUpdate = {
  runtimeMissing: boolean;
  currentBuild: number | null;
  latestBuild: number;
  updateAvailable: boolean;
  digest: string;
  isPrerelease: boolean;
};
export type RuntimeUpdate = {
  vulkan?: VulkanUpdate | null;
  runtimeMissing?: boolean;
  currentBuild: number | null;
  latestBuild: number;
  updateAvailable: boolean | null;
  cudaUpdateAvailable: boolean;
  cudaDigest: string;
  isPrerelease?: boolean;
};

export function runtimeUpdateQueue(update: RuntimeUpdate | null, strata?: StrataUpdate | null): RuntimeComponent[] {
  const queue: RuntimeComponent[] = [];
  if (update && !update.runtimeMissing) {
    if (update.updateAvailable === true) queue.push("llama");
    // The llama.cpp installer already includes the CUDA package when needed.
    else if (update.currentBuild && update.cudaUpdateAvailable) queue.push("cuda");
  }
  if (update?.vulkan?.updateAvailable && !update.vulkan.runtimeMissing) queue.push("vulkan");
  if (strata?.installed && strata.updateAvailable) queue.push("strata");
  return queue;
}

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
        <button className="primary" disabled={checking || installing || installBlocked} onClick={onInstall}>{t("App aktualisieren")}</button>}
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
    const packageName = {llama:"llama.cpp",vulkan:"AMD (Vulkan)",strata:"Strata",cuda:"CUDA"}[progress.component];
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

type StrataInstallation = { controlFound: boolean; controlVersion: string | null; repairRequired?:boolean; runtimeReady?:boolean;
  managed?: (StrataVersions & {sequence?:number})|null };

const strataComponents = [
  ["controlVersion", "Strata Control"],
  ["engineVersion", "Allgemeine Engine"],
  ["qwen4Version", "Qwen4"],
  ["glimmerVersion", "Muse Glimmer"],
] as const;

function StrataComponentVersions({local, offer, verified}: {
  local: StrataInstallation | null | undefined;
  offer: StrataUpdate | null;
  verified: StrataUpdate | null;
}) {
  return <dl className="strata-component-versions" aria-label={t("Strata-Komponenten")}>
    {strataComponents.map(([key,label]) => {
      const version = verified?.[key] ?? local?.managed?.[key] ?? (key === "controlVersion" ? local?.controlVersion : null);
      const offered = offer?.updateAvailable ? offer[key] : null;
      const target = offered && offered !== version ? offered : null;
      const versionLabel = version ?? t(target ? "Fehlt" : offer && key === "glimmerVersion" && !offer.glimmerVersion ? "Nicht angeboten" : "Unbekannt");
      return <div key={key}>
        <dt>{t(label)}</dt>
        <dd>
          <span>{versionLabel}</span>
          {target && <span className="strata-component-target" title={t("Update auf {0}", [target])}>
            <span aria-hidden="true">→ </span>{target}
          </span>}
        </dd>
      </div>;
    })}
  </dl>;
}

export function RuntimeUpdateSettings({ serverRoot, strataOffer, strataError, strataChecking, update, missing, busy, checking, failed, installing, progress, installBlocked, onCheck, onInstall, onInstallAll }: {
  serverRoot: string;
  strataOffer: StrataUpdate | null;
  strataError: string;
  strataChecking: boolean;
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
  onInstallAll: () => void;
}) {
  const [strataCheck, setStrataCheck] = useState(0);
  const [strataResult, setStrataResult] = useState<{root: string; check: number; status: StrataInstallation | null}>();
  useEffect(() => {
    if (!serverRoot) return;
    let active = true;
    const finish = (status: StrataInstallation | null) => {
      if (active) setStrataResult({root: serverRoot, check: strataCheck, status: status ?? null});
    };
    void invoke<StrataInstallation>("get_strata_runtime_status", {serverRoot}).then(finish, () => finish(null));
    return () => {active = false;};
  }, [serverRoot, strataCheck, strataOffer]);
  const strata = strataResult?.root === serverRoot && strataResult?.check === strataCheck ? strataResult.status : undefined;
  const strataLabel = !serverRoot || strata === null ? t("Status nicht verfügbar") : strata === undefined ? t("Wird geprüft …")
    : strata.repairRequired ? t("Installation unvollständig")
    : strata.runtimeReady ? t("Stand unbekannt") : strata.controlFound ? t("Strata Control gefunden") : t("Strata Control fehlt");

  const verifiedStrata = strataOffer?.installed && !strataOffer.updateAvailable ? strataOffer : null;
  const strataIsCurrent = !!verifiedStrata;
  const strataAction = t(strataOffer?.repairRequired ? "Strata reparieren" : strataOffer?.installed ? "Strata aktualisieren" : "Strata installieren");
  const showStrataComponents = !!(strata?.managed || strataOffer);
  const managed = strata?.managed;
  const packageSequence = managed && (!verifiedStrata || strataComponents.every(([key]) =>
    !verifiedStrata[key] || verifiedStrata[key] === managed[key])) ? managed.sequence : undefined;
  const components: {
    id: RuntimeComponent; label: string; version?: string; targetVersion?: string; available: boolean | null;
    missing?: boolean; prerelease?: boolean; actionLabel?: string; actionText?: string; statusText?: string; statusDetail?:string;
  }[] = [
    { id: "llama", label: "llama.cpp", version: update?.currentBuild ? "b" + update.currentBuild : "", targetVersion: update?.latestBuild ? "b" + update.latestBuild : "", available: missing ? true : update?.updateAvailable ?? null, missing, prerelease:update?.isPrerelease },
    { id: "cuda", label: "CUDA", version: update && !missing ? "12.4" : "", targetVersion: "12.4", available: missing ? null : update?.cudaUpdateAvailable ?? null },
    { id: "vulkan", label: "AMD (Vulkan)", version: update?.vulkan?.currentBuild ? "b" + update.vulkan.currentBuild : "", targetVersion: update?.vulkan?.latestBuild ? "b" + update.vulkan.latestBuild : "", available: update?.vulkan?.updateAvailable ?? null, missing:update?.vulkan?.runtimeMissing, prerelease:update?.vulkan?.isPrerelease },
    { id: "strata", label: "Strata", version: showStrataComponents ? undefined : strata?.controlVersion ?? undefined,
      available: strataOffer?.updateAvailable ? true : strataIsCurrent ? false : null,
      missing: !strataOffer?.installed, actionLabel: strataAction,
      actionText: !strataOffer?.installed || strataOffer.repairRequired ? strataAction : undefined,
      statusText: strataChecking ? t("Wird geprüft …") : strataError && !strata?.repairRequired ? t("Status nicht verfügbar") : strataLabel,
      statusDetail: strataError || undefined },
  ];
  const installed = components.filter(row => !row.missing && row.available !== null);
  const hasUpdate = installed.some(row => row.available === true);
  const unverifiedStrata = (strata?.runtimeReady || strata?.repairRequired) && !strataIsCurrent;
  const allCurrent = installed.length > 0 && installed.every(row => row.available === false) && !unverifiedStrata;
  return <section className="update-section" aria-labelledby="runtime-update-heading">
    <h2 id="runtime-update-heading">{t("Laufzeiten & Updates")}</h2>
    <div className="runtime-update-layout">
      <div className="runtime-update-buttons">
        <button className="button" disabled={busy} onClick={() => {setStrataCheck(check => check + 1); onCheck();}}>{checking ? t("Wird geprüft …") : t("Auf Updates prüfen")}</button>
        <button className="button" disabled={busy || installBlocked || !runtimeUpdateQueue(failed ? null : update,strataOffer).length} onClick={onInstallAll}>{t("Alle aktualisieren")}</button>
      </div>
      <span className={"runtime-update-summary " + (hasUpdate ? "update-warning" : "update-current")} role="status">
        {hasUpdate ? <><AlertTriangle size={16} aria-hidden="true" /><span>{t("Laufzeit-Update verfügbar")}</span></>
          : allCurrent ? t("Geprüfte Laufzeiten aktuell") : null}
      </span>
      <table className="runtime-update-table" aria-label={t("Laufzeit-Updates")}>
        <colgroup><col className="runtime-component-column" /><col /></colgroup>
        <tbody>
          {components.map(row => <tr key={row.id} className={row.id === "strata" && showStrataComponents ? "strata-runtime-row" : undefined}>
            <th scope="row">
              <span>{row.label}</span>{row.version && <small>{row.version}</small>}
              {row.id === "strata" && packageSequence !== undefined &&
                <small className="strata-package-sequence">{t("Paketstand {0}", [packageSequence])}</small>}
            </th>
            <td>
              {installing === row.id ? <RuntimeInstallProgress progress={progress} />
                : row.available === true ? (
                  <button type="button" className="runtime-update-state runtime-update-download" disabled={busy || installBlocked}
                    aria-label={row.actionLabel ?? (row.missing ? t(row.id === "vulkan" ? "AMD/Vulkan installieren" : "Laufzeit installieren") : row.label + t("-Update installieren"))}
                    aria-description={[row.targetVersion, row.prerelease ? t("Vorabversion") : ""].filter(Boolean).join(" ") || undefined} onClick={() => onInstall(row.id)}>
                    <AlertTriangle size={15} aria-hidden="true" />
                    <span className="runtime-state-text">
                      {row.actionText ?? t(row.missing ? "Laufzeit installieren" : "Update verfügbar")}
                      {row.targetVersion && <span className="runtime-target-version">{row.targetVersion}</span>}
                      {row.prerelease && <small>{t("Vorabversion")}</small>}
                    </span>
                    <Download size={15} aria-hidden="true" />
                  </button>
                ) : row.available === false ? (
                  <span className="runtime-update-state runtime-update-current"><Check size={16} aria-hidden="true" /><span className="runtime-state-text">{t("Aktuell")}</span></span>
                ) : <span className="runtime-update-state update-muted" title={row.statusDetail}><span className="runtime-state-text">{row.statusText ?? (checking ? t("Wird geprüft …") : failed ? t("Status nicht verfügbar") : t("Stand unbekannt"))}</span></span>}
              {row.id === "strata" && showStrataComponents && <StrataComponentVersions local={strata} offer={strataOffer} verified={verifiedStrata} />}
            </td>
          </tr>)}
        </tbody>
      </table>
    </div>
  </section>;
}
