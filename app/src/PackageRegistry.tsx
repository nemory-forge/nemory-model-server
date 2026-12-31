import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Download, PackageCheck, RefreshCw } from "lucide-react";
import { t, errorText, getAppLanguage } from "./language";

export type RegistryAsset = { path: string; size: number; sha256: string; repo?: string; revision?: string };
type Runtime = "llama" | "strata";
type Role = "projector" | "ple" | "draft" | "auxiliary" | "mtp" | "loop" | "strataVision";
type Layout = { runtime: Runtime; parts: RegistryAsset[]; options: {role: Role; required: boolean; files: RegistryAsset[]}[] };
export type RegisteredVariant = { repo: string; revision: string; label: string; main: RegistryAsset; layouts: Layout[] };
type RegistryStatus = { sequence: number | null; variants: number; configured: boolean };
const roleLabels = {projector: "Vision-Zusatzdatei", ple: "n-Gram-Zusatzdatei", draft: "Draft-Modell", auxiliary: "Zusatzdatei", mtp: "MTP", loop: "Loop", strataVision: "Vision-Zusatzdatei"};
const size = (n: number) => `${(n / 1024 ** 3).toLocaleString(getAppLanguage(), { maximumFractionDigits: 3 })} GiB`;
const assetName = (file: RegistryAsset) => file.repo ? `${file.repo}/${file.path}` : file.path;
const errorMessage = (error: unknown) => errorText(String(error), getAppLanguage());

export function RegisteredPackage({variant, disabled, busy, local, submit}: {
  variant: RegisteredVariant; disabled: boolean; busy?: boolean; local?: boolean;
  submit: (runtime: Runtime, selections: string[]) => void;
}) {
  const [runtime, setRuntime] = useState(variant.layouts[0].runtime);
  const [selected, setSelected] = useState<Partial<Record<Role, string>>>({});
  const layout = variant.layouts.find(option => option.runtime === runtime) ?? variant.layouts[0];
  const choice = (group: Layout["options"][number]) => selected[group.role] ?? (group.required ? group.files[0].path : "");
  const files = [variant.main, ...layout.parts, ...layout.options.flatMap(group => group.files.filter(file => file.path === choice(group)))];
  return <section className="package-picker">
    <div className="package-heading">
      <div><div className="eyebrow">{t("PAKETREGISTER")}</div><h2>{variant.label}</h2></div>
      <button type="button" className="primary" disabled={disabled || busy} onClick={() => submit(layout.runtime, layout.options.map(choice).filter(Boolean))}>
        {local ? <PackageCheck size={16}/> : <Download size={16}/>}
        {t(busy ? "Wird vorbereitet …" : local ? "Registriertes Paket hinzufügen" : "Modellpaket herunterladen")}
      </button>
    </div>
    {variant.layouts.length > 1 && <label className="field">{t("Laufzeit")}<select value={layout.runtime} onChange={event => {
      setRuntime(event.target.value as Runtime); setSelected({});
    }}>{variant.layouts.map(item => <option key={item.runtime} value={item.runtime}>{item.runtime === "llama" ? "llama.cpp" : "Strata"}</option>)}</select></label>}
    <div className="package-compact"><small>{layout.runtime === "llama" ? "llama.cpp" : "Strata"} · {t("{0} Paketdateien", [files.length])} · {size(files.reduce((sum, file) => sum + file.size, 0))}</small></div>
    {layout.options.map(group => <label className="field" key={group.role}>{t(roleLabels[group.role])}
      <select value={choice(group)} disabled={busy} onChange={event => setSelected({...selected, [group.role]: event.target.value})}>
        {!group.required && <option value="">{t("Keine")}</option>}
        {group.files.map(file => <option value={file.path} key={file.path}>{assetName(file)} · {size(file.size)}</option>)}
      </select>
    </label>)}
    <details><summary>{t("Paketdateien")}</summary><ul>{files.map(file => <li key={file.path}>{assetName(file)}</li>)}</ul></details>
  </section>;
}

export function LocalRegisteredPackage({file, modelRoot, serverRoot, busy, registered, onAdded, fallback}: {
  file: string; modelRoot: string; serverRoot: string; busy: boolean; registered: boolean;
  onAdded: (id: string) => Promise<void>; fallback: React.ReactNode;
}) {
  const [variants, setVariants] = useState<RegisteredVariant[]>();
  const [error, setError] = useState("");
  const [adding, setAdding] = useState(false);
  useEffect(() => {
    if (!registered) return;
    let current = true;
    void invoke<{variants: RegisteredVariant[]}>("inspect_registered_model", {modelRoot, modelFile: file})
      .then(result => {if (current) setVariants(result.variants);})
      .catch(error => {if (current) {setVariants([]); setError(errorMessage(error));}});
    return () => {current = false;};
  }, [file, modelRoot, registered]);
  async function add(variant: RegisteredVariant, runtime: Runtime, selections: string[]) {
    setError(""); setAdding(true);
    try {
      const id = await invoke<string>("add_registered_model", {serverRoot, modelRoot, modelFile: file,
        request: {repo: variant.repo, revision: variant.revision, main: variant.main.path, runtime, selections}});
      await onAdded(id);
    } catch (error) {setError(errorMessage(error));}
    finally {setAdding(false);}
  }
  if (!registered) return fallback;
  return <>
    {error && <p className="alert" role="alert">{error}</p>}
    {!variants ? <p role="status">{t("Paketregister wird geprüft …")}</p> :
      variants.length ? variants.map(variant =>
        <RegisteredPackage key={`${variant.repo}/${variant.revision}/${variant.main.path}`} variant={variant}
          local disabled={busy || !serverRoot} busy={adding} submit={(runtime, selections) => void add(variant, runtime, selections)}/>) : fallback}
  </>;
}

type StoreUsage = {sharedBytes: number; reclaimableBytes: number; reclaimable: unknown[]};
type Adoption = {candidates: unknown[]; savingsBytes: number};
export function PackageRegistrySettings({modelRoot, serverRoot, disabled, confirmAction, onRefresh}: {
  modelRoot: string; serverRoot: string; disabled: boolean; onRefresh: () => void;
  confirmAction: (message: string, title?: string, label?: string) => Promise<boolean>;
}) {
  const [status, setStatus] = useState<RegistryStatus>();
  const [usage, setUsage] = useState<StoreUsage>();
  const [working, setWorking] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    let current = true;
    void invoke<RegistryStatus>("package_registry_status").then(value => {if (current) setStatus(value);}, () => {});
    setUsage(undefined);
    if (modelRoot) void invoke<StoreUsage>("model_store_usage", {modelRoot}).then(value => {if (current) setUsage(value);}, () => {});
    return () => {current = false;};
  }, [modelRoot]);
  async function perform(action: () => Promise<void>) {
    setWorking(true); setError("");
    try {await action();}
    catch(error) {setError(errorMessage(error));}
    finally {setWorking(false);}
  }
  return <section className="access-card">
    <div className="section-title"><h2>{t("Paketregister und Modellspeicher")}</h2>
      <button className="button" disabled={disabled || working || !status?.configured} onClick={() => void perform(async () => {
        setStatus(await invoke<RegistryStatus>("refresh_package_registry")); onRefresh();
      })}><RefreshCw size={15}/>{t("Paketregister aktualisieren")}</button>
    </div>
    {status && <p role="status">{status.sequence ? t("Registerstand {0} · {1} Varianten", [status.sequence, status.variants]) :
      t(status.configured ? "Noch kein signierter Registerstand geladen." : "Für diesen Build ist kein Paketregister-Prüfschlüssel eingerichtet.")}</p>}
    {usage && <div className="facts"><span>{t("Im gemeinsamen Speicher erfasst")}</span><b>{size(usage.sharedBytes)}</b>
      <span>{t("Ohne Dateiverweis, freigebbar")}</span><b>{size(usage.reclaimableBytes)}</b></div>}
    <div className="buttons">
      <button className="button" disabled={disabled || working || !modelRoot} onClick={() => void perform(async () =>
        setUsage(await invoke<StoreUsage>("model_store_usage", {modelRoot}))) }>{t("Speicher prüfen")}</button>
      <button className="button" disabled={disabled || working || !modelRoot || !serverRoot} onClick={() => void perform(async () => {
        const plan = await invoke<Adoption>("preview_model_store_adoption", {modelRoot});
        if (!plan.candidates.length) {setError(t("Keine zusammenführbaren Downloadkopien gefunden.")); return;}
        if (!await confirmAction(t("{0} durch geprüfte gemeinsame Dateien einsparen? Die bisherigen Pfade bleiben gültig.", [size(plan.savingsBytes)]),
          t("Downloadkopien zusammenführen"), t("Zusammenführen"))) return;
        await invoke("adopt_model_store_copies", {modelRoot, serverRoot, expected: plan.candidates});
        setUsage(await invoke<StoreUsage>("model_store_usage", {modelRoot}));
        onRefresh();
      })}>{t("Downloadkopien zusammenführen")}</button>
      <button className="button" disabled={disabled || working || !usage?.reclaimable.length} onClick={() => void perform(async () => {
        if (!usage || !await confirmAction(t("{0} ohne Dateiverweis dauerhaft freigeben?", [size(usage.reclaimableBytes)]),
          t("Modellspeicher bereinigen"), t("Freigeben"))) return;
        setUsage(await invoke<StoreUsage>("reclaim_model_store", {modelRoot, expected: usage.reclaimable}));
        onRefresh();
      })}>{t("Modellspeicher bereinigen")}</button>
    </div>
    {error && <p className="alert" role="status">{error}</p>}
  </section>;
}
