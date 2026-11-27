import { changeDocumentLanguage, errorText, getAppLanguage, hasAppLanguage, saveAppLanguage, t, type AppLanguage } from "./language";
import { Fragment, useCallback, useEffect, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import { Activity, BookOpen, Boxes, ChevronRight, Database, Download, Globe2, KeyRound, LayoutGrid, LockKeyhole, Play, Plus, RefreshCw, Server, Settings, Square } from "lucide-react";
import "./App.css";
import guideHtml from "../ANLEITUNG.html?raw";
import guideEnglishBody from "../ANLEITUNG.en.html?raw";

import { installGuideNavigation } from "./guideNavigation";
import { ModelSettingsDialog, type ProfileSettings } from "./ModelSettingsDialog";
import { SetupDialog, type SetupOptions } from "./SetupDialog";
import { ConfirmDialog } from "./ConfirmDialog";
import { StatusToast } from "./StatusToast";
import { UpdateNotices } from "./UpdateNotices";
import { AppUpdateSettings, RuntimeUpdateSettings, localizedUpdateNotes, type AppUpdate, type AppUpdateProgress, type RuntimeComponent, type RuntimeProgress, type RuntimeUpdate, type VulkanUpdate } from "./UpdateSettings";
import { gpuLabel, GpuLiveOverview, GpuModeSettings, GpuOverview, type ActiveGpu, type GpuAdapterActivity, type GpuConfiguration, type GpuSettings } from "./GpuSettings";
import { ModelPackagePicker } from "./ModelPackagePicker";
import { PublisherFilter } from "./PublisherFilter";
import { modelType, fileBadges, quantizationHint, capabilityBadges, canAutoChat, canChat, modelVariants, projectorFiles, type Badge, type ReportedCapabilities } from "./catalog";

const guideEnglishHtml = guideHtml.slice(0, guideHtml.indexOf("</head>") + "</head>".length)
  .replace('lang="de"', 'lang="en"')
  .replace("Nemory Model Server – Handbuch", "Nemory Model Server – Manual") + guideEnglishBody + "</html>";
type Profile = { gpuSlot?:number|null; slotBusy?:boolean|null; id: string; state: string; path: string | null; size: number | null; configuredContext: number | null; loadedContext: number | null; modelContext: number | null; meta: { n_params?: number; ftype?: string } | null; reported?: ReportedCapabilities | null; configuredProjector?: string | null };
type ApiEvent = {time:string;endpoint:string;state:"started"|"finished"|"aborted";protocol:"HTTP"|"HTTPS";status:number;durationMs:number;model?:string|null;inputTokens?:number|null;outputTokens?:number|null;gpuSlot?:number|null;gpuDevice?:string|null};
type GpuActivity = {gpuPercent:number;vramUsedMiB:number;vramTotalMiB:number};
type StartupSettings = {taskPresent?:boolean;configAvailable?:boolean;appStart:boolean;serverStart:boolean;taskRegistered:boolean};
type NetworkSettings = { localEnabled: boolean; lanEnabled: boolean; lanAddress: string; httpPort: number; httpsPort: number; internalPort: number };
type Snapshot = { http: boolean; https: boolean; routerAvailable: boolean; runtimeMissing?: boolean; apiKeyEnabled: boolean | null; apiAvailable: boolean; keyExists: boolean; info: { version?: string; build?: string; gpus?: ActiveGpu[] } | null; profiles: Profile[]; portConflict?:string|null };
type Network = { ips: string[]; rules: { name: string; enabled: boolean; direction: string; action: string; profile: string; port: string; remote: string[] }[] };
type LocalMetadata = {gguf:Record<string,string|number>;source:{repo:string;pipeline:string|null;revision:string;tags?:string[]}|null};
type HubFile = {path:string;size:number;sha256:string|null};
type HubDetail = {id:string;revision:string;gated:boolean|string|null;pipeline:string|null;card:Record<string,unknown>|null;tags:string[]|null;gguf:{architecture:string|null;total:number|null;context_length:number|null}|null;readme:string|null;files:HubFile[];limitReached:boolean};
type PackagePlan = {repo:string;revision:string;modelFile:string;projectorFile:string|null;modelRoot:string;serverRoot:string};
type PackageJob = {repo:string;revision:string;modelFile:string;projectorFile:string|null;status:string;currentFile:string|null;completed:number;total:number;message:string};
type BulkPreview = {configSha256:string;plan:{add:{path:string;id:string;typeUnknown:boolean}[];skipped:{path:string;reason:string}[]}};
type PendingDownload = {repo:string;revision:string;file:string;downloaded:number;total:number};
type DownloadJob = {id:string;repo:string;file:string;status:string;downloaded:number;total:number;message:string;target:string};
type RemovalPlan = {modelPath:string;profiles:string[];files:string[]};
type HubPage = {models:HubModel[];nextCursor:string|null};
type HubSearch = {query:string;task:string|null;author:string|null;sort:string};
type HubModel = { id: string; downloads?: number; likes?: number; gated?: boolean | string; pipeline_tag?: string; tags?: string[] };
type Tab = "Übersicht" | "Meine Modelle" | "Modellkatalog" | "Downloads" | "API & Zugang" | "Aktivität" | "Einstellungen" | "Handbuch";
const tabs: { name: Tab; icon: typeof Server }[] = [
  { name:"Übersicht", icon:LayoutGrid }, { name:"Meine Modelle", icon:Boxes }, { name:"Modellkatalog", icon:Globe2 }, { name:"Downloads", icon:Download }, { name:"API & Zugang", icon:KeyRound }, { name:"Aktivität", icon:Activity }, { name:"Einstellungen", icon:Settings }, { name:"Handbuch", icon:BookOpen },
];
const label = (s: string) => ({loaded:t("Geladen"), unloaded:t("Nicht geladen"), loading:t("Lädt"), unloading:t("Entlädt"), sleeping:t("Ruhezustand")}[s] ?? s);
const isDraftFile = (path:string) => {const name=path.split(/[\\/]/).pop()?.toLowerCase() ?? "";return name.startsWith("eagle3-")||name.includes("-eagle3-")||name.startsWith("draft-")||name.includes("-draft-")||name.includes("speculator")};
const downloadLabel = (s:string) => ({downloading:t("Lädt"),verifying:t("Prüft SHA-256"),pausing:t("Wird pausiert"),paused:t("Pausiert"),cancelling:t("Wird abgebrochen"),cancelled:t("Abgebrochen"),registering:t("Modell wird hinzugefügt"),registration_pending:t("Modell wird später hinzugefügt"),complete:t("Geprüft und fertig"),error:t("Fehler")}[s] ?? s);
const gb = (n: number | null) => n == null ? t("Unbekannt") : `${(n / 1024 ** 3).toFixed(2)} GiB`;
const number = (n: number | null | undefined) => n == null ? t("Unbekannt") : n.toLocaleString(getAppLanguage());
const apiEventText=(e:ApiEvent)=>`${new Date(e.time).toLocaleTimeString(getAppLanguage())} · ${{"/v1/chat/completions":"Chat", "/v1/completions":t("Textgenerierung"), "/completion":t("Textgenerierung"), "/v1/embeddings":"Embeddings"}[e.endpoint] ?? e.endpoint} · ${e.protocol}${e.gpuSlot ? ` · ${t("GPU {0}", [e.gpuSlot])}${e.gpuDevice ? ` (${e.gpuDevice})` : ""}` : ""}${e.model?` · ${e.model}`:""} · ${e.state==="started"?t("gestartet"):e.state==="aborted"?t("abgebrochen"):e.status>=400?t("Fehler HTTP {0}", [e.status]):t("Übertragung beendet (HTTP {0})", [e.status])}${e.state==="started"?"":` · ${(e.durationMs/1000).toFixed(1)} s${e.inputTokens!=null&&e.outputTokens!=null?t(" · {0} Eingabe / {1} Ausgabe-Token", [number(e.inputTokens), number(e.outputTokens)]):t(" · Token nicht verfügbar")}`}`;
function CatalogBadge({badge}:{badge:Badge}) { return <span className={`catalog-badge badge-${badge.tone}`} title={badge.detail} aria-label={`${badge.label}. ${badge.detail}`}>{badge.label}</span> }
function App() {
  const [language,setLanguage]=useState(getAppLanguage);
  const selectLanguage=(next:AppLanguage)=>{saveAppLanguage(next);setLanguage(next)};
  useEffect(()=>{changeDocumentLanguage(language);void invoke("set_tray_language",{language}).catch(()=>{})},[language]);
  useEffect(()=>{const suppress=(event:MouseEvent)=>event.preventDefault();document.addEventListener("contextmenu",suppress);return()=>document.removeEventListener("contextmenu",suppress)},[]);
  const [confirmation,setConfirmation]=useState<{title:string;message:string;confirmLabel:string}|null>(null);
  const confirmationResolver=useRef<((accepted:boolean)=>void)|null>(null);
  const confirmAction=(message:string,title=t("Aktion bestätigen"),confirmLabel=t("Bestätigen"))=>{if(confirmationResolver.current)return Promise.resolve(false);return new Promise<boolean>(resolve=>{confirmationResolver.current=resolve;setConfirmation({title,message,confirmLabel})})};
  const answerConfirmation=(accepted:boolean)=>{const resolve=confirmationResolver.current;confirmationResolver.current=null;setConfirmation(null);resolve?.(accepted)};
  useEffect(()=>()=>{confirmationResolver.current?.(false);confirmationResolver.current=null},[]);
  const [tab,setTab] = useState<Tab>("Übersicht");
  const [guideSection,setGuideSection] = useState<string|null>(null);
  const [root,setRoot] = useState(() => localStorage.getItem("serverRoot") || "");
  const [rootDraft,setRootDraft] = useState(root);
  const [setupOptions,setSetupOptions]=useState<SetupOptions|null>(null);const [setupLoaded,setSetupLoaded]=useState(false);const [setupFailure,setSetupFailure]=useState("");
  const [data,setData] = useState<Snapshot | null>(null);
  const [selected,setSelected] = useState("");
  const [busy,setBusy] = useState(false);
  const [serverOperation,setServerOperation]=useState<"start"|"stop"|null>(null);
  const [error,setError] = useState("");
  const [notice,setNotice] = useState("");
  const [network,setNetwork] = useState<Network | null>(null);
  const [networkSettings,setNetworkSettings] = useState<NetworkSettings | null>(null);
  const [appEvents,setAppEvents] = useState<string[]>([]);
  const logAction = (message:string) => setAppEvents(events=>[...events.slice(-30),`${new Date().toLocaleTimeString(getAppLanguage())}  ${message}`]);
  const [last,setLast] = useState<Date | null>(null);
  const [events,setEvents] = useState<string[]>([]);
  const [apiEvents,setApiEvents]=useState<ApiEvent[]>([]);
  const [gpu,setGpu]=useState<GpuActivity|null>(null);
  const [gpuAdapters,setGpuAdapters]=useState<GpuAdapterActivity[]>([]);const [activityFilter,setActivityFilter]=useState("all");
  const [query,setQuery] = useState(""); const [hubTask,setHubTask] = useState(""); const [hubAuthor,setHubAuthor]=useState(""); const [hubSort,setHubSort]=useState("downloads");const [searchSuggestion,setSearchSuggestion]=useState(""); const [hub,setHub] = useState<HubModel[]>([]); const [hubLoading,setHubLoading] = useState(false); const [hubError,setHubError] = useState(""); const [searched,setSearched] = useState(false);
  const [hubNext,setHubNext]=useState<string|null>(null);const [activeHubSearch,setActiveHubSearch]=useState<HubSearch|null>(null);
  const [hfToken,setHfToken]=useState("");
  const [downloadStarting,setDownloadStarting]=useState(false);const [variant,setVariant]=useState("");const [packageProjector,setPackageProjector]=useState("");
  const [packageJob,setPackageJob]=useState<PackageJob|null>(null);const [packagePlan,setPackagePlan]=useState<PackagePlan|null>(()=>{try{const v=JSON.parse(localStorage.getItem("nmsPackagePlan")||"null");return v&&typeof v.repo==="string"&&typeof v.revision==="string"&&typeof v.modelFile==="string"&&typeof v.modelRoot==="string"&&typeof v.serverRoot==="string"?v:null}catch{return null}});
  const catalogDetailRef=useRef<HTMLDivElement>(null);const libraryDetailRef=useRef<HTMLDivElement>(null);const detailRequest=useRef(0);const [selectedHub,setSelectedHub]=useState("");const [detail,setDetail]=useState<HubDetail|null>(null);const [detailLoading,setDetailLoading]=useState(false);const [job,setJob]=useState<DownloadJob|null>(null);
  const [modelRoot,setModelRoot]=useState(()=>localStorage.getItem("modelRoot") || "");
  const [modelRootDraft,setModelRootDraft]=useState(modelRoot);
  const [modelLifecycle,setModelLifecycle]=useState<{loadLastModel:boolean;idleMinutes:number}|null>(null);
  const [certFingerprint,setCertFingerprint]=useState<string|null>(null);const [certExportBusy,setCertExportBusy]=useState(false);
  const [apiKeys,setApiKeys]=useState<{id:string;name:string}[]>([]);const [apiKeyName,setApiKeyName]=useState("");
  const [runtimeCheck,setRuntimeCheck]=useState<{root:string;result:RuntimeUpdate|null;pending:boolean;failed:boolean}|null>(null);
  const runtimeRequest=useRef(0);
  const runtimePendingRoot=useRef<string|null>(null);
  const [runtimeReminder,setRuntimeReminder]=useState(0);
  const [gpuConfiguration,setGpuConfiguration]=useState<GpuConfiguration|null>(null);
  const [gpuSettingsBusy,setGpuSettingsBusy]=useState(false);
  const gpuRequest=useRef(0);
  const refreshGpuConfiguration=useCallback(async()=>{
    if(!root)return;
    const request=++gpuRequest.current;
    try {
      const result=await invoke<GpuConfiguration>("get_gpu_configuration",{serverRoot:root});
      if(result?.settings && request===gpuRequest.current)setGpuConfiguration(result);
    } catch(error) {
      if(request===gpuRequest.current)setError(String(error));
    }
  },[root]);

  const selectedRuntimeCheck=runtimeCheck?.root===root ? runtimeCheck : null;
  const runtimeUpdate=selectedRuntimeCheck?.result ?? null;
  const activeGpuWorkers=gpuConfiguration?.settings.workers ?? [];
  const cudaMissing=runtimeUpdate?.runtimeMissing === true;
  const runtimeMissing=data?.runtimeMissing ?? (
    activeGpuWorkers.length ? activeGpuWorkers.some(worker=>worker.backend==="cuda" ? cudaMissing : runtimeUpdate?.vulkan?.runtimeMissing === true) : cudaMissing
  );
  const runtimeUpdateBusy=selectedRuntimeCheck?.pending ?? true;
  const [runtimeUpdateError,setRuntimeUpdateError]=useState("");
  const [nmsUpdate,setNmsUpdate]=useState<AppUpdate|null>(null);
  const [runtimeInstalling,setRuntimeInstalling]=useState<RuntimeComponent|null>(null);
  const [runtimeProgress,setRuntimeProgress]=useState<RuntimeProgress|null>(null);
  const [appReminder,setAppReminder]=useState(0);
  const appCheckPending=useRef(false);
  const availableUpdateVersion=nmsUpdate?.state==="available" ? nmsUpdate.availableVersion : null;
  const [nmsUpdateError,setNmsUpdateError]=useState("");const [nmsUpdateBusy,setNmsUpdateBusy]=useState(false);
  const [nmsInstalling,setNmsInstalling]=useState(false);
  const [nmsProgress,setNmsProgress]=useState<AppUpdateProgress|null>(null);
  const checkNmsUpdate=useCallback(async(remind=false)=>{
    if(appCheckPending.current)return;
    appCheckPending.current=true;
    setNmsUpdateBusy(true);
    setNmsUpdateError("");
    try {
      const result=await invoke<AppUpdate>("check_app_update");
      if(result){
        setNmsUpdate(result);
        if(remind)setAppReminder(value=>value+1);
      }
    } catch(error) {
      setNmsUpdate(null);
      setNmsUpdateError(String(error));
    } finally {
      appCheckPending.current=false;
      setNmsUpdateBusy(false);
    }
  },[]);
  useEffect(()=>{void checkNmsUpdate()},[checkNmsUpdate]);
  const installNmsUpdate=async()=>{
    const version=nmsUpdate?.availableVersion;
    if(!version||!nmsUpdate?.installReady||nmsUpdateBusy||nmsInstalling||runtimeInstalling)return;
    const prompt=t("Version {0} jetzt herunterladen?",[version]);
    const notes=localizedUpdateNotes(nmsUpdate);
    const message=notes ? prompt+"\n\n"+t("Änderungen in Version {0}",[version])+"\n"+notes : prompt;
    if(!await confirmAction(message,t("App aktualisieren"),t("Herunterladen")))return;
    setNmsInstalling(true);setNmsUpdateError("");
    setNmsProgress({phase:"checking"});
    const onProgress=new Channel<AppUpdateProgress>(progress=>{
      setNmsProgress(progress);
      if(progress.phase!=="awaitingRestart")return;
      void (async()=>{
        const confirmed=await confirmAction(t("Das Update ist bereit. Die App muss für die Installation neu gestartet werden. Windows kann Administratorrechte anfordern."),t("App neu starten?"),t("Jetzt neu starten"));
        try{await invoke("confirm_app_update_restart",{confirmed})}
        catch(error){setNmsUpdateError(String(error))}
      })();
    });
    try{await invoke("install_app_update",{version,language,onProgress})}
    catch(error){setNmsUpdateError(String(error))}
    finally{
      onProgress.onmessage=()=>{};
      setNmsInstalling(false);
      setNmsProgress(null);
    }
  };
  const [startup,setStartup]=useState<StartupSettings|null>(null);const [startupError,setStartupError]=useState("");const [settingsBusy,setSettingsBusy]=useState(false);
  const [modelRootError,setModelRootError]=useState("");
  const [serverRootError,setServerRootError]=useState("");const [hfTokenSaved,setHfTokenSaved]=useState(false);const [hfTokenStored,setHfTokenStored]=useState(false);
  useEffect(()=>{let live=true;void Promise.allSettled([invoke<SetupOptions>("setup_options"),invoke<{serverRoot:string;autostart:boolean;developmentPaths?:boolean;developmentModelRoot?:string|null}>("get_launch_context")]).then(([setupResult,contextResult])=>{if(!live)return;
    if(setupResult.status!=="fulfilled"||!setupResult.value){setSetupFailure(t("Die Installationsprüfung ist fehlgeschlagen. Bitte die Installation prüfen."));setSetupLoaded(true);return}
    const setup=setupResult.value;if(setup.language&&!hasAppLanguage())selectLanguage(setup.language);const context=contextResult.status==="fulfilled"?contextResult.value:null;const savedRoot=localStorage.getItem("serverRoot")||"";const savedModels=localStorage.getItem("modelRoot")||"";
    if(setup.installed&&!setup.available){setSetupFailure(t("Die mitgelieferte Serverlaufzeit ist unvollständig. Bitte die Installation reparieren."))}
    else if(setup.available&&setup.installed&&setup.installationId&&localStorage.getItem("nmsSetupInstallation")!==setup.installationId){setSetupOptions(savedRoot?{...setup,serverRoot:savedRoot,modelRoot:savedModels||setup.modelRoot,existing:true}:setup)}
    else if(!setup.installed&&context?.developmentPaths&&context.serverRoot){
      const models=context.developmentModelRoot || savedModels;
      setRoot(context.serverRoot);setRootDraft(context.serverRoot);setModelRoot(models);setModelRootDraft(models);
    }
    else if(context?.autostart&&context.serverRoot){setRoot(context.serverRoot);setRootDraft(context.serverRoot);localStorage.setItem("serverRoot",context.serverRoot);if(setup.available&&!savedModels)setSetupOptions({...setup,serverRoot:context.serverRoot,existing:true})}
    else if(setup.available&&(!savedRoot||!savedModels)){setSetupOptions(savedRoot?{...setup,serverRoot:savedRoot,existing:true}:setup)}
    else if(!savedRoot&&!setup.available){const devRoot="D:\\AI\\Server";const devModels=savedModels||"D:\\AI\\Models";setRoot(devRoot);setRootDraft(devRoot);setModelRoot(devModels);setModelRootDraft(devModels)}
    else if(savedRoot&&!savedModels&&!setup.available){const devModels="D:\\AI\\Models";setModelRoot(devModels);setModelRootDraft(devModels)}setSetupLoaded(true)});return()=>{live=false}},[]);
  const setupReady=setupLoaded&&!setupOptions&&!setupFailure;
  useEffect(()=>{
    setGpuConfiguration(null);
    if(setupReady&&root)void refreshGpuConfiguration();
    return ()=>{gpuRequest.current++};
  },[root,setupReady,refreshGpuConfiguration]);
  useEffect(()=>{if(setupReady&&root)void invoke("set_tray_root",{serverRoot:root}).catch(()=>{})},[root,setupReady]);
  useEffect(()=>{if(!setupReady||!root)return;let live=true;setHfToken("");setHfTokenSaved(false);setHfTokenStored(false);void invoke<string|null>("get_hf_token",{serverRoot:root}).then(token=>{if(live&&token){setHfToken(token);setHfTokenSaved(true);setHfTokenStored(true)}}).catch(e=>{if(live)setError(t("Hugging-Face-Token: {0}", [errorText(e)]))});return()=>{live=false}},[root,setupReady]);
  useEffect(()=>{if(tab!=="Einstellungen")return;let live=true;setStartup(null);setStartupError("");void invoke<StartupSettings>("get_startup_preferences",{serverRoot:root}).then(value=>{if(live)setStartup(value)}).catch(e=>{if(live)setStartupError(String(e))});return()=>{live=false}},[tab,root]);
  useEffect(()=>{if(tab!=="Einstellungen")return;let live=true;setModelLifecycle(null);void invoke<{loadLastModel:boolean;idleMinutes:number}>("get_model_lifecycle",{serverRoot:root}).then(v=>{if(live)setModelLifecycle(v)}).catch(e=>{if(live)setError(String(e))});return()=>{live=false}},[tab,root]);
  const saveModelLifecycle=async()=>{if(!modelLifecycle)return;setSettingsBusy(true);try{const v=await invoke<{loadLastModel:boolean;idleMinutes:number}>("set_model_lifecycle",{serverRoot:root,settings:modelLifecycle});setModelLifecycle(v);setNotice(t("Modelleinstellungen gespeichert. Die Änderungen gelten beim nächsten Serverstart."))}catch(e){setError(String(e))}finally{setSettingsBusy(false)}};
  const refreshKeys=useCallback(async()=>{setApiKeys(await invoke<{id:string;name:string}[]>("list_api_keys",{serverRoot:root}))},[root]);
  useEffect(()=>{if(tab==="API & Zugang")void refreshKeys().catch(e=>setError(String(e)))},[tab,refreshKeys]);
  const changeKey=async(action:string,id?:string)=>{if(action==="remove"&&!await confirmAction(t("Diesen API-Schlüssel endgültig entfernen?{0}", [data?.apiKeyEnabled?t(" Der Server startet neu; laufende Anfragen werden beendet."):""]),t("API-Schlüssel entfernen"),t("Entfernen")))return;if(action==="create"&&data?.apiKeyEnabled&&!await confirmAction(t("Zum Hinzufügen startet der Server neu; laufende Anfragen werden beendet."),t("API-Schlüssel erstellen"),t("Erstellen")))return;setBusy(true);try{const msg=await invoke<string>("change_api_key",{serverRoot:root,action,keyId:id??null,name:action==="create"?apiKeyName:null});setNotice(msg);if(action==="create")setApiKeyName("");await refreshKeys();await refresh()}catch(e){setError(String(e))}finally{setBusy(false)}};
  useEffect(()=>{if(tab!=="API & Zugang")return;let live=true;setCertFingerprint(null);void invoke<string>("certificate_fingerprint",{serverRoot:root}).then(value=>{if(live)setCertFingerprint(value)}).catch(()=>{});return()=>{live=false}},[tab,root]);
  const exportCertificate=async()=>{setCertExportBusy(true);setError("");try{const path=await invoke<string|null>("export_certificate",{serverRoot:root});if(path)setNotice(t("Öffentliches Zertifikat gespeichert: {0}", [path]))}catch(e){setError(String(e))}finally{setCertExportBusy(false)}};
  const browseFolder=async(purpose:"server"|"model")=>{const report=purpose==="model"?setModelRootError:setServerRootError;report("");try{const selected=await invoke<string|null>("select_folder",{purpose,initial:purpose==="server"?rootDraft:modelRootDraft,...(language==="en"?{language}:{})});if(selected!==null)(purpose==="server"?setRootDraft:setModelRootDraft)(selected)}catch(e){report(String(e))}};
  const saveModelRoot = async () => {
    const candidate = modelRootDraft.trim();
    if (!candidate) {
      setModelRootError(t("Bitte einen Modellordner eingeben."));
      return;
    }
    const activeStatuses = ["downloading", "verifying", "registering", "pausing", "cancelling"];
    if (job && activeStatuses.includes(job.status) || packageJob && ["preparing", ...activeStatuses].includes(packageJob.status)) {
      setModelRootError(t("Bitte den laufenden Download zuerst abschließen oder pausieren."));
      return;
    }
    setSettingsBusy(true);
    setModelRootError("");
    setError("");
    try {
      await invoke("model_storage", {modelRoot:candidate});
      await invoke("record_install_locations", {modelRoot:candidate});
      if (candidate !== modelRoot) {
        scanSequence.current++;
        setModelScan(null);
        setSelectedFile("");
        setProjector("");
      }
      localStorage.setItem("modelRoot", candidate);
      setModelRoot(candidate);
      setModelRootDraft(candidate);
      setNotice(t("Modellordner gespeichert. Vorhandene Modelle bleiben an ihrem bisherigen Ort."));
    } catch (error) {
      setModelRootError(String(error));
    } finally {
      setSettingsBusy(false);
    }
  };
  const saveServerRoot = async () => {
    const candidate = rootDraft.trim();
    if (!startup) {
      setServerRootError(t("Autostartstatus ist noch nicht verfügbar."));
      return;
    }
    if ((startup.appStart || startup.serverStart || startup.taskRegistered || startup.taskPresent) && candidate !== root) {
      setServerRootError(t("Bitte den Autostart vor dem Wechsel des Serververzeichnisses deaktivieren und danach erneut einrichten."));
      return;
    }
    setSettingsBusy(true);
    setServerRootError("");
    setError("");
    try {
      await invoke("set_tray_root", {serverRoot:candidate});
      await invoke("record_install_locations", {serverRoot:candidate, modelRoot});
      localStorage.setItem("serverRoot", candidate);
      setRoot(candidate);
      setRootDraft(candidate);
      setNotice(t("Serververzeichnis gespeichert."));
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      if (message === "Serververzeichnis ist nicht gültig.") {
        setServerRootError(t("Wähle den Ordner einer vorhandenen Servereinrichtung mit der Datei launcher.ps1."));
      } else {
        setServerRootError(message);
      }
    } finally {
      setSettingsBusy(false);
    }
  };
  const saveStartup=async()=>{if(!startup)return;setSettingsBusy(true);setStartupError("");try{const value=await invoke<StartupSettings>("set_startup_preferences",{serverRoot:root,preferences:{appStart:startup.appStart,serverStart:startup.serverStart}});setStartup(value);setNotice(t("Autostart gespeichert."))}catch(e){setStartupError(String(e))}finally{setSettingsBusy(false)}};
  const checkRuntimeUpdate=useCallback(async(remind=false)=>{
    if(runtimePendingRoot.current===root)return;
    runtimePendingRoot.current=root;
    const request=++runtimeRequest.current;
    setRuntimeUpdateError("");
    setRuntimeCheck(previous=>({root,result:previous?.root===root ? previous.result : null,pending:true,failed:false}));
    try {
      const result=await invoke<RuntimeUpdate>("check_runtime_update",{serverRoot:root});
      if(runtimeRequest.current===request){
        setRuntimeCheck({root,result,pending:false,failed:false});
        if(remind)setRuntimeReminder(value=>value+1);
        return result;
      }
    } catch(error) {
      if(runtimeRequest.current!==request)return;
      setRuntimeCheck(previous=>previous?.root===root ? {...previous,pending:false,failed:true} : previous);
      setRuntimeUpdateError(String(error));
    } finally {
      if(runtimeRequest.current===request)runtimePendingRoot.current=null;
    }
  },[root]);
  useEffect(()=>{
    if(!setupReady||!root)return;
    void checkRuntimeUpdate();
    return ()=>{runtimeRequest.current++;runtimePendingRoot.current=null};
  },[root,setupReady,checkRuntimeUpdate]);
  useEffect(()=>{
    let disposed=false;
    let unlisten: (()=>void)|undefined;
    void listen("nms-update-check-due",()=>{
      if(disposed||nmsInstalling||runtimeInstalling)return;
      void checkNmsUpdate(true);
      if(setupReady&&root)void checkRuntimeUpdate(true);
    }).then(stop=>{
      if(disposed)stop();
      else unlisten=stop;
    }).catch(()=>{});
    return ()=>{disposed=true;unlisten?.()};
  },[checkNmsUpdate,checkRuntimeUpdate,nmsInstalling,root,runtimeInstalling,setupReady]);
  const installRuntimeUpdate=async(component:RuntimeComponent)=>{
    if(runtimeInstalling || runtimeUpdateBusy || nmsInstalling)return;
    const offer=runtimeUpdate ?? (runtimeMissing ? await checkRuntimeUpdate() : null);
    if(!offer)return;
    if(component==="vulkan") {
      const vulkan=offer.vulkan;
      if(!vulkan?.updateAvailable)return;
      if(!await confirmAction(t("Offizielle AMD/Vulkan-Laufzeit herunterladen und installieren? Wenn sie aktiv ist, startet der Server kurz neu."),
        t("AMD/Vulkan installieren"), t("Installieren")))return;
      setRuntimeInstalling(component);
      setRuntimeUpdateError("");
      setRuntimeProgress({phase:"checking"});
      const onProgress=new Channel<RuntimeProgress>(setRuntimeProgress);
      try {
        const result=await invoke<VulkanUpdate>("install_vulkan_runtime",{
          serverRoot:root,expectedBuild:vulkan.latestBuild,expectedDigest:vulkan.digest,onProgress
        });
        setRuntimeCheck(previous=>previous?.root===root ? {root,result:{...offer,vulkan:result},pending:false,failed:false} : previous);
        setNotice(t("AMD/Vulkan-Laufzeit installiert."));
        await Promise.all([refresh(),refreshGpuConfiguration()]);
      } catch(error){setRuntimeUpdateError(String(error));}
      finally {
        onProgress.onmessage=()=>{};
        setRuntimeInstalling(null);
        setRuntimeProgress(null);
      }
      return;
    }
    const missing=offer.runtimeMissing === true;
    const title=missing ? t("Laufzeit installieren") : component==="llama" ? t("llama.cpp aktualisieren") : t("CUDA aktualisieren");
    const name=component==="llama" ? "llama.cpp b"+offer.latestBuild : t("die CUDA-12.4-Laufzeit");
    const message=missing ? t("llama.cpp und die passende CUDA-Laufzeit herunterladen und installieren?")
      : t("Jetzt ")+name+t(" herunterladen und installieren? Ein laufender Modellserver wird kurz neu gestartet.");
    if(!await confirmAction(message,title,t("Installieren")))return;
    setRuntimeInstalling(component);
    setRuntimeUpdateError("");
    setRuntimeProgress({phase:"checking"});
    const onProgress=new Channel<RuntimeProgress>(setRuntimeProgress);
    try {
      const result=await invoke<RuntimeUpdate>("install_runtime_update",{serverRoot:root,component,expectedBuild:offer.latestBuild,expectedCudaDigest:offer.cudaDigest,onProgress});
      setRuntimeCheck(previous=>previous?.root===root ? {root,result:{...result,vulkan:result.vulkan??offer.vulkan},pending:false,failed:false} : previous);
      setNotice(missing ? t("Modellserver-Laufzeit installiert.") : component==="llama" ? t("llama.cpp wurde aktualisiert.") : t("CUDA wurde aktualisiert."));
      await Promise.all([refresh(),refreshGpuConfiguration()]);
    } catch(error){setRuntimeUpdateError(String(error));}
    finally{
      onProgress.onmessage=()=>{};
      setRuntimeInstalling(null);
      setRuntimeProgress(null);
    }
  };
  const saveToken=async()=>{setSettingsBusy(true);setError("");try{await invoke("save_hf_token",{serverRoot:root,token:hfToken});setHfTokenSaved(true);setHfTokenStored(true);setNotice(t("Hugging-Face-Token geschützt gespeichert."))}catch(e){setError(String(e))}finally{setSettingsBusy(false)}};
  const clearToken=async()=>{if(!await confirmAction(t("Gespeichertes Hugging-Face-Token entfernen?")))return;setSettingsBusy(true);setError("");try{await invoke("remove_hf_token",{serverRoot:root});setHfToken("");setHfTokenSaved(false);setHfTokenStored(false);setNotice(t("Hugging-Face-Token entfernt."))}catch(e){setError(String(e))}finally{setSettingsBusy(false)}};
  const [storage,setStorage]=useState<{available:number;total:number}|null>(null);const [storageError,setStorageError]=useState("");
  const refreshStorage=useCallback(async()=>{try{const value=await invoke<{available:number;total:number}>("model_storage",{modelRoot});setStorage(value);setStorageError("")}catch(e){setStorage(null);setStorageError(String(e))}},[modelRoot]);
  useEffect(()=>{if(!setupReady||!modelRoot)return;let live=true;setStorage(null);setStorageError("");const poll=()=>{void invoke<{available:number;total:number}>("model_storage",{modelRoot}).then(value=>{if(live){setStorage(value);setStorageError("")}}).catch(e=>{if(live){setStorage(null);setStorageError(String(e))}})};const first=setTimeout(poll,400);const interval=setInterval(poll,15000);return()=>{live=false;clearTimeout(first);clearInterval(interval)}},[modelRoot,setupReady]);
  const storageInfo=<p className="storage-info">{t("Freier Speicherplatz im Modellordner:")}{" "}{storage?t("{0} von {1}", [gb(storage.available), gb(storage.total)]):storageError||t("Wird ermittelt …")}</p>;
  const [pendingDownloads,setPendingDownloads]=useState<PendingDownload[]>([]);
  const [projector,setProjector]=useState("");
  type LocalModelFile = {path:string;size:number;modelTask?:string|null;infoError?:boolean};
  const [modelScan,setModelScan]=useState<{root:string;files:LocalModelFile[];error:string}|null>(null);
  const scanSequence=useRef(0);
  const [selectedFile,setSelectedFile]=useState("");
  const currentScan=modelScan?.root===modelRoot ? modelScan : null;
  const localFiles=currentScan?.files??[];
  const scanError=currentScan?.error??"";
  const scanFiles=useCallback(async()=>{
    const request=++scanSequence.current;
    try {
      const files=await invoke<LocalModelFile[]>("scan_model_files",{modelRoot});
      if(request===scanSequence.current)setModelScan({root:modelRoot,files,error:""});
    } catch(error) {
      if(request===scanSequence.current)setModelScan({root:modelRoot,files:[],error:String(error)});
    }
  },[modelRoot]);
  useEffect(()=>{if(tab==="Meine Modelle"&&modelRoot)void scanFiles()},[tab,modelRoot,scanFiles]);
  const normalizePath=(v:string)=>v.replace(/\\/g,"/").replace(/^\/\/\?\//,"").toLowerCase();
  const unusedFiles=localFiles.filter(f=>!data?.profiles.some(p=>p.path&&normalizePath(p.path)===normalizePath(f.path)));
  const selectLocal=(path:string)=>{setSelectedFile(path);setProjector("")};
  const addAllLocal=async()=>{
    setBusy(true);setError("");let preview:BulkPreview;
    try{preview=await invoke<BulkPreview>("preview_bulk_models",{serverRoot:root,modelRoot})}
    catch(e){setError(String(e));setBusy(false);return}
    setBusy(false);
    const add=preview.plan.add,skipped=preview.plan.skipped;
    if(!add.length){setNotice(t("Keine weiteren geeigneten Modelle gefunden. {0} Dateien wurden übersprungen.", [skipped.length]));return}
    const unknown=add.filter(model=>model.typeUnknown).length;
    const names=add.slice(0,12).map(model=>`• ${model.id}`).join("\n");
    const more=add.length>12?t("\n… und {0} weitere.", [add.length-12]):"";
    const warnings=skipped.slice(0,5).map(item=>`• ${item.path.split(/[\\/]/).pop()}: ${item.reason}`).join("\n");
    const message=t("{0} {1} zum Server hinzufügen?\n\n{2}{3}{4}{5}\n\nVorhandene Dateien bleiben erhalten. Ein laufender Server liest die Modellliste ohne Neustart neu ein.", [add.length, add.length===1?t("Modell"):t("Modelle"), names, more, unknown?t("\n\nBei {0} {1} der Modelltyp unbekannt; die Eignung als Chatmodell ist nicht geprüft.", [unknown, unknown===1?t("Modell ist"):t("Modellen ist")]):"", skipped.length?t("\n\n{0} {1} übersprungen:\n{2}{3}", [skipped.length, skipped.length===1?t("Datei wird"):t("Dateien werden"), warnings, skipped.length>5?t("\n… weitere nicht angezeigt."):""]):""]);
    if(!await confirmAction(message,t("Modelle gesammelt hinzufügen"),t("Modelle hinzufügen")))return;
    setBusy(true);try{const message=await invoke<string>("add_bulk_models",{serverRoot:root,modelRoot,expected:preview});setNotice(t(message));logAction(message);await scanFiles();await refresh()}catch(e){setError(String(e))}finally{setBusy(false)}
  };
  const createLocal=async()=>{const model=localFiles.find(f=>f.path===selectedFile);const warning=!model?.modelTask?t("Der Modelltyp ist unbekannt. Die Eignung als Chatmodell ist nicht geprüft.") + "\n\n":"";if(!await confirmAction(t("{0}Das Modell wird zum Server hinzugefügt. Der Server startet neu, sobald laufende Anfragen abgeschlossen sind. Fortfahren?", [warning])))return;setBusy(true);setError("");setNotice(t("Warte auf freie Modellinstanz und füge das Modell hinzu …"));try{const message=await invoke<string>("add_local_model",{serverRoot:root,modelRoot,modelFile:selectedFile,projector:projector||null});setNotice(t(message));logAction(message);setSelectedFile("");await refresh();}catch(e){setNotice("");setError(String(e));logAction(String(e))}finally{setBusy(false)}};
  useEffect(()=>{if(tab==="Downloads")void invoke<PendingDownload[]>("pending_downloads",{modelRoot}).then(setPendingDownloads).catch(()=>setPendingDownloads([]))},[tab,modelRoot,job?.status]);
  const resumePending=async(p:PendingDownload)=>{setError("");try{await invoke("start_download",{repo:p.repo,revision:p.revision,file:p.file,modelRoot,hfToken:hfToken.trim()||null,serverRoot:root})}catch(e){setError(String(e))}};
  useEffect(()=>{if(!setupReady||!root||!modelRoot)return;let stopped=false;const reconcile=()=>{void invoke<string[]>("reconcile_auto_models",{serverRoot:root,modelRoot}).then(messages=>{const ready=messages.filter(m=>m.startsWith("Modell automatisch hinzugefügt:"));if(!stopped&&messages.length){setNotice(messages.join(" "));if(ready.length)void refresh()}}).catch(()=>{})};reconcile();const timer=setInterval(reconcile,30000);return()=>{stopped=true;clearInterval(timer)}},[root,modelRoot,setupReady]);
  const showDetail=async(repo:string)=>{if(catalogDetailRef.current)catalogDetailRef.current.scrollTop=0;const request=++detailRequest.current;setSelectedHub(repo);setDetailLoading(true);setHubError("");try{const result=await invoke<HubDetail>("hub_details",{repo,hfToken:hfToken.trim()||null});if(request===detailRequest.current){setDetail(result);const choices=modelVariants(result.files);const initial=choices.find(v=>v.recommended)?.path??(choices.length===1?choices[0].path:"");setVariant(initial);setPackageProjector(initial?projectorFiles(result.files,initial)[0]?.path??"":"")}}catch(e){if(request===detailRequest.current){setHubError(String(e));setDetail(null)}}finally{if(request===detailRequest.current)setDetailLoading(false)}};
  const startDownload=async(file:string)=>{if(!detail||downloadStarting)return;const special=fileBadges(file).filter(b=>b.tone==="warning");const type=modelType(detail.pipeline,detail.tags);const cautions=[...special.map(b=>b.detail),...(!canAutoChat(detail.pipeline)?[detail.pipeline==="image-text-to-text"?t("Vision-Modell: Bitte anschließend unter Meine Modelle die passende Vision-Zusatzdatei auswählen und das Modell manuell hinzufügen."):t("{0}: Für diesen Modelltyp wird kein Chatprofil automatisch eingerichtet.", [type.label])]:[])];if(cautions.length&&!await confirmAction(t("{0}\n\nTrotzdem herunterladen?", [cautions.join("\n\n")])))return;setDownloadStarting(true);setHubError("");try{await invoke("start_download",{repo:detail.id,revision:detail.revision,file,modelRoot,hfToken:hfToken.trim()||null,serverRoot:root});setTab("Downloads");}catch(e){setHubError(String(e))}finally{setDownloadStarting(false)}};
  useEffect(()=>{const poll=()=>invoke<DownloadJob|null>("download_status").then(setJob).catch(()=>{});void poll();const t=setInterval(poll,1000);return()=>clearInterval(t)},[]);
  useEffect(()=>{const poll=()=>invoke<PackageJob|null>("package_status").then(setPackageJob).catch(()=>{});void poll();const t=setInterval(poll,1000);return()=>clearInterval(t)},[]);
  useEffect(()=>{if(packageJob?.status==="complete"&&packagePlan&&packageJob.repo===packagePlan.repo&&packageJob.revision===packagePlan.revision&&packageJob.modelFile===packagePlan.modelFile){localStorage.removeItem("nmsPackagePlan");setPackagePlan(null);void refresh()}},[packageJob,packagePlan]);
  const startPackage=async(plan:PackagePlan)=>{if(downloadStarting)return;if(packagePlan&&(packagePlan.repo!==plan.repo||packagePlan.revision!==plan.revision||packagePlan.modelFile!==plan.modelFile||packagePlan.projectorFile!==plan.projectorFile)&&!await confirmAction(t("Ein anderes Paket ist zur Fortsetzung vorgemerkt. Den Eintrag ersetzen? Bereits heruntergeladene Dateien und Teildateien bleiben erhalten.")))return;setDownloadStarting(true);setHubError("");setError("");const previous=localStorage.getItem("nmsPackagePlan");try{localStorage.setItem("nmsPackagePlan",JSON.stringify(plan));await invoke("start_package_download",{...plan,hfToken:hfToken.trim()||null});setPackageJob(null);setPackagePlan(plan);setTab("Downloads")}catch(e){if(previous===null)localStorage.removeItem("nmsPackagePlan");else localStorage.setItem("nmsPackagePlan",previous);setHubError(String(e));setError(String(e))}finally{setDownloadStarting(false)}};

  const refresh = useCallback(async () => {
    if(!root)return;
    try { const d = await invoke<Snapshot>("server_snapshot",{ serverRoot:root }); setData(d); setLast(new Date());
      const managed = !!d.info?.gpus?.length;
      const [serverLog, apiLog, gpuStatus, adapterStatus, trayError] = await Promise.allSettled([
        invoke<string[]>("server_activity",{serverRoot:root}),
        invoke<ApiEvent[]>("api_activity",{serverRoot:root}),
        managed ? Promise.resolve(null) : invoke<GpuActivity>("gpu_activity"),
        managed ? invoke<GpuAdapterActivity[]>("gpu_adapters_activity") : Promise.resolve([]),
        invoke<string|null>("take_tray_error"),
      ]);
      setEvents(serverLog.status==="fulfilled"?serverLog.value:[]);
      setApiEvents(apiLog.status==="fulfilled"?apiLog.value:[]);
      setGpu(gpuStatus.status==="fulfilled"?gpuStatus.value:null);
      setGpuAdapters(adapterStatus.status==="fulfilled"?adapterStatus.value:[]);
      if(trayError.status==="fulfilled"&&trayError.value)setError(trayError.value); }
    catch (e) { setData(null);setError(String(e)); }
  },[root]);
  useEffect(() => { if(!setupReady)return; void refresh(); const t=setInterval(()=>void refresh(),5000); return ()=>clearInterval(t); },[refresh,setupReady]);
  useEffect(() => { if(!setupReady||!root)return; invoke<NetworkSettings>("get_network_settings",{serverRoot:root}).then(setNetworkSettings).catch(e=>setError(String(e))); },[root,setupReady]);
  const searchHub = async () => { detailRequest.current++;setSelectedHub("");setDetail(null);setDetailLoading(false);setHubLoading(true);setHubError("");setSearchSuggestion("");setSearched(true);setHubNext(null);setActiveHubSearch(null);try{let request:HubSearch={query,task:hubTask||null,author:hubAuthor.trim()||null,sort:hubSort};let page=await invoke<HubPage>("search_huggingface",{...request,cursor:null});const corrected=query.trim().replace(/\bgwen(?=\d|\b)/i,"qwen");if(!page.models.length&&corrected!==query.trim()){const suggestedRequest={...request,query:corrected};const suggested=await invoke<HubPage>("search_huggingface",{...suggestedRequest,cursor:null});if(suggested.models.length){page=suggested;request=suggestedRequest;setSearchSuggestion(t("Keine Treffer für „{0}“. Ergebnisse für „{1}“:", [query.trim(), corrected]))}}setHub(page.models);setHubNext(page.nextCursor);setActiveHubSearch(request)}catch(e){setHub([]);setHubError(String(e))}finally{setHubLoading(false)}};
  const loadMoreHub=async()=>{if(!activeHubSearch||!hubNext||hubLoading)return;setHubLoading(true);setHubError("");try{const page=await invoke<HubPage>("search_huggingface",{...activeHubSearch,cursor:hubNext});setHub(existing=>{const ids=new Set(existing.map(m=>m.id));return [...existing,...page.models.filter(m=>!ids.has(m.id))]});setHubNext(page.nextCursor)}catch(e){setHubError(t("Weitere Ergebnisse konnten nicht geladen werden: {0}", [errorText(e)]))}finally{setHubLoading(false)}};
  const removeSelectedModel=async(id:string)=>{setError("");setNotice("");setBusy(true);try{const plan=await invoke<RemovalPlan>("prepare_model_removal",{serverRoot:root,modelRoot,id});const files=plan.files.join("\n");if(!await confirmAction(t("Modell dauerhaft von der Festplatte löschen?\n\nDateien:\n{0}\n\nDiese Serverprofile werden ebenfalls entfernt:\n{1}\n\nDer Server wird neu gestartet, sobald er frei ist. Vision-Zusatzdateien bleiben erhalten. Dieser Vorgang lässt sich nicht rückgängig machen.", [files, plan.profiles.join(", ")]),t("Modell endgültig löschen?"),t("Modell löschen")))return;setNotice(t("Warte auf freien Server und entferne das Modell …"));const message=await invoke<string>("remove_model",{serverRoot:root,modelRoot,id,expected:plan});setNotice(t(message));logAction(message);setSelected("");setLocalMeta(null);await Promise.all([refresh(),scanFiles(),refreshStorage()])}catch(e){setNotice("");setError(String(e));logAction(String(e))}finally{setBusy(false)}};
  const profiles = data?.profiles ?? [];
  const loaded=profiles.find(p=>p.state==="loaded"||p.state==="sleeping");
  const activeGpus = data?.info?.gpus ?? [];
  const modelChanging = profiles.some(p => p.state === "loading" || p.state === "unloading");
  const modelWorking = profiles.some(p => p.slotBusy === true);
  const modelReady = profiles.some(p => p.state === "loaded" && p.slotBusy === false);
  const gpuLiveOverview = activeGpus.length > 0
    ? <GpuLiveOverview gpus={activeGpus} profiles={profiles} adapters={gpuAdapters} events={apiEvents}/>
    : null;
  const current=data?.profiles.find(p=>p.id===selected) ?? loaded ?? data?.profiles[0];
  const [profileSettings,setProfileSettings]=useState<{id:string;original:ProfileSettings;draft:ProfileSettings}|null>(null);const [profileError,setProfileError]=useState("");
  const openProfileSettings=async(id:string)=>{setError("");setProfileError("");setProfileSettings(null);setBusy(true);try{const settings=await invoke<ProfileSettings>("get_profile_settings",{serverRoot:root,id});setProfileSettings({id,original:settings,draft:{...settings}})}catch(e){setError(String(e))}finally{setBusy(false)}};
  const saveProfileSettings=async()=>{if(!profileSettings||!current||current.id!==profileSettings.id)return;const {id,original,draft}=profileSettings;const gpu=draft.gpuLayers.trim().toLowerCase();if(!Number.isInteger(draft.context)||(draft.context!==0&&(draft.context<512||draft.context>1048576))){setProfileError(t("Kontextgröße: 0 (Standard) oder 512 bis 1048576 Token."));return}if(!/^(auto|all|\d{1,3})$/.test(gpu)){setProfileError(t("GPU-Schichten: 0 bis 999, auto oder all verwenden."));return}if(draft.temperature!==null&&(!Number.isFinite(draft.temperature)||draft.temperature<0||draft.temperature>5)){setProfileError(t("Temperatur muss zwischen 0 und 5 liegen."));return}if(draft.maxTokens!==null&&(!Number.isInteger(draft.maxTokens)||draft.maxTokens< -1||draft.maxTokens>1048576)){setProfileError(t("Antwortlimit muss zwischen -1 und 1048576 liegen."));return}
    if (draft.fitTargetMib != null && (!Number.isInteger(draft.fitTargetMib) || draft.fitTargetMib < 0 || draft.fitTargetMib > 1048576)) {
      setProfileError(t("Die VRAM-Reserve muss zwischen 0 und 1024 GiB liegen.")); return;
    }
    if (draft.ramBudgetMib != null && (!Number.isInteger(draft.ramBudgetMib) || draft.ramBudgetMib < 128 || draft.ramBudgetMib > 1048576)) {
      setProfileError(t("Das RAM-Budget muss zwischen 0,125 und 1024 GiB liegen.")); return;
    }
    const floats: [number | null, number, number, string][] = [
      [draft.topP, 0, 1, "Top-P muss zwischen 0 und 1 liegen."],
      [draft.minP, 0, 1, "Min-P muss zwischen 0 und 1 liegen."],
      [draft.repeatPenalty, 0.01, 5, "Die Wiederholungsstrafe muss zwischen 0,01 und 5 liegen."],
    ];
    const invalid = floats.find(([value, min, max]) => value != null && (!Number.isFinite(value) || value < min || value > max));
    if (invalid) { setProfileError(t(invalid[3])); return; }
    if (draft.topK != null && (!Number.isInteger(draft.topK) || draft.topK < -1 || draft.topK > 2147483647)) {
      setProfileError(t("Top-K muss -1 oder eine nichtnegative ganze Zahl sein.")); return;
    }
    if (draft.seed != null && (!Number.isInteger(draft.seed) || draft.seed < -1 || draft.seed > 2147483647)) {
      setProfileError(t("Der Seed muss -1 oder eine nichtnegative ganze Zahl sein.")); return;
    }
    if (draft.cacheTypeV === "q8_0" && draft.flashAttention === "off" &&
        (draft.cacheTypeK !== original.cacheTypeK || draft.cacheTypeV !== original.cacheTypeV || draft.flashAttention !== original.flashAttention)) {
      setProfileError(t("Der Q8-Kontextspeicher benötigt Flash Attention. Wähle Automatisch oder An.")); return;
    }
    const settings={...draft,gpuLayers:gpu};if(JSON.stringify(settings)===JSON.stringify(original)){setProfileSettings(null);return}const match=/(?:^|[-_])(\d+)k(?:$|[-_])/i.exec(id);const mismatch=match&&settings.context!==Number(match[1])*1024?t("\n\nAchtung: Die API-ID enthält eine andere Kontextgröße und bleibt unverändert."):"";if(!await confirmAction(t("Einstellungen für {0} speichern? Der Server startet neu, sobald der Slot frei ist. Die API ist währenddessen kurz nicht erreichbar.{1}", [id, mismatch])))return;setBusy(true);setProfileError("");setNotice(t("Warte auf freien Slot und speichere Einstellungen …"));try{const message=await invoke<string>("set_profile_settings",{serverRoot:root,modelRoot,id,expected:original,settings});setNotice(t(message));logAction(message);setProfileSettings(null);await refresh()}catch(e){setNotice("");setProfileError(String(e));logAction(String(e))}finally{setBusy(false)}};
  const [localMeta,setLocalMeta]=useState<{path:string;data:LocalMetadata}|null>(null);const metaCache=useRef(new Map<string,LocalMetadata>());
  useEffect(()=>{if(tab!=="Meine Modelle"||!current?.path)return;const path=current.path;let live=true;const cached=metaCache.current.get(path);if(cached){setLocalMeta({path,data:cached});return}setLocalMeta(null);void invoke<LocalMetadata>("model_metadata",{modelFile:path}).then(meta=>{if(live){metaCache.current.set(path,meta);setLocalMeta({path,data:meta})}}).catch(()=>{if(live)setLocalMeta(null)});return()=>{live=false}},[tab,current?.path]);
  const local=localMeta && localMeta.path===current?.path?localMeta.data:null;const g=local?.gguf;const architecture=typeof g?.["general.architecture"]==="string"?g["general.architecture"]:null;const localContext=architecture?g?.[`${architecture}.context_length`]:null;const quantName=current?.path?.split(/[\\/]/).pop()?.match(/(?:UD-)?(?:IQ[0-9]+_[A-Za-z0-9_]+|Q[0-9]+_[A-Za-z0-9_]+)/i)?.[0];
  const saveGpuConfiguration=async(settings:GpuSettings)=>{
    if(data?.routerAvailable && !await confirmAction(
      t("Die API ist während des Serverneustarts kurz nicht erreichbar."),
      t("GPU-Auswahl übernehmen"),t("Übernehmen")))return;
    setGpuSettingsBusy(true);
    setError("");
    try {
      const result=await invoke<GpuConfiguration>("set_gpu_configuration",{serverRoot:root,settings});
      setGpuConfiguration(result);
      setNotice(t("GPU-Auswahl übernommen."));
      await refresh();
    } catch(error){setError(String(error));}
    finally{setGpuSettingsBusy(false);}
  };
  const run = async (command: "server_action" | "model_action", action: string, target?: Profile) => {
    const profile = target ?? current;
    if (action === "stop" && !await confirmAction(t("Laufende Anfragen werden beendet."),t("Server wirklich stoppen?"),t("Server stoppen"))) return;
    if (command === "model_action" && (!profile || !await confirmAction(t("{0}: {1}. Diese Aktion kann laufende Anfragen beeinflussen. Fortfahren?", [label(profile.state), profile.id])))) return;
    setBusy(true); if(command==="server_action")setServerOperation(action==="start"?"start":"stop"); setError(""); setNotice("");
    try { const message=await invoke<string>(command,{ serverRoot:root, action, ...(profile ? {model:profile.id}: {}) }); setNotice(t(message)); logAction(message); await refresh(); }
    catch(e){setError(String(e));logAction(String(e));} finally {setBusy(false);if(command==="server_action")setServerOperation(null);}
  };
  const runRef=useRef(run);runRef.current=run;
  useEffect(()=>{let active=true;let pending=false;const poll=()=>{if(pending)return;pending=true;void invoke<boolean>("take_tray_stop").then(requested=>{if(active&&requested)void runRef.current("server_action","stop")}).catch(()=>{}).finally(()=>{pending=false})};poll();const timer=setInterval(poll,1000);return()=>{active=false;clearInterval(timer)}},[]);
  const checkNetwork = async () => {setBusy(true);setError("");try{setNetwork(await invoke<Network>("network_diagnostics"));}catch(e){setError(String(e));}finally{setBusy(false);}};
  const ensureFirewall = async () => {
    setBusy(true);setError("");setNotice(t("Firewallregeln werden geprüft. Falls erforderlich, fragt Windows nach Administratorrechten."));
    try {const message=await invoke<string>("ensure_firewall_rules",{serverRoot:root});setNotice(t(message));logAction(message);setNetwork(await invoke<Network>("network_diagnostics"));}
    catch(e){setError(String(e));setNotice("");logAction(String(e));}finally{setBusy(false);}
  };
  const saveNetwork = async (renewCertificate = false) => {
    if(!networkSettings||busy)return;
    const {httpPort,httpsPort,internalPort,lanAddress}=networkSettings;
    const ip=lanAddress.split(".");
    if(ip.length!==4 || ip.some(x=>!/^\d{1,3}$/.test(x)||Number(x)>255)) {setError(t("Bitte eine gültige IPv4-Adresse eingeben."));return;}
    if(![httpPort,httpsPort].every(p=>Number.isInteger(p)&&p>=1024&&p<=65535)||new Set([httpPort,httpsPort,internalPort]).size!==3){setError(t("Bitte unterschiedliche Ports zwischen 1024 und 65535 wählen; der interne Port 11113 ist reserviert."));return;}
    if (renewCertificate && !await confirmAction(
      t("Ein neues HTTPS-Zertifikat wird für {0} erstellt. Die Einstellungen aus „API-Zugriff“ werden dabei übernommen. Falls der Server läuft, startet er neu und beendet laufende Anfragen. Hinterlege danach das neue öffentliche Zertifikat in Nemory und anderen verbundenen Clients.", [lanAddress]),
      t("Zertifikat erneuern"),
      t("Erneuern"),
    )) return;
    setBusy(true);setError("");
    setNotice(renewCertificate ? t("HTTPS-Zertifikat wird erneuert …") : networkSettings.lanEnabled
      ? t("Netzwerkeinstellungen werden vorbereitet. Falls erforderlich, öffnet Windows die Berechtigungsabfrage.")
      : t("Netzwerkeinstellungen werden übernommen."));
    try {
      const command = renewCertificate ? "renew_network_certificate" : "set_network_settings";
      const message = await invoke<string>(command,{serverRoot:root,settings:networkSettings});
      if (renewCertificate) {
        setCertFingerprint(await invoke<string>("certificate_fingerprint",{serverRoot:root}).catch(()=>null));
        setNetwork(null);
      }
      setNotice(t(message));logAction(message);await refresh();
    }
    catch(e){setError(String(e));setNotice("");logAction(String(e));}finally{setBusy(false);}
  };
  const manageAccess = async (action: "enable" | "disable" | "generate" | "rotate" | "copy") => {
    const prompts: Record<string,string> = {
      enable: t("Der Server startet neu. Danach müssen alle Clients, auch Nemory, den API-Schlüssel mitsenden. Jetzt aktivieren?"),
      disable: t("Der Server startet neu. Danach ist die API ohne Schlüssel erreichbar. Jetzt deaktivieren?"),
      rotate: data?.apiKeyEnabled ? t("Der Server startet neu. Der bisherige Schlüssel wird ungültig und alle Clients müssen den neuen verwenden. Jetzt erneuern?") : t("Der bisherige Schlüssel wird ersetzt. Nach dem Aktivieren müssen Clients den neuen Schlüssel verwenden. Jetzt erneuern?"),
    };
    if (prompts[action] && !await confirmAction(prompts[action],action==="enable"?t("API-Schlüssel aktivieren"):action==="disable"?t("API-Schlüssel deaktivieren"):t("API-Schlüssel erneuern"),action==="enable"?t("Aktivieren"):action==="disable"?t("Deaktivieren"):t("Erneuern"))) return;
    setBusy(true); setError(""); setNotice("");
    try { const result=await invoke<string>("access_action",{serverRoot:root,action}); setNotice(t(result)); logAction(result); await refresh(); }
    catch(e){setError(String(e));logAction(String(e));} finally {setBusy(false);}
  };
  if(!setupLoaded)return <main className="setup-shell"><p>{t("Einrichtung wird geprüft …")}</p></main>;
  if(setupFailure)return <main className="setup-shell"><section className="setup-panel"><h1>{t("Installation prüfen")}</h1><div className="alert">{errorText(setupFailure,language)}</div></section></main>;
  if(setupOptions)return <SetupDialog options={setupOptions} language={language} onLanguageChange={selectLanguage} onComplete={(server,models,message)=>{if(setupOptions.installationId)localStorage.setItem("nmsSetupInstallation",setupOptions.installationId);localStorage.setItem("serverRoot",server);localStorage.setItem("modelRoot",models);setRoot(server);setRootDraft(server);setModelRoot(models);setModelRootDraft(models);setNotice(t(message));setError("");setSetupOptions(null)}}/>;
  const sidebarStatus = data?.portConflict ? t("Port belegt")
    : serverOperation === "start" ? t("Startet …")
    : serverOperation === "stop" ? t("Stoppt …")
    : data?.routerAvailable ? t("Läuft") : data ? t("Gestoppt") : t("Status unbekannt");
  const sidebarTone = serverOperation || data?.portConflict ? "warning" : data?.routerAvailable ? "online" : "offline";
  return <main className="shell"><aside className="sidebar"><div className="brand"><svg className="brand-logo" viewBox="0 0 512 512" aria-hidden="true" onContextMenu={e=>e.preventDefault()} onDragStart={e=>e.preventDefault()}><rect x="16" y="16" width="480" height="480" rx="112" fill="#1b1b1b"/><path d="M94 134h64l112 151V134h59v244h-60L153 222v156H94z" fill="#f68a17"/><rect x="347" y="157" width="84" height="78" rx="15" fill="#f68a17"/><rect x="347" y="248" width="84" height="78" rx="15" fill="#f68a17"/><circle cx="370" cy="196" r="7" fill="#1b1b1b"/><circle cx="370" cy="287" r="7" fill="#1b1b1b"/><path d="M388 196h23M388 287h23" stroke="#1b1b1b" strokeWidth="9" strokeLinecap="round"/></svg><div><b>Nemory</b><small>Model Server</small></div></div><div className="nav-label">Dashboard</div><nav>{tabs.map(({name,icon:Icon})=><button key={name} className={tab===name?"nav active":"nav"} onClick={()=>{setGuideSection(null);setTab(name)}}><Icon size={18}/>{t(name)}</button>)}</nav><div className="side-bottom"><div><b>{t("Lokaler Server")}</b><small className={"side-state "+sidebarTone} role="status"><i className="side-dot" aria-hidden="true"/>{sidebarStatus}</small></div></div></aside>
    <section className={`content ${tab==="Modellkatalog"||tab==="Meine Modelle"?"model-workspace":""}`}>{confirmation&&<ConfirmDialog {...confirmation} onAnswer={answerConfirmation}/>}<button className="icon-button global-refresh" title={t("Aktualisieren")} aria-label={t("Aktualisieren")} onClick={()=>void refresh()}><RefreshCw size={16}/></button><div className={`page ${tab==="Modellkatalog"?"catalog-page":tab==="Meine Modelle"?"models-page":""}`}>
    <div className="status-overlays" aria-label={t("Meldungen")}>
      {error && <StatusToast key={"error:" + error} tone="error" message={t("Verbindung oder Aktion fehlgeschlagen: ") + errorText(error,language)} onDismiss={() => setError("")} />}
      {notice && <StatusToast key={"notice:" + notice} tone="success" message={notice} hold={busy || settingsBusy || downloadStarting || certExportBusy} onDismiss={() => setNotice("")} />}
      {data?.portConflict && <StatusToast key={"port:" + data.portConflict} tone="warning" message={errorText(data.portConflict,language) + t(" Bitte den Port freigeben oder eine andere Servereinrichtung auswählen.")} />}
      {tab === "Einstellungen" && startupError && <StatusToast key={"startup:" + startupError} tone="error" message={errorText(startupError,language)} />}
      <UpdateNotices appVersion={availableUpdateVersion} runtime={runtimeUpdate} appReminder={appReminder} runtimeReminder={runtimeReminder} />
      {tab === "Einstellungen" && nmsUpdateError && <StatusToast key={"app-update:" + nmsUpdateError} tone="error" message={errorText(nmsUpdateError,language)} onDismiss={() => setNmsUpdateError("")} />}
      {tab === "Einstellungen" && runtimeUpdateError && <StatusToast key={"runtime-update:" + runtimeUpdateError} tone="error" message={errorText(runtimeUpdateError,language)} onDismiss={() => setRuntimeUpdateError("")} />}
      {tab === "Modellkatalog" && hubError && <StatusToast key={"hub:" + hubError} tone="error" message={errorText(hubError,language)} onDismiss={() => setHubError("")} />}
      {tab === "Modellkatalog" && searchSuggestion && <StatusToast key={"suggestion:" + searchSuggestion} tone="warning" message={searchSuggestion} onDismiss={() => setSearchSuggestion("")} />}
    </div>
    {tab==="Handbuch" && <><div className="eyebrow">{t("HILFE")}</div><h1>{t("Handbuch")}</h1><p>{t("Einrichtung, Bedienung, Updates und HTTPS-Zertifikat – offline in der App.")}</p><iframe className="guide-frame" title={t("Nemory Model Server Handbuch")} sandbox="allow-same-origin" referrerPolicy="no-referrer" srcDoc={language==="en"?guideEnglishHtml:guideHtml} onLoad={event=>{
      const doc=event.currentTarget.contentDocument;
      if(!doc)return;
      installGuideNavigation(doc,guideSection);
      const badge=doc.getElementById("guide-app-version");
      if(badge)void getVersion().then(version=>{
        badge.textContent="Version "+version;
        badge.hidden=false;
      }).catch(()=>{});
    }}/></>}
    {tab==="Übersicht" && <><div className="heading"><div><div className="eyebrow">{t("ÜBERSICHT")}</div><h1>{t("Serverübersicht")}</h1><p>{t("Deinen lokalen Modellserver verwalten und überwachen.")}</p></div><div className="pills"><span className="pill"><i className={data?.routerAvailable?"dot on":"dot"}/>{data?.portConflict ? <span title={errorText(data.portConflict,language)}>{t("Port belegt")}</span> : data?.routerAvailable?t("Server bereit"):t("Server nicht erreichbar")}</span><span className="pill">HTTP :{networkSettings?.httpPort ?? 11111} {data?.http?"✓":"–"}</span><span className="pill"><LockKeyhole size={14}/> HTTPS :{networkSettings?.httpsPort ?? 11112} {data?.https?"✓":"–"}</span></div></div>
      <div className="overview-actions">{runtimeMissing ? <button className="primary" disabled={busy || runtimeUpdateBusy || runtimeInstalling!==null || nmsInstalling} onClick={()=>{setTab("Einstellungen");if(!activeGpuWorkers.length)void installRuntimeUpdate("llama")}}><Download size={16}/>{t("Laufzeit installieren")}</button> : <button disabled={busy || !data || !!data.portConflict} className="primary" onClick={()=>void run("server_action",data?.routerAvailable?"stop":"start")}>{serverOperation?<span className="button-spinner" aria-hidden="true"/>:data?.routerAvailable?<Square size={16}/>:<Play size={16}/>}<span aria-live="polite">{serverOperation==="start"?t("Server startet …"):serverOperation==="stop"?t("Server stoppt …"):data?.routerAvailable?t("Server stoppen"):t("Server starten")}</span></button>}<div className="activity-indicator"><span className={`activity-orb ${!data?.routerAvailable?"offline":modelWorking||modelChanging?"working":"idle"}`} aria-hidden="true"><i/></span><span><b>{t("Modellaktivität")}</b><small>{runtimeMissing?t("Laufzeit fehlt"):!data?.routerAvailable?t("Server aus"):modelChanging?t("Modellwechsel"):modelWorking?t("In Bearbeitung"):modelReady?t("Bereit"):loaded?.state==="sleeping"?t("Ruhezustand"):loaded?t("Status unbekannt"):t("Kein Modell geladen")}</small></span></div></div>
      <div className="divider"/><div className="section-title"><div><h2>{t(data?.info?.gpus?.length===2 ? "Aktuelle Modelle" : "Aktuelles Modell")}</h2><p>{t("Modelle und zugehörige Profile werden vom Server gelesen.")}</p></div><button className="text-button" onClick={()=>setTab("Meine Modelle")}>{t("Alle Modelle")}{" "}<ChevronRight size={15}/></button></div>
      <div className={gpuLiveOverview ? "gpu-dashboard-stack" : undefined}>
      {data?.info?.gpus?.length ? <GpuOverview gpus={data.info.gpus} profiles={data.profiles} busy={busy} status={label}
        onAction={(id,action)=>void run("model_action",action,data.profiles.find(profile=>profile.id===id))}/> :
      <div className="model-controls"><select value={current?.id ?? ""} onChange={e=>setSelected(e.target.value)} disabled={!data?.profiles.length}>{!data?.profiles.length && <option>{t("Keine Profile verfügbar")}</option>}{data?.profiles.map(p=><option key={p.id} value={p.id}>{p.id}</option>)}</select><button className="button" disabled={busy||!current||current.state==="loaded"} onClick={()=>void run("model_action","load")}><Play size={15}/>{" "}{t("Laden")}</button><button className="button" disabled={busy||!current||!(["loaded","sleeping"].includes(current.state))} onClick={()=>void run("model_action","unload")}><Square size={15}/>{" "}{t("Entladen")}</button><span className="status"><i className={current?.state==="loaded"?"dot on":"dot"}/>{current?label(current.state):t("Unbekannt")}</span></div>}
      <div className="quick-grid"><button className="quick" onClick={()=>setTab("API & Zugang")}><Globe2 size={17}/><div><b>{t("API & Zugang")}</b><small>{t("HTTP, HTTPS und Schlüsselstatus")}</small></div><ChevronRight size={17}/></button>{!gpuLiveOverview && <div className="quick"><Database size={17}/><div><b>{loaded?.id ?? t("Kein Modell geladen")}</b><small>{t("Aktiver Kontext:")}{" "}{number(loaded?.loadedContext)} Token</small></div></div>}</div>
      {gpuLiveOverview ?? <><div className="access-card token-summary"><b>{t("Letzte verfügbare Tokenwerte")}</b><p>{(()=>{const e=[...apiEvents].reverse().find(x=>x.state==="finished"&&x.inputTokens!=null&&x.outputTokens!=null);return e?t("{0} Eingabe · {1} Ausgabe", [number(e.inputTokens), number(e.outputTokens)]):t("Noch keine Tokenwerte verfügbar")})()}</p><p>{t("Nur wenn die API-Antwort Nutzungsdaten enthält; keine vollständige Gesamtzählung.")}</p></div><div className="quick-grid"><div className="access-card"><b>{t("Modellbetrieb")}</b><p>{loaded ? `${loaded.id} · ${loaded.state==="sleeping"?t("Ruhezustand"):loaded.slotBusy===true?t("In Bearbeitung"):loaded.slotBusy===false?t("Bereit"):t("Belegung unbekannt")}` : t("Kein Modell geladen")}</p></div><div className="access-card"><b>{t(data?.info?.gpus ? "NVIDIA-Auslastung" : "GPU-Auslastung")}</b><p>{gpu ? t("{0} % · VRAM {1} / {2} GiB", [gpu.gpuPercent, (gpu.vramUsedMiB/1024).toFixed(1), (gpu.vramTotalMiB/1024).toFixed(1)]) : t("Nicht verfügbar")}</p><p>{t("Gesamte Grafikkarte, nicht nur das Modell")}</p></div></div></>}
      </div>
      <div className="divider"/><div className="section-title"><div><h2>{t("Live-Protokoll")}</h2><p>{t("Gefilterte Serverereignisse · Aktualisierung alle fünf Sekunden")}</p></div><button className="text-button" onClick={()=>setTab("Aktivität")}>{t("Alle Ereignisse")}{" "}<ChevronRight size={15}/></button></div><div className="log">{apiEvents.length ? apiEvents.slice(-4).map((e,i)=><div key={`api-${i}`}>{apiEventText(e)}</div>) : (events.length || appEvents.length) ? [...events,...appEvents].slice(-4).map((e,i)=><div key={i}>{e}</div>) : <div>{t("Keine unterstützten Ereignisse verfügbar.")}</div>}</div><div className="divider"/><div className="section-title"><div><h2 id="server-status-heading">{t("Serverstatus")}</h2><p>{t("Zuletzt aktualisiert:")}{" "}{last?.toLocaleTimeString(getAppLanguage()) ?? t("noch nicht verfügbar")}</p></div></div><section className="info-card" aria-labelledby="server-status-heading">
        {activeGpus.length ? <>
          <span>{t("Serverbetrieb")}</span><b>{t(activeGpus.length === 2 ? "Zwei GPUs aktiv" : "Eine GPU aktiv")}</b>
          {activeGpus.map(gpu => <Fragment key={gpu.slot + ":" + gpu.device}>
            <span>{t("GPU {0}", [gpu.slot])} · {gpuLabel(gpu.backend)}</span>
            <b>{gpu.name || gpu.device}<small className="server-gpu-build">
              {gpu.name ? `${gpu.device} · ` : ""}{gpu.build ? `llama.cpp ${gpu.build}` : t("Build nicht verfügbar")}
            </small></b>
          </Fragment>)}
        </> : <>
          <span>{t("Serverversion")}</span><b>{[data?.info?.version, data?.info?.build].filter(Boolean).join(" ") || t("Nicht verfügbar")}</b>
        </>}
        <span>{t("HTTPS-Zertifikat")}</span><b>{data?.https?t("Mit Zertifikat geprüft"):t("Nicht geprüft oder nicht erreichbar")}</b>
        <span>{t("API-Schlüssel")}</span><b>{data?.apiKeyEnabled == null?t("Unbekannt"):data.apiKeyEnabled?t("Aktiv"):t("Aus")}</b>
      </section></>}
    {tab==="Meine Modelle" && <><div className="eyebrow">{t("BIBLIOTHEK")}</div><h1>{t("Meine Modelle")}</h1><p>{t("Profile und zugehörige GGUF-Dateien vom verbundenen Server.")}</p><div className="profile-layout"><div className="profiles" tabIndex={0} role="region" aria-label={t("Meine Modelle – scrollbar")}>{data?.profiles.map(p=><button key={p.id} className={`profile ${current?.id===p.id?"chosen":""}`} onClick={()=>{setSelected(p.id);if(libraryDetailRef.current)libraryDetailRef.current.scrollTop=0}}><div className="model-icon"><Boxes size={18}/></div><div><b>{p.id}</b><small>{gb(p.size)} · {label(p.state)}</small></div><ChevronRight size={16}/></button>) ?? <div className="empty">{t("Keine Verbindung zum Server.")}</div>}</div><div className="library-detail" ref={libraryDetailRef} tabIndex={0} role="region" aria-label={t("Meine Modelldetails – scrollbar")}>{current && <div className="detail"><div className="eyebrow">{t("PROFILDETAILS")}</div><div className="model-detail-heading"><h2>{current.id}</h2><button className="icon-button model-gear" title={t("Modelleinstellungen")} aria-label={t("Einstellungen für {0}", [current.id])} disabled={busy} onClick={()=>void openProfileSettings(current.id)}><Settings size={18}/></button></div><span className="pill"><i className={current.state==="loaded"?"dot on":"dot"}/>{label(current.state)}</span>{profileSettings?.id===current.id && <ModelSettingsDialog gpuChoices={activeGpuWorkers} id={profileSettings.id} original={profileSettings.original} draft={profileSettings.draft} busy={busy} error={errorText(profileError,language)} projectors={localFiles.filter(f=>/mmproj/i.test(f.path.split(/[\\/]/).pop()??"")).map(f=>f.path)} modelContext={typeof localContext==="number"?localContext:current.modelContext} loadedContext={current.loadedContext} visionLikely={current.reported?.vision===true||local?.source?.pipeline==="image-text-to-text"} onChange={draft=>{setProfileError("");setProfileSettings({...profileSettings,draft})}} onSave={()=>void saveProfileSettings()} onClose={()=>{if(!busy){setProfileSettings(null);setProfileError("")}}}/>}<div className="facts"><span>{t("Modellname (GGUF)")}</span><b>{g?.["general.name"] ?? g?.["general.basename"] ?? current.path?.split(/[\\/]/).pop() ?? t("Unbekannt")}</b><span>{t("Anbieter (GGUF)")}</span><b>{g?.["general.organization"] ?? g?.["general.base_model.0.organization"] ?? t("Unbekannt")}</b><span>{t("Modellfamilie (GGUF)")}</span><b>{architecture ?? t("Unbekannt")}</b><span>{t("Modelltyp (Hugging Face)")}</span><b>{local?.source ? modelType(local.source.pipeline,local.source.tags).label : t("Unbekannt")}</b><span>{t("Hugging-Face-Repository")}</span><b>{local?.source?.repo ?? t("Nicht hinterlegt")}</b><span>{t("Lizenz (GGUF)")}</span><b>{g?.["general.license"] ?? t("Unbekannt")}</b><span>Format</span><b>{current.path?.toLowerCase().endsWith(".gguf")?"GGUF":t("Unbekannt")}</b><span>{t("API-Modell-ID")}</span><b>{current.id}</b><span>{t("Profile dieser Datei")}</span><b>{current.path ? data?.profiles.filter(p=>p.path && normalizePath(p.path)===normalizePath(current.path!)).map(p=>p.id).join(", ") || t("Unbekannt") : t("Unbekannt")}</b><span>{t("Datei")}</span><b className="path">{current.path ?? t("Unbekannt")}</b><span>{t("Dateigröße")}</span><b>{gb(current.size)}</b><span>{t("Konfigurierter Profilkontext")}</span><b>{number(current.configuredContext)} Token</b><span>{t("Geladener Profilkontext")}</span><b>{current.loadedContext==null?t("Nicht geladen oder unbekannt"):`${number(current.loadedContext)} Token`}</b><span>{t("Modellkontext (Metadaten)")}</span><b>{number((typeof localContext==="number"?localContext:null) ?? current.modelContext)} Token</b><span>{t("Parameter gesamt")}</span><b>{current.meta?.n_params!=null?`${number(current.meta.n_params)} · Server`:g?.["general.size_label"]?t("{0} · GGUF-Größenangabe", [g["general.size_label"]]):t("Unbekannt")}</b><span>{t("Aktive Parameter (MoE)")}</span><b>{t("Unbekannt")}</b><span>{t("Experten gesamt / aktiv (GGUF)")}</span><b>{architecture && (g?.[`${architecture}.expert_count`] != null || g?.[`${architecture}.expert_used_count`] != null) ? `${g?.[`${architecture}.expert_count`] ?? t("Unbekannt")} / ${g?.[`${architecture}.expert_used_count`] ?? t("Unbekannt")}` : t("Unbekannt")}</b><span>{t("Quantisierung")}</span><b>{current.meta?.ftype?`${current.meta.ftype} · Server`:quantName?`${quantName} · Dateiname`:t("Unbekannt")}</b><span>{t("Gemessener VRAM-Verbrauch")}</span><b>{t("Nicht gemessen")}</b></div><div className="capabilities catalog-capabilities">{capabilityBadges(local?.source?.pipeline,local?.source?.tags,{reported:current.reported,projector:current.configuredProjector?"configured":undefined}).map(b=><CatalogBadge key={b.label} badge={b}/>)}</div><p className="hint">{t("Serverangaben gelten für das geladene Profil. Hub-Angaben und Zusatzdateien geben Hinweise zur Modelldatei.")}</p><div className="buttons"><button className="button" disabled={busy||current.state==="loaded"} onClick={()=>void run("model_action","load")}><Play size={15}/>{" "}{t("Laden")}</button><button className="button" disabled={busy||!(["loaded","sleeping"].includes(current.state))} onClick={()=>void run("model_action","unload")}><Square size={15}/>{" "}{t("Entladen")}</button><button className="button danger-button" disabled={busy||!current.path} onClick={()=>void removeSelectedModel(current.id)}>{t("Modell löschen")}</button></div></div>}<div className="divider"/><div className="section-title"><div><h2>{t("Noch nicht zum Server hinzugefügt")}</h2><p>{t("Suche im gewählten Modellordner; vorhandene Dateien werden nicht verändert.")}</p></div><div className="bulk-actions"><button className="button" disabled={busy||!modelRoot||!!scanError} onClick={()=>void addAllLocal()}>{t("Alle Modelle hinzufügen")}</button><button className="button" onClick={()=>void scanFiles()}>{t("Aktualisieren")}</button></div></div><label className="field">{t("Modellordner")}<input value={modelRoot} readOnly aria-label={t("Modellordner (in Einstellungen ändern)")}/></label>{storageInfo}{scanError && <p>{errorText(scanError,language)}</p>}{unusedFiles.map(f=><div key={f.path} className="file-row"><div><b>{f.path}</b><small>{gb(f.size)} · {isDraftFile(f.path)?t("Vermutlich EAGLE-/Draft-Zusatzmodell"):f.infoError?t("Modellinformationen fehlerhaft"):f.modelTask?t("{0} · Hugging Face", [modelType(f.modelTask).label]):(data?.apiAvailable?t("Modelltyp unbekannt · noch keinem Profil zugeordnet"):t("Modelltyp unbekannt"))}</small></div><button type="button" className="button file-add-icon" title={t("Modell zum Server hinzufügen")} aria-label={t("{0} zum Server hinzufügen", [f.path])} disabled={!data?.apiAvailable||!!f.infoError||!!(f.modelTask&&!canChat(f.modelTask))||(/mmproj/i.test(f.path)||isDraftFile(f.path))||(/-(\d{5})-of-\d{5}\.gguf$/i.exec(f.path)?.[1] ?? "00001")!=="00001"} onClick={()=>selectLocal(f.path)}><Plus size={18} aria-hidden="true"/></button></div>)}{!scanError && !data?.apiAvailable && <p>{t("Server starten, damit bereits vorhandene Profile geprüft werden können.")}</p>}{currentScan && !scanError && !unusedFiles.length && <p>{t("Keine weiteren GGUF-Dateien gefunden.")}</p>}{selectedFile && <div className="access-card"><b>{selectedFile}</b><label className="field">{t("Vision-Zusatzdatei (optional)")}<select value={projector} onChange={e=>setProjector(e.target.value)}><option value="">{t("Keine")}</option>{localFiles.filter(f=>/mmproj/i.test(f.path)).map(f=><option key={f.path} value={f.path}>{f.path}</option>)}</select></label><button className="button" disabled={busy} onClick={()=>void createLocal()}>{t("Modell zum Server hinzufügen")}</button><p className="hint">{t("Bei mehrteiligen Modellen den ersten Teil wählen; alle Teile müssen im selben Ordner liegen. Eine passende mmproj-Datei kann ergänzt werden. Fähigkeiten und Kompatibilität werden dadurch nicht automatisch als getestet angenommen.")}</p></div>}</div></div></>}
    {tab==="API & Zugang" && <><div className="eyebrow">{t("VERBINDUNG")}</div><h1>{t("API & Zugang")}</h1><p>{t("Endpunkte und Schlüssel des lokalen Modellservers verwalten.")}</p>
    <div className="access-card"><div className="section-title"><div><h2>{t("API-Zugriff")}</h2><p>{t("Unabhängig einschalten und die Netzwerkadresse festlegen. Änderungen starten den Server neu.")}</p></div></div>{networkSettings && <><label className="toggle-row"><input type="checkbox" checked={networkSettings.localEnabled} onChange={e=>setNetworkSettings({...networkSettings,localEnabled:e.target.checked})}/>{" "}{t("Zugriff auf diesem PC (127.0.0.1)")}</label><label className="toggle-row"><input type="checkbox" checked={networkSettings.lanEnabled} onChange={e=>setNetworkSettings({...networkSettings,lanEnabled:e.target.checked})}/>{" "}{t("Zugriff im privaten Netzwerk")}</label><div className="network-inputs"><label>{t("Netzwerkadresse")}<input value={networkSettings.lanAddress} onChange={e=>setNetworkSettings({...networkSettings,lanAddress:e.target.value})}/></label><label>{t("HTTP-Port")}<input type="number" min="1024" max="65535" value={networkSettings.httpPort} onChange={e=>setNetworkSettings({...networkSettings,httpPort:Number(e.target.value)})}/></label><label>{t("HTTPS-Port")}<input type="number" min="1024" max="65535" value={networkSettings.httpsPort} onChange={e=>setNetworkSettings({...networkSettings,httpsPort:Number(e.target.value)})}/></label></div><button className={`primary ${busy?"busy-preserve":""}`} disabled={busy} onClick={()=>void saveNetwork()}>{t("Zugriff übernehmen")}</button><p className="hint">{t("Beim erstmaligen Netzwerkzugriff fragt Windows nach Administratorrechten für die Firewallregel. HTTPS benötigt ein zur gewählten IP passendes Zertifikat.")}</p></>}</div><div className="divider"/>
    <div className="section-title"><div><h2>{t("Endpunkte")}</h2><p>{t("Die Erreichbarkeit wird lokal geprüft. LAN-Freigabe und Clientvertrauen werden separat geprüft.")}</p></div></div>
    <div className="info-card wide"><span>HTTP</span><b>HTTP · {data?.http?"erreichbar":t("aus oder nicht erreichbar")}</b><span>HTTPS</span><b>HTTPS · {data?.https?t("mit Zertifikat geprüft"):t("aus oder nicht erreichbar")}</b><span>{t("Modell-API")}</span><b>{data?.apiAvailable?t("Mit aktuellem Zugang erreichbar"):t("Nicht geprüft oder nicht erreichbar")}</b><span>{t("LAN-Erreichbarkeit")}</span><b>{network ? t("Firewallregeln geprüft, Zugriff von außen separat testen") : t("Hier noch nicht geprüft")}</b></div><div className="buttons"><button className={`button ${busy?"busy-preserve":""}`} disabled={busy} onClick={()=>void checkNetwork()}><RefreshCw size={15}/>{" "}{t("Netzwerk & Firewall prüfen")}</button><button className={`button ${busy?"busy-preserve":""}`} disabled={busy} onClick={()=>void ensureFirewall()}>{t("Windows-Firewall freigeben")}</button></div><p className="hint">{t("Die Freigabe verwendet die gespeicherte Netzwerkadresse und Ports für das private Netzwerk. Änderungen oben zuerst mit „Zugriff übernehmen“ speichern. Windows fragt bei Bedarf nach Administratorrechten.")}</p>{network && <div className="network-result"><h2>{t("Netzwerkadressen")}</h2>{network.ips.length ? network.ips.map(ip=><p key={ip}>HTTP: http://{ip}:{networkSettings?.httpPort ?? 11111}{t("/v1")}<br/>HTTPS: https://{ip}:{networkSettings?.httpsPort ?? 11112}{t("/v1")}</p>) : <p>{t("Keine IPv4-Adresse gefunden.")}</p>}<h2>{t("Gefundene Firewallregeln")}</h2>{network.rules.length ? network.rules.map(r=><p key={r.name}>Port {r.port}: {r.enabled ? t("aktiv") : "deaktiviert"} · {r.direction} · {r.action}{" "}{t("· Profil")}{" "}{r.profile}{" "}{t("· Gegenstellen:")}{" "}{r.remote.join(", ")}</p>) : <p>{t("Keine zugehörige Regel gefunden.")}</p>}<p>{t("Die Prüfung zeigt benannte Regeln. Andere Regeln, das aktive Netzwerkprofil und die Erreichbarkeit vom Client können das Ergebnis beeinflussen.")}</p></div>}
    <div className="divider"/><div className="section-title"><div><h2>{t("HTTPS-Zertifikat")}</h2><p>{t("Öffentliches Zertifikat für Geräte und Anwendungen im privaten Netzwerk.")}</p></div></div><div className="access-card cert-card"><div className="cert-header"><div><b>{t("Öffentliches NMS-Zertifikat")}</b><p>{t("Zum Einrichten einer geprüften HTTPS-Verbindung auf der Gegenstelle.")}</p></div><div className="cert-actions">
      <button className="button" disabled={busy||certExportBusy||!certFingerprint} onClick={()=>void exportCertificate()}><Download size={15}/>{" "}{t("Zertifikat speichern")}</button>
      <button className="button" disabled={busy||certExportBusy||!networkSettings} onClick={()=>void saveNetwork(true)}><RefreshCw size={15}/>{" "}{t("Zertifikat erneuern")}</button>
    </div></div><p className="cert-fingerprint">{t("SHA-256-Fingerabdruck:")}{" "}<span>{certFingerprint??t("Nicht verfügbar")}</span></p><p>{t("Bei IP-Wechsel das Zertifikat für die unter API-Zugriff eingetragene Netzwerkadresse erneuern.")}</p><details className="cert-help"><summary>{t("Wie richte ich HTTPS auf einem anderen Gerät ein?")}</summary><p>{t("Das Zertifikat speichern, über einen vertrauenswürdigen Weg auf die Gegenstelle übertragen und den Fingerabdruck vergleichen. In der Client-Anwendung als vertrauenswürdiges Serverzertifikat hinterlegen. Die Adresse muss zum Zertifikat passen. Weitere Schritte und ein Test stehen in der Anleitung.")}</p><button type="button" className="button" onClick={()=>{setGuideSection("zertifikat");setTab("Handbuch")}}>{t("Zertifikat erklärt")}</button><p>{t("Das ist ein öffentliches Zertifikat. Der private Server-Schlüssel bleibt auf diesem Rechner; der API-Schlüssel ist davon getrennt.")}</p></details></div>
    <div className="divider"/><div className="section-title"><div><h2>{t("API-Schlüssel")}</h2><p>{t("Der Schlüsselmodus gilt gemeinsam für HTTP und HTTPS.")}</p></div><span className="pill"><i className={data?.apiKeyEnabled?"dot on":"dot"}/>{data?.apiKeyEnabled == null?t("Unbekannt"):data.apiKeyEnabled?t("Aktiv"):t("Aus")}</span></div>
    <div className="access-card"><p>{t("Benannte Schlüssel für verschiedene Anwendungen. Neue Schlüssel beginnen mit NMS-. Vorhandene Schlüssel bleiben gültig.")}</p><div className="buttons"><button className={`button ${busy&&!!data&&data.apiKeyEnabled!=null&&(data.apiKeyEnabled||apiKeys.length>0)?"busy-preserve":""}`} disabled={busy||!data||data.apiKeyEnabled==null||(data.apiKeyEnabled===false&&!apiKeys.length)} onClick={()=>void manageAccess(data?.apiKeyEnabled?"disable":"enable")}>{data?.apiKeyEnabled?t("Schlüssel deaktivieren"):t("Schlüssel aktivieren")}</button></div><label className="field">{t("Name des neuen Schlüssels")}<input value={apiKeyName} maxLength={60} placeholder={t("z. B. Nemory")} onChange={e=>setApiKeyName(e.target.value)}/></label><button className={`button ${busy&&apiKeyName.trim()?"busy-preserve":""}`} disabled={busy||!apiKeyName.trim()} onClick={()=>void changeKey("create")}>{t("Schlüssel erstellen")}</button>{apiKeys.map(k=><div className="file-row" key={k.id}><b>{k.name}</b><div className="buttons"><button className={`button ${busy?"busy-preserve":""}`} disabled={busy} onClick={()=>void changeKey("copy",k.id)}>{t("Kopieren")}</button><button className={`button ${busy?"busy-preserve":""}`} disabled={busy} onClick={()=>void changeKey("remove",k.id)}>{t("Entfernen")}</button></div></div>)}</div>
    <p className="hint">{t("Aktivieren, Deaktivieren und Änderungen an Schlüsseln im aktiven Schlüsselmodus starten den Server neu. Bestehende Anfragen werden dabei beendet. HTTP überträgt einen Schlüssel unverschlüsselt; für Clients mit Zertifikatsvertrauen HTTPS verwenden.")}</p></>}
    {tab==="Einstellungen" && <><div className="eyebrow">{t("ANWENDUNG")}</div><h1>{t("Einstellungen")}</h1><p>{t("Grundlegende Einstellungen für Nemory Model Server.")}</p><label className="field app-language">{t("Sprache")}
      <select aria-label={t("Sprache")} value={language} onChange={event=>{
        const value=event.currentTarget.value as AppLanguage;
        saveAppLanguage(value);
        setLanguage(value);
      }}><option value="de">Deutsch</option><option value="en">English</option></select>
    </label><h2>{t("Verzeichnisse")}</h2>
    <div className="directory-settings">
      <form aria-labelledby="settings-model-label" onSubmit={event=>{event.preventDefault();void saveModelRoot()}}>
        <div className="field">
          <label id="settings-model-label" htmlFor="settings-model-root">{t("Modellordner")}</label>
          <div className="folder-select">
            <input id="settings-model-root" value={modelRootDraft} aria-invalid={!!modelRootError} onChange={event=>{setModelRootDraft(event.target.value);setModelRootError("")}} />
            <button className="button" type="button" aria-label={t("Modellordner auswählen")} onClick={()=>void browseFolder("model")}>{t("Durchsuchen")}</button>
            <button className="button" type="submit" disabled={settingsBusy}>{t("Modellordner übernehmen")}</button>
          </div>
        </div>
        {modelRootError && <p className="directory-error" role="alert">{errorText(modelRootError, language)}</p>}
        <p className="hint">{t("Neue Downloads verwenden diesen Ordner. Vorhandene Modelldateien und Profile bleiben an ihrem bisherigen Ort.")}</p>
        {storageInfo}
      </form>
      <form aria-labelledby="settings-server-label" onSubmit={event=>{event.preventDefault();void saveServerRoot()}}>
        <div className="field">
          <label id="settings-server-label" htmlFor="settings-server-root">{t("Serververzeichnis")}</label>
          <div className="folder-select">
            <input id="settings-server-root" value={rootDraft} aria-invalid={!!serverRootError} onChange={event=>{setRootDraft(event.target.value);setServerRootError("")}} />
            <button className="button" type="button" aria-label={t("Serverordner auswählen")} onClick={()=>void browseFolder("server")}>{t("Durchsuchen")}</button>
            <button className="button" type="submit" disabled={settingsBusy||!startup}>{t("Serververzeichnis übernehmen")}</button>
          </div>
        </div>
        {serverRootError && <p className="directory-error" role="alert">{errorText(serverRootError, language)}</p>}
        <p className="hint">{t("Enthält die Serverlaufzeit und Konfiguration. Wähle einen eingerichteten Ordner mit launcher.ps1.")}</p>
      </form>
    </div><div className="divider"/><h2>{t("Windows-Start & Infobereich")}</h2><p>{t("Beim Schließen des Fensters bleibt die App im Infobereich neben der Uhr. Über das Symbol kannst du sie wieder öffnen, den Server steuern oder die App beenden. Der Server läuft auch nach dem Beenden der App weiter.")}</p>{startup && startup.configAvailable!==false ? <><label className="toggle-row"><input type="checkbox" checked={startup.appStart} onChange={e=>setStartup({...startup,appStart:e.target.checked})}/>{" "}{t("App bei Windows-Anmeldung öffnen")}</label><label className="toggle-row"><input type="checkbox" checked={startup.serverStart} onChange={e=>setStartup({...startup,serverStart:e.target.checked})}/>{" "}{t("Modellserver bei Windows-Anmeldung starten")}</label><p className="hint">{t("Ist nur der Serverstart aktiviert, startet die Hintergrund-App mit Infobereichssymbol ohne offenes Hauptfenster. Die Aufgabe läuft unter deinem Windows-Benutzerkonto.")}</p>{(startup.appStart||startup.serverStart)&&!startup.taskRegistered&&<div className="alert">{t("Die Windows-Aufgabe ist nicht eingerichtet oder passt nicht zu dieser App. Bitte Autostart übernehmen.")}</div>}<button className="button" disabled={settingsBusy} onClick={()=>void saveStartup()}>{t("Autostart übernehmen")}</button></>:<p>{(startupError||startup?.configAvailable===false)?t("Autostartstatus nicht verfügbar."):t("Autostartstatus wird gelesen …")}</p>}<div className="divider"/><h2>{t("Modellbetrieb")}</h2>{modelLifecycle?<><label className="toggle-row"><input type="checkbox" checked={modelLifecycle.loadLastModel} onChange={e=>setModelLifecycle({...modelLifecycle,loadLastModel:e.target.checked})}/>{" "}{t("Beim Serverstart das zuletzt geladene Modell laden")}</label><label className="field">{t("Modell bei Inaktivität entladen")}<select aria-label={t("Modell bei Inaktivität entladen")} value={modelLifecycle.idleMinutes} onChange={e=>setModelLifecycle({...modelLifecycle,idleMinutes:Number(e.target.value)})}><option value={0}>{t("Nie")}</option><option value={5}>{t("Nach 5 Minuten")}</option><option value={15}>{t("Nach 15 Minuten")}</option><option value={30}>{t("Nach 30 Minuten")}</option><option value={60}>{t("Nach 1 Stunde")}</option><option value={120}>{t("Nach 2 Stunden")}</option></select></label><p className="hint">{t("Nach der gewählten Ruhezeit wird das Modell aus dem Speicher entladen. Bei einer neuen Anfrage lädt es automatisch wieder. Laufende Antworten werden nicht unterbrochen.")}</p><button className="button" disabled={settingsBusy} onClick={()=>void saveModelLifecycle()}>{t("Modellbetrieb übernehmen")}</button><p className="hint">{t("Die Änderungen gelten beim nächsten Serverstart.")}</p></>:<p>{t("Modelleinstellungen werden gelesen …")}</p>}<div className="divider"/><AppUpdateSettings update={nmsUpdate} checking={nmsUpdateBusy} installing={nmsInstalling} progress={nmsProgress} installBlocked={runtimeInstalling!==null} onCheck={()=>void checkNmsUpdate()} onInstall={()=>void installNmsUpdate()} />
    <div className="divider"/>
    <RuntimeUpdateSettings update={runtimeUpdate} missing={cudaMissing || (!activeGpuWorkers.length && runtimeMissing)} busy={!root||runtimeUpdateBusy||runtimeInstalling!==null} installBlocked={nmsInstalling}
      checking={runtimeUpdateBusy} failed={selectedRuntimeCheck?.failed??false} installing={runtimeInstalling} progress={runtimeProgress} onCheck={()=>{void checkRuntimeUpdate();void refreshGpuConfiguration()}}
      onInstall={component=>void installRuntimeUpdate(component)} />
    {gpuConfiguration && <><div className="divider"/><GpuModeSettings key={root+JSON.stringify(gpuConfiguration.settings)}
      configuration={gpuConfiguration} busy={gpuSettingsBusy || busy || runtimeInstalling!==null || nmsInstalling}
      onRefresh={()=>void refreshGpuConfiguration()} onSave={settings=>void saveGpuConfiguration(settings)}/></>}<div className="divider"/><h2>Hugging Face</h2><label className="field">{t("Hugging-Face-Token (optional)")}<input type="password" autoComplete="off" value={hfToken} onChange={e=>{setHfToken(e.target.value);setHfTokenSaved(false)}} placeholder={t("Für zugangsbeschränkte Modelle")}/></label><p className="hint">{hfTokenSaved?t("Token ist für dein Windows-Benutzerkonto geschützt gespeichert."):t("Das Token wird erst mit Speichern dauerhaft für dein Windows-Benutzerkonto geschützt abgelegt.")}</p><div className="buttons"><button className="button" disabled={settingsBusy||!hfToken.trim()} onClick={()=>void saveToken()}>{t("Token speichern")}</button><button className="button" disabled={settingsBusy||!hfTokenStored} onClick={()=>void clearToken()}>{t("Token entfernen")}</button></div></>}
    {tab==="Modellkatalog" && <><div className="eyebrow">HUGGING FACE</div><h1>{t("Modellkatalog")}</h1><p>{t("GGUF-Repositories durchsuchen und Dateiinformationen ansehen. Ergebnisse von Hugging Face werden in Schritten zu je 30 geladen. Der Herausgeber ist nicht automatisch der ursprüngliche Modellhersteller.")}</p><form className="hub-search" onSubmit={e=>{e.preventDefault();void searchHub();}}><input placeholder={t("Modelle suchen, z. B. Qwen")} value={query} onChange={e=>setQuery(e.target.value)} /><select aria-label={t("Modelltyp filtern")} value={hubTask} onChange={e=>setHubTask(e.target.value)}><option value="">{t("Alle Modelltypen")}</option><option value="text-generation">{t("Textgenerierung")}</option><option value="image-text-to-text">{t("Bild + Text")}</option><option value="feature-extraction">Embeddings</option><option value="sentence-similarity">{t("Textähnlichkeit")}</option><option value="automatic-speech-recognition">{t("Sprache → Text")}</option><option value="text-to-audio">{t("Text → Audio")}</option><option value="text-to-image">{t("Bildgenerierung")}</option></select><PublisherFilter value={hubAuthor} onChange={setHubAuthor}/><select className="hub-sort" aria-label={t("Ergebnisse sortieren")} value={hubSort} onChange={e=>setHubSort(e.target.value)}><option value="downloads">{t("Meiste Downloads")}</option><option value="likes">{t("Meiste Likes")}</option><option value="lastModified">{t("Zuletzt aktualisiert")}</option><option value="createdAt">{t("Neueste Modelle")}</option></select><button className="primary" disabled={hubLoading}>{t("Suchen")}</button><button type="button" className="button" disabled={!query.includes("/")} onClick={()=>void showDetail(query.trim())}>{t("Repository öffnen")}</button></form><div className="catalog-layout"><div className={`hub-list-shell ${hubNext?"has-more":""}`}><div className="hub-list" tabIndex={0} role="region" aria-label={t("Suchergebnisse – scrollbar")}>{hub.map(m=><button key={m.id} className={`hub-item ${selectedHub===m.id?"chosen":""}`} onClick={()=>void showDetail(m.id)}><div className="model-icon"><Boxes size={18}/></div><div><b>{m.id}</b><div className="badge-row"><CatalogBadge badge={modelType(m.pipeline_tag,m.tags)}/></div><small>{number(m.downloads)} Downloads{m.likes!=null?` · ${number(m.likes)} Likes`:""}{" "}{t("· Typ laut Hugging Face")}</small></div></button>)}{hubLoading && <p>{t("Suchergebnisse werden geladen …")}</p>}{searched && !hubLoading && !hub.length && !hubError && <p>{t("Keine GGUF-Repositories gefunden. Prüfe die Schreibweise sowie Modelltyp und Herausgeber.")}</p>}</div>{hubNext && <button type="button" className="button hub-load-more" disabled={hubLoading} onClick={()=>void loadMoreHub()}>{hubLoading?t("Lädt …"):t("Mehr laden")}</button>}</div><div className="catalog-detail" ref={catalogDetailRef} tabIndex={0} role="region" aria-label={t("Modelldetails – scrollbar")}>{detailLoading?<p>{t("Modelldetails werden geladen …")}</p>:detail?<><div className="eyebrow">{t("MODELLDETAILS · HUGGING FACE")}</div><h2>{detail.id}</h2><div className="badge-row catalog-heading"><CatalogBadge badge={modelType(detail.pipeline,detail.tags)}/><span className="catalog-badge badge-unknown" title={t("Es wurde kein Funktionstest für diese konkrete GGUF-Datei durchgeführt.")}>{t("Server-Kompatibilität ungeprüft")}</span></div><p className="catalog-explainer">{t("Der Modelltyp stammt aus den Hugging-Face-Angaben zum Repository. Eine Angabe oder Farbe bestätigt nicht, dass die ausgewählte Datei auf diesem Server funktioniert.")}</p>{storageInfo}<ModelPackagePicker key={detail.id} files={detail.files} pipeline={detail.pipeline} tags={detail.tags} incomplete={detail.limitReached} gated={!!detail.gated} hasToken={!!hfToken.trim()} busy={downloadStarting||!!packageJob&&["preparing","downloading","verifying","registering","pausing","cancelling"].includes(packageJob.status)} variant={variant} projector={packageProjector} onVariant={v=>{setVariant(v);setPackageProjector(v?projectorFiles(detail.files,v)[0]?.path??"":"")}} onProjector={setPackageProjector} onDownload={()=>void startPackage({repo:detail.id,revision:detail.revision,modelFile:variant,projectorFile:packageProjector||null,modelRoot,serverRoot:root})}/><div className="facts"><span>{t("Herausgeber")}</span><b>{detail.id.split("/")[0]}</b><span>{t("Typ laut Hub")}</span><b>{detail.pipeline ?? t("Unbekannt")}</b><span>{t("Basismodell laut Modellkarte")}</span><b>{detail.card?.base_model ? String(detail.card.base_model) : t("Unbekannt")}</b><span>{t("Lizenz laut Modellkarte")}</span><b>{detail.card?.license ? String(detail.card.license) : t("Unbekannt")}</b><span>{t("Zugang")}</span><b>{detail.gated == null ? t("Unbekannt") : detail.gated ? t("Eingeschränkt – Freigabe und Anmeldung nötig") : t("Laut Hub offen")}</b><span>{t("Familie laut Hub")}</span><b>{detail.gguf?.architecture ?? t("Unbekannt")}</b><span>{t("Parameter gesamt laut Hub")}</span><b>{number(detail.gguf?.total)}</b><span>{t("Aktive Parameter (MoE)")}</span><b>{t("Unbekannt")}</b><span>{t("Modellkontext laut Hub")}</span><b>{detail.gguf?.context_length==null?t("Unbekannt"):`${number(detail.gguf.context_length)} Token`}</b><span>{t("API-Modell-ID")}</span><b>{t("Noch kein Profil angelegt")}</b><span>Revision</span><b>{detail.revision}</b></div><div className="capabilities catalog-capabilities">{capabilityBadges(detail.pipeline,detail.tags,{projector:projectorFiles(detail.files,variant||undefined).length?"available":undefined}).map(b=><CatalogBadge key={b.label} badge={b}/>)}</div><p className="hint">{t("Hub-Angaben beschreiben das Repository; sie bestätigen keine Funktion des konkreten Serverprofils. Nicht gemeldete Fähigkeiten sind unbekannt.")}</p><label className="field">{t("Modellordner")}<input value={modelRoot} readOnly aria-label={t("Modellordner (in Einstellungen ändern)")}/></label>{storageInfo}<details className="individual-files"><summary>{t("Alle GGUF-Dateien einzeln anzeigen (erweitert)")}</summary><h2>{t("GGUF-Dateien")}</h2><p className="file-guide">{t("Die Dateien sind oft verschiedene Quantisierungen desselben Modells. Für einen ersten Test meist")}{" "}<b>{t("eine")}</b>{" "}{t("passende Einzeldatei auswählen; Q4_K_M ist häufig ein guter Einstieg. „Teil x von y“ bedeutet, dass alle Teile benötigt werden. Vision-/Draft-Zusatzdateien ersetzen das Hauptmodell nicht. Dateigröße ist nicht gleich VRAM-Bedarf: Kontext und Laufzeit benötigen zusätzlich Speicher.")}</p>{detail.limitReached && <p>{t("Die Dateiliste ist möglicherweise unvollständig.")}</p>}{detail.files.length===0 && <p>{t("Keine GGUF-Dateien gefunden.")}</p>}{detail.files.map(f=><div className="file-row" key={f.path}><div><b>{f.path}</b><small>{gb(f.size)} · GGUF · {f.path.match(/(?:UD-)?(?:IQ[0-9]+_[A-Za-z0-9_]+|Q[0-9]+_[A-Za-z0-9_]+)/i)?.[0] ?? t("Quantisierung unbekannt")} · {f.sha256?t("SHA-256 verfügbar"):t("Keine SHA-256-Prüfsumme")}{/mmproj/i.test(f.path)?t(" · Vision-Zusatzdatei"):""}{isDraftFile(f.path)?t(" · Vermutlich EAGLE-/Draft-Zusatzmodell"):""}{/\d{5}-of-\d{5}/i.test(f.path)?t(" · Mehrteilige Datei"):""}</small><small className="quant-hint">{quantizationHint(f.path)}</small><div className="badge-row file-badges">{fileBadges(f.path).map(b=><CatalogBadge key={b.label} badge={b}/>)}</div></div><button className="button" disabled={downloadStarting||!!packageJob&&["preparing","downloading","verifying","registering","pausing","cancelling"].includes(packageJob.status)||!f.sha256||(!!detail.gated&&!hfToken.trim())} onClick={()=>void startDownload(f.path)}>{downloadStarting?t("Wird vorbereitet …"):"Download"}</button></div>)}<p className="hint">{t("Eingeschränkte Modelle benötigen eine Freigabe bei Hugging Face und ein passendes Token. Das Token wird nicht gespeichert. Mehrteilige Modelle: jeden Teil einzeln herunterladen; sie werden nach Prüfung aller Teile gemeinsam erkannt. Eine passende Vision-Zusatzdatei muss bei Einzeldownloads separat heruntergeladen und zugeordnet werden.")}</p></details>{detail.readme && <details><summary>{t("Modellkarte anzeigen")}</summary><pre className="model-card">{detail.readme}</pre></details>}</>:<div className="empty">{t("Wähle ein Suchergebnis für Details und Dateien.")}</div>}</div></div></>}
{tab==="Aktivität" && <><div className="eyebrow">{t("PROTOKOLL")}</div><h1>{t("Aktivität")}</h1><p>{t("Modellbetrieb und ausgewählte API-Ereignisse. Diese Ansicht zeigt keine Chat-Inhalte oder Schlüssel.")}</p>{gpuLiveOverview ?? <div className="quick-grid"><div className="access-card"><b>{t("Modellbetrieb")}</b><p>{loaded ? `${loaded.id} · ${loaded.state==="sleeping"?t("Ruhezustand"):loaded.slotBusy===true?t("In Bearbeitung"):loaded.slotBusy===false?t("Bereit"):t("Belegung unbekannt")}` : t("Kein Modell geladen")}</p></div><div className="access-card"><b>{t(data?.info?.gpus ? "NVIDIA-Auslastung" : "GPU-Auslastung")}</b><p>{gpu ? t("{0} % · VRAM {1} / {2} GiB", [gpu.gpuPercent, (gpu.vramUsedMiB/1024).toFixed(1), (gpu.vramTotalMiB/1024).toFixed(1)]) : t("Nicht verfügbar")}</p><p>{t("Gesamte Grafikkarte, einschließlich anderer Programme")}</p></div></div>}<p className="hint">{t("Momentaufnahme · Aktualisierung etwa alle fünf Sekunden. Modell-ID und Tokenzahlen erscheinen, soweit die Anfrage und die Serverantwort sie liefern. Ältere Einträge enthalten diese Daten nicht.")}</p><label className="activity-filter">{t("Ereignisse anzeigen")}{" "}<select aria-label={t("Ereignisse filtern")} value={activityFilter} onChange={e=>setActivityFilter(e.target.value)}><option value="all">{t("Alle Ereignisse")}</option><option value="api">{t("API-Anfragen")}</option><option value="server">{t("Server & Modell")}</option></select></label>{activityFilter!=="server" && <><h2>{t("API-Anfragen")}</h2><div className="log">{apiEvents.length ? apiEvents.map((e,i)=><div key={i}>{apiEventText(e)}</div>) : <div>{t("Keine API-Anfragen aufgezeichnet.")}</div>}</div></>}{activityFilter!=="api" && <><h2 className="activity-section">{t("Server & Modell")}</h2><div className="log">{(events.length || appEvents.length) ? [...events,...appEvents].map((e,i)=><div key={i}>{e}</div>) : <div>{t("Keine unterstützten Ereignisse verfügbar.")}</div>}</div><p className="hint">{t("Modell- und Serverereignisse sind gefiltert; einige Serverzeiten bezeichnen die Laufzeit des Prozesses.")}</p></>}</>}{tab==="Downloads" && <><div className="eyebrow">{t("DATEIEN")}</div><h1>Downloads</h1><p>{t("Fortschritt und Integritätsprüfung des aktuellen Modell-Downloads. Downloads laufen, solange die App geöffnet ist; Teildateien können später fortgesetzt werden.")}</p>{storageInfo}{(packageJob||packagePlan)&&<div className="access-card package-progress"><div className="eyebrow">{t("MODELLPAKET")}</div><h2>{packageJob?.repo??packagePlan?.repo}</h2><p>{packageJob?.modelFile??packagePlan?.modelFile}</p>{packageJob&&<><p>{({preparing:t("Wird vorbereitet"),downloading:t("Lädt"),verifying:t("Prüft vorhandene Datei"),registering:t("Wird zum Server hinzugefügt"),pausing:t("Wird pausiert"),cancelling:t("Wird abgebrochen"),paused:t("Pausiert"),cancelled:t("Abgebrochen"),error:t("Fehler"),registration_pending:t("Einrichtung ausstehend"),complete:t("Abgeschlossen")} as Record<string,string>)[packageJob.status]??packageJob.status} · {packageJob.completed} / {packageJob.total}{" "}{t("Dateien")}</p>{packageJob.currentFile&&<p>{t("Aktuelle Datei:")}{" "}{packageJob.currentFile}</p>}<p>{packageJob.message}</p>{job&&packageJob.currentFile===job.file&&["downloading","verifying","pausing","cancelling"].includes(packageJob.status)&&<><progress max={job.total||1} value={job.downloaded}/><p>{gb(job.downloaded)} / {gb(job.total)}</p></>}{["preparing","downloading","verifying"].includes(packageJob.status)&&<div className="buttons"><button className="button" onClick={()=>void invoke("pause_package",{cancel:false}).catch(e=>setError(String(e)))}>{t("Paket pausieren")}</button><button className="button" onClick={()=>void invoke("pause_package",{cancel:true}).catch(e=>setError(String(e)))}>{t("Paket abbrechen")}</button></div>}</>}{packagePlan&&(!packageJob||["paused","cancelled","error","registration_pending"].includes(packageJob.status))&&<><p>{t("Das Paket kann fortgesetzt werden. Bereits vorhandene Dateien werden erneut anhand ihrer Prüfsumme geprüft.")}</p><div className="buttons"><button className="button" disabled={downloadStarting||!!job&&["downloading","verifying","registering","pausing","cancelling"].includes(job.status)} onClick={()=>void startPackage(packagePlan)}>{t("Paket fortsetzen")}</button><button className="button" onClick={async()=>{if(await confirmAction(t("Paketfortsetzung aus der Liste entfernen? Bereits heruntergeladene Dateien und Teildateien bleiben erhalten."))){void invoke("dismiss_package").then(()=>{localStorage.removeItem("nmsPackagePlan");setPackagePlan(null);setPackageJob(null)}).catch(e=>setError(String(e)))}}}>{t("Aus Liste entfernen")}</button></div><p className="hint">{t("Für zugangsbeschränkte Repositories das Hugging-Face-Token in den Einstellungen erneut eingeben.")}</p></>}</div>}{job&&!packageJob?<div className="access-card"><b>{job.file}</b><p>{job.repo} · {downloadLabel(job.status)} · {gb(job.downloaded)} / {gb(job.total)}</p><progress max={job.total || 1} value={job.downloaded}/><p>{job.message || " "}</p><p className="path">{job.target}</p>{job.status==="downloading" && <div className="buttons"><button className="button" onClick={()=>void invoke("pause_download").catch(e=>setError(String(e)))}>{t("Pausieren")}</button><button className="button" onClick={()=>void invoke("cancel_download").catch(e=>setError(String(e)))}>{t("Abbrechen")}</button></div>}{(job.status==="paused"||job.status==="cancelled"||job.status==="error") && <><p>{t("Die Teildatei kann fortgesetzt oder verworfen werden.")}</p><div className="buttons">{pendingDownloads.find(p=>p.repo===job.repo&&p.file===job.file) && <button className="button" onClick={()=>{const p=pendingDownloads.find(p=>p.repo===job.repo&&p.file===job.file);if(p)void resumePending(p)}}>{t("Fortsetzen")}</button>}<button className="button" onClick={async()=>{if(await confirmAction(t("Die unvollständige Teildatei dieses Downloads löschen?")))void invoke("discard_download").catch(e=>setError(String(e)))}}>{t("Teildatei verwerfen")}</button></div></>}{job.status==="complete" && <p>{t("Wenn das Modell eingerichtet wurde, findest du es unter Meine Modelle.")}</p>}</div>:(!packageJob&&!packagePlan?<div className="empty">{t("Noch kein Download in dieser App-Sitzung.")}</div>:null)}<div className="divider"/><h2>{t("Unvollständige Downloads")}</h2><p>{t("Wiedergefundene Teildateien im Modellordner")}{" "}{modelRoot}.</p>{pendingDownloads.filter(p=>!job||job.repo!==p.repo||job.file!==p.file).map(p=><div className="file-row" key={p.repo+":"+p.file}><div><b>{p.file}</b><small>{p.repo} · {gb(p.downloaded)} / {gb(p.total)}</small></div><button className="button" disabled={!!job && ["downloading","verifying","pausing","cancelling","registering"].includes(job.status)} onClick={()=>void resumePending(p)}>{t("Fortsetzen")}</button></div>)}<p className="hint">{t("Für zugangsbeschränkte Repositories das Hugging-Face-Token vorher in den Einstellungen eingeben.")}</p></>}
    </div></section></main>;
}
export default App;
