import istaPackage from "./ista-package.json";
import { MemoryPolicySettings } from "./MemoryPolicySettings";
import { LogRetentionSettings } from "./LogRetentionSettings";
import { changeDocumentLanguage, errorText, getAppLanguage, hasAppLanguage, saveAppLanguage, t, type AppLanguage } from "./language";
import { Fragment, lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Activity, BookOpen, Boxes, ChevronRight, Download, ExternalLink, Globe2, KeyRound, LayoutGrid, LoaderCircle, LockKeyhole, Play, Plus, RefreshCw, Server, Settings, Square } from "lucide-react";
import "./App.css";
import { ModelSettingsDialog, type DraftPackProgress, type ProfileSettings } from "./ModelSettingsDialog";
import {CacheLimitSelect, cacheSize, totalCachePresets} from "./CacheLimitSelect";
import { SetupDialog, type SetupOptions } from "./SetupDialog";
import { ConfirmDialog } from "./ConfirmDialog";
import { ApiKeySettingsDialog } from "./ApiKeySettingsDialog";
import { StatusToast } from "./StatusToast";
import { UpdateNotices } from "./UpdateNotices";
import { AppUpdateSettings, RuntimeUpdateSettings, localizedUpdateNotes, runtimeUpdateQueue, type AppUpdate, type AppUpdateProgress, type RuntimeComponent, type RuntimeProgress, type RuntimeUpdate, type StrataUpdate, type VulkanUpdate } from "./UpdateSettings";
import { gpuLabel, gpuMode, gpuModeNames, GpuModePicker, GpuModeSettings, GpuOverview, type GpuMode, type ActiveGpu, type GpuAdapterActivity, type GpuConfiguration, type GpuSettings } from "./GpuSettings";
import type { LoadedMemory, StrataPlacement, StrataProcessActivity } from "./OverviewStatus";
import { Monitoring, MonitoringCache, MonitoringModelStatus, type LiveRate, type ModelUsage } from "./Monitoring";
import { MonitoringRequests } from "./MonitoringRequests";
import { LocalRegisteredPackage, PackageRegistrySettings, type RegisteredVariant } from "./PackageRegistry";
import { ModelPackagePicker } from "./ModelPackagePicker";
import { PublisherFilter } from "./PublisherFilter";
import { ToggleSwitch } from "./ToggleSwitch";
import { ApiRequestLog, type ApiEvent } from "./ApiRequestLog";
import { modelType, fileBadges, quantizationHint, catalogCapabilities, catalogCardEvidence, catalogModelType, modelDetailBadges, canAutoChat, canChat, isAuxiliaryModelFile, isDraftFile, isGgufSourceLabel, isNativeStrata, isVisionProjector, modelVariants, projectorFiles, profileDisplayLabel, profileRuntimeName, reasoningSummary, type ProfileRuntime, type ReasoningValue, type Badge, type CatalogCapability, type ConfirmedCapabilities, type HubCard, type ReportedCapabilities } from "./catalog";

const OfflineGuide = lazy(() => import("./OfflineGuide"));
type ApiKeyEntry = {id:string;name:string;profileManagement?:boolean;advancedProfileManagement?:boolean};
type ModelFileRole = "main"|"splitPart"|"projector"|"draft"|"ple"|"controlVector"|"auxiliary"|"unsupported";
type ModelFileIssue = {role:ModelFileRole;path:string;blocking:boolean};
type Profile = { runtime?: ProfileRuntime | null; embeddedTemplate?:boolean; gpuSlot?:number|null; gpuAssignmentMissing?:boolean; slotBusy?:boolean|null; id: string; displayName?: string | null; quantization?: string | null; state: string; path: string | null; size: number | null; fileMissing?: boolean; modelFileIssues?: ModelFileIssue[]; configuredContext: number | null; loadedContext: number | null; modelContext: number | null; meta: { n_params?: number; ftype?: string } | null; reported?: ReportedCapabilities | null; confirmedCapabilities?: ConfirmedCapabilities | null; reasoningDefault?: ReasoningValue | null; configuredProjectorPresent?:boolean|null;configuredProjector?: string | null; loadedMemory?: LoadedMemory | null; modelUsage?: ModelUsage | null; strataPlacement?: StrataPlacement | null; strataControlPid?: number | null; promptCacheOnDisk?: boolean | null };
type GpuActivity = {gpuPercent:number;vramUsedMiB:number;vramTotalMiB:number};
type ModelPhase = "loading" | "unloading";
type ModelActivity = {working:boolean; phase?:ModelPhase; rates:LiveRate[]};

function sameModelActivity(previous: ModelActivity | null, current: ModelActivity | null): boolean {
  if (!previous || !current) return previous === current;
  return previous.working === current.working && previous.phase === current.phase &&
    previous.rates.length === current.rates.length && previous.rates.every((sample, index) => {
      const next = current.rates[index];
      return sample.gpuSlot === next.gpuSlot && sample.tokensPerSecond === next.tokensPerSecond &&
        sample.promptTokensPerSecond === next.promptTokensPerSecond && sample.lastPromptTokensPerSecond === next.lastPromptTokensPerSecond &&
        sample.phase === next.phase && sample.sampledAt === next.sampledAt &&
        sample.inputTokens === next.inputTokens && sample.outputTokens === next.outputTokens;
    });
}
type StartupSettings = {taskPresent?:boolean;configAvailable?:boolean;appStart:boolean;serverStart:boolean;taskRegistered:boolean};
type NetworkSettings = { localEnabled: boolean; lanEnabled: boolean; lanAddress: string; httpPort: number; httpsPort: number; internalPort: number };
type Snapshot = { http: boolean; https: boolean; routerAvailable: boolean; runtimeMissing?: boolean; apiKeyEnabled: boolean | null; apiAvailable: boolean; keyExists: boolean; info: { version?: string; build?: string; gpus?: ActiveGpu[]; gpuMode?: GpuMode; capabilities?: {schemaVersion?: number} } | null; profiles: Profile[]; portConflict?:string|null; gatewayStartedAt?: string | null };
type Network = { ips: string[]; rules: { name: string; enabled: boolean; direction: string; action: string; profile: string; port: string; remote: string[] }[] };
type LocalMetadata = {strata?:{family:string|null; model:string|null}|null;gguf:Record<string,string|number>;template?:Partial<Record<CatalogCapability, boolean>>;source:{repo:string;pipeline:string|null;revision:string;tags?:string[]}|null};
type HubFile = {path:string;size:number;sha256:string|null;role?:ModelFileRole};
type HubDetail = HubCard & {id:string;revision:string;gated:boolean|string|null;pipeline:string|null;card:Record<string,unknown>|null;tags:string[]|null;gguf:{architecture:string|null;total:number|null;context_length:number|null}|null;files:HubFile[];limitReached:boolean;registeredVariants?:RegisteredVariant[];registrySequence?:number|null};
type PackagePlan = {repo:string;revision:string;modelFile:string;projectorFile:string|null;externalWeights?:string[];strataProfile?:boolean;modelRoot:string;serverRoot:string;verifiedFiles?:boolean;registrySequence?:number|null};
type PackageJob = {registrySequence?:number|null;id:string;modelRoot:string;transferId:string|null;repo:string;revision:string;modelFile:string;projectorFile:string|null;externalWeights?:string[];strataProfile?:boolean;status:string;currentFile:string|null;completed:number;total:number;message:string;verificationRead?:number;verificationTotal?:number;verificationBytesPerSecond?:number|null};
type BulkPreview = {configSha256:string;plan:{add:{path:string;id:string;typeUnknown:boolean}[];skipped:{path:string;reason:string}[]}};
type PromptCacheStatus = {limitMiB:number;totalBytes:number;profileCount:number;profiles:{id:string;bytes:number;path:string|null}[]};
type PendingDownload = {repo:string|null;revision:string|null;file:string;target:string;downloaded:number;total:number|null;resumable:boolean;partialExists:boolean;metadataExists:boolean;finalExists:boolean};
type DownloadJob = {id:string;repo:string;revision:string;file:string;packageFile:boolean;status:string;downloaded:number;total:number;message:string;target:string;bytesPerSecond?:number};
const activeTransfer = (status:string) => ["preparing","downloading","verifying","registering","pausing","cancelling"].includes(status);
const pathKey = (value:string) => value.replace(/\\/g,"/").replace(/^\/\/\?\//,"").replace(/\/+$/,"").toLowerCase();
const packageTarget = (item:Pick<PackagePlan,"repo"|"modelRoot"|"modelFile">) => JSON.stringify([pathKey(item.modelRoot),item.repo.toLowerCase(),item.modelFile.toLowerCase()]);
const samePlan = (first:Omit<PackagePlan,"serverRoot">,second:PackagePlan) =>
  packageTarget(first)===packageTarget(second) && first.revision===second.revision && (first.registrySequence??null)===(second.registrySequence??null) && first.projectorFile===second.projectorFile &&
  !!first.strataProfile===!!second.strataProfile&&JSON.stringify(first.externalWeights??[])===JSON.stringify(second.externalWeights??[]);
const sameFile = (pending:PendingDownload,job:DownloadJob) =>
  pathKey(pending.target)===pathKey(job.target);
type RemovalPlan = {modelPath:string;profiles:string[];files:string[];retainedFiles?:string[];retainedFolders?:string[];missingFiles?:string[]};
const fileRoleLabel = (role:ModelFileRole) => ({main:t("Hauptdatei"),splitPart:t("Modellteil"),projector:t("Vision-Zusatzdatei"),
  draft:t("Draft-Modell"),ple:t("PLE-/n-Gram-Datei"),controlVector:t("Steuervektor"),auxiliary:t("Zusatzdatei"),unsupported:t("Unbekannte Datei")}[role]);
type HubPage = {models:HubModel[];nextCursor:string|null};
type HubSearch = {query:string;task:string|null;author:string|null;sort:string;format?:"strata"};
const searchHubPage = ({format,task,...search}:HubSearch,cursor:string|null) => format==="strata"
  ? invoke<HubPage>("search_strata_catalogue",{...search,cursor})
  : invoke<HubPage>("search_huggingface",{...search,task,cursor});
type HubModel = { id: string; sha?: string; downloads?: number; likes?: number; gated?: boolean | string; pipeline_tag?: string; tags?: string[]; baseModelRepo?: string; hubTemplate?: HubCard["hubTemplate"] };
const hubCapabilities = [["reasoning", "Reasoning"], ["tools", "Tool-Aufrufe"], ["vision", "Vision"]] as const;
const isHubRepositoryId = (id: string) => /^(?!\.{1,2}\/)[\w.-]{1,96}\/(?!\.{1,2}$)[\w.-]{1,96}$/.test(id);
const hubCardKey = (model: HubModel) => `${model.id}@${model.sha}`;
type Tab = "Übersicht" | "Meine Modelle" | "Modellkatalog" | "Downloads" | "API & Zugang" | "Monitoring" | "Einstellungen" | "Handbuch";
const tabs: { name: Tab; icon: typeof Server }[] = [
  { name:"Übersicht", icon:LayoutGrid }, { name:"Meine Modelle", icon:Boxes }, { name:"Modellkatalog", icon:Globe2 }, { name:"Downloads", icon:Download }, { name:"API & Zugang", icon:KeyRound }, { name:"Monitoring", icon:Activity }, { name:"Einstellungen", icon:Settings }, { name:"Handbuch", icon:BookOpen },
];
const label = (s: string) => ({loaded:t("Geladen"), unloaded:t("Nicht geladen"), loading:t("Lädt"), unloading:t("Entlädt"), sleeping:t("Ruhezustand"),unknown:t("Unbekannt")}[s] ?? s);
const downloadLabel = (s:string) => ({preparing:t("Wird vorbereitet"),downloading:t("Lädt"),verifying:t("Prüft SHA-256"),pausing:t("Wird pausiert"),paused:t("Pausiert"),cancelling:t("Wird abgebrochen"),cancelled:t("Abgebrochen"),registering:t("Modell wird hinzugefügt"),registration_pending:t("Dateien geprüft · Einrichtung ausstehend"),complete:t("Dateien geprüft"),error:t("Fehler")}[s] ?? s);
const gb = (n: number | null) => n == null ? t("Unbekannt") : `${(n / 1024 ** 3).toFixed(2)} GiB`;
const transferSpeed = (bytesPerSecond: number) => {
  const useMiB = bytesPerSecond >= 1024 ** 2;
  const speed = bytesPerSecond / (useMiB ? 1024 ** 2 : 1024);
  return `${speed.toLocaleString(getAppLanguage(), {maximumFractionDigits:1})} ${useMiB ? "MiB/s" : "KiB/s"}`;
};
const downloadProgress = ({downloaded,total,status,bytesPerSecond}: DownloadJob) => {
  const size = `${gb(downloaded)} / ${gb(total)}`;
  return status === "downloading" && bytesPerSecond != null ? `${size} · ${transferSpeed(bytesPerSecond)}` : size;
};
const number = (n: number | null | undefined) => n == null ? t("Unbekannt") : n.toLocaleString(getAppLanguage());
const contextTokenCount = (n: number | null | undefined) => n == null ? t("Unbekannt") : t("{0} Token", [number(n)]);
function CatalogBadge({badge}:{badge:Badge}) { return <span className={`catalog-badge badge-${badge.tone}`} title={badge.detail} aria-label={`${badge.label}. ${badge.detail}`}>{badge.label}</span> }
function BadgeProgress({label}:{label:string}) {
  return <span className="catalog-badge badge-progress" role="status"><LoaderCircle size={13} aria-hidden="true"/>{label}</span>;
}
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
  const [refreshingView, setRefreshingView] = useState(false);
  const refreshMonitoring = useRef<(() => Promise<void>) | null>(null);
  const [monitorView,setMonitorView] = useState<"live"|"requests"|"logs">("live");
  const [monitorRequest,setMonitorRequest] = useState("");
  const monitoringLive = tab==="Monitoring" && monitorView==="live";
  const monitoringRequests = tab==="Monitoring" && monitorView==="requests";
  const monitoringLogs = tab==="Monitoring" && monitorView==="logs";
  const [guideSection,setGuideSection] = useState<string|null>(null);
  const [root,setRoot] = useState(() => localStorage.getItem("serverRoot") || "");
  const [rootDraft,setRootDraft] = useState(root);
  const [setupOptions,setSetupOptions]=useState<SetupOptions|null>(null);const [setupLoaded,setSetupLoaded]=useState(false);const [setupFailure,setSetupFailure]=useState("");
  const [data,setData] = useState<Snapshot | null>(null);
  const [selected,setSelected] = useState("");
  const [busy,setBusy] = useState(false);
  const [serverOperation,setServerOperation]=useState<"start"|"stop"|"restart"|null>(null);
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
  const [strataProcess,setStrataProcess]=useState<StrataProcessActivity|null>(null);
  const [gpuAdapters,setGpuAdapters]=useState<GpuAdapterActivity[]>([]);const [activityFilter,setActivityFilter]=useState("all");
  const [query,setQuery] = useState(""); const [hubTask,setHubTask] = useState(""); const [hubFormat,setHubFormat] = useState<"gguf"|"strata">("gguf"); const [hubAuthor,setHubAuthor]=useState(""); const [hubSort,setHubSort]=useState("downloads");const [searchSuggestion,setSearchSuggestion]=useState(""); const [hub,setHub] = useState<HubModel[]>([]); const [hubLoading,setHubLoading] = useState(false); const [hubError,setHubError] = useState(""); const [searched,setSearched] = useState(false);
  const [hubNext,setHubNext]=useState<string|null>(null);const [activeHubSearch,setActiveHubSearch]=useState<HubSearch|null>(null);
  const [capabilityFilter, setCapabilityFilter] = useState<Record<CatalogCapability, boolean>>({reasoning:false, tools:false, vision:false});
  const [hubCards, setHubCards] = useState(() => new Map<string, ReturnType<typeof catalogCardEvidence>>());
  const [hfToken,setHfToken]=useState("");
  const [downloadStarting,setDownloadStarting]=useState(false);const [variant,setVariant]=useState("");const [packageProjector,setPackageProjector]=useState("");
  const [packageJobs,setPackageJobs]=useState<PackageJob[]>([]);
  const [packagePlans,setPackagePlans]=useState<PackagePlan[]>(()=>{
    try {
      const saved=JSON.parse(localStorage.getItem("nmsPackagePlan")||"[]");
      return (Array.isArray(saved)?saved:[saved]).filter((plan):plan is PackagePlan=>
        !!plan&&["repo","revision","modelFile","modelRoot","serverRoot"].every(key=>typeof plan[key]==="string"));
    } catch { return []; }
  });
  const [downloadJobs,setDownloadJobs]=useState<DownloadJob[]>([]);
  const activeDownloads=packageJobs.filter(job=>activeTransfer(job.status)).length +
    downloadJobs.filter(job=>!job.packageFile&&activeTransfer(job.status)).length;
  const downloadSlotsFull=activeDownloads>=2;
  const pendingTransfers=downloadJobs.map(job=>job.id+":"+job.status).join("|");
  const catalogDetailRef=useRef<HTMLDivElement>(null);const libraryDetailRef=useRef<HTMLDivElement>(null);const detailRequest=useRef(0);const [selectedHub,setSelectedHub]=useState("");const [detail,setDetail]=useState<HubDetail|null>(null);const [detailLoading,setDetailLoading]=useState(false);
  const filteringCapabilities = hubCapabilities.some(([key]) => capabilityFilter[key]);
  const detailCard = useMemo(() => catalogCardEvidence(detail), [detail]);
  const detailModelBadge=detail?catalogModelType(detail.pipeline,detail.tags,detail.baseModel):null;
  const hubCardsPending = useMemo(() => filteringCapabilities ? hub.filter(model => model.sha &&
    !(model.id === detail?.id && model.sha === detail.revision) && !hubCards.has(hubCardKey(model))) : [],
    [filteringCapabilities, hub, hubCards, detail]);
  useEffect(() => {
    if (tab !== "Modellkatalog" || !hubCardsPending.length) return;
    const batch = hubCardsPending.slice(0, 6);
    let active = true;
    void invoke<(HubCard | null)[]>("hub_capability_cards", {
      models: batch.map(model => ({repo:model.id, revision:model.sha, baseModelRepo:model.baseModelRepo ?? null,indexedTemplate:Object.keys(model.hubTemplate??{}).length>0})),
    }).catch(() => []).then(cards => {
      if (!active) return;
      setHubCards(previous => {
        const next = new Map(previous);
        batch.forEach((model, index) => next.set(hubCardKey(model), catalogCardEvidence(cards?.[index])));
        return next;
      });
    });
    return () => {active = false;};
  }, [tab, hubCardsPending]);
  const visibleHub = useMemo(() => {
    const pending = new Set(hubCardsPending);
    return hub.flatMap(model => {
      if (pending.has(model)) return [];
      const selectedDetail = model.id === detail?.id && model.sha === detail.revision;
      const extra = hubCards.get(hubCardKey(model));
      const states = catalogCapabilities(selectedDetail ? detail.pipeline : model.pipeline_tag,
        selectedDetail ? detail.tags : model.tags,
        selectedDetail ? detailCard : {...extra,hubTemplate:{...extra?.hubTemplate,...model.hubTemplate}});
      const modelBadge = selectedDetail ? catalogModelType(detail.pipeline, detail.tags, detail.baseModel)
        : catalogModelType(model.pipeline_tag, model.tags);
      return hubCapabilities.every(([key]) => !capabilityFilter[key] || states[key].state === "supported")
        ? [{model, states, modelBadge}] : [];
    });
  }, [hub, hubCards, hubCardsPending, detail, detailCard, capabilityFilter, language]);
  const [modelRoot,setModelRoot]=useState(()=>localStorage.getItem("modelRoot") || "");
  const [modelRootDraft,setModelRootDraft]=useState(modelRoot);
  const [modelLifecycle,setModelLifecycle]=useState<{loadLastModel:boolean;idleMinutes:number}|null>(null);
  const [certFingerprint,setCertFingerprint]=useState<string|null>(null);const [certExportBusy,setCertExportBusy]=useState(false);
  const [apiKeys,setApiKeys]=useState<ApiKeyEntry[]>([]);const [apiKeyName,setApiKeyName]=useState("");
  const [editedApiKey,setEditedApiKey]=useState<ApiKeyEntry|null>(null);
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
  const activeGpuMode=data?.info?.gpuMode ?? (gpuConfiguration
    ? gpuMode(gpuConfiguration.settings)
    : (data?.info?.gpus?.length??0)>1 ? "separate" : "single");
  const selectedGpuWorkers=activeGpuMode==="shared" ? gpuConfiguration?.settings.sharedWorkers ?? activeGpuWorkers
    : activeGpuMode==="single" ? activeGpuWorkers.slice(0,1) : activeGpuWorkers;
  const cudaMissing=runtimeUpdate?.runtimeMissing === true;
  const runtimeMissing=data?.runtimeMissing ?? (
    selectedGpuWorkers.length ? selectedGpuWorkers.some(worker=>worker.backend==="cuda" ? cudaMissing : runtimeUpdate?.vulkan?.runtimeMissing === true) : cudaMissing
  );
  const runtimeUpdateBusy=selectedRuntimeCheck?.pending ?? true;
  const [runtimeUpdateError,setRuntimeUpdateError]=useState("");
  const [strataCheck,setStrataCheck]=useState<{root:string;offer:StrataUpdate|null;error:string;pending:boolean}>();
  const strataRequest=useRef(0);
  const strataPendingRoot=useRef<string|null>(null);
  const [strataReminder,setStrataReminder]=useState(0);
  const strataStatus=strataCheck?.root===root ? strataCheck : undefined;
  const [nmsUpdate,setNmsUpdate]=useState<AppUpdate|null>(null);
  const [runtimeInstalling,setRuntimeInstalling]=useState<RuntimeComponent|null>(null);
  const [runtimeProgress,setRuntimeProgress]=useState<RuntimeProgress|null>(null);
  const runtimeOperation=useRef(false);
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
    if(!version||!nmsUpdate?.installReady||nmsUpdateBusy||nmsInstalling||runtimeOperation.current)return;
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
    else if(!setup.available){
      if(!savedRoot&&setup.existing){setRoot(setup.serverRoot);setRootDraft(setup.serverRoot)}
      if(!savedModels&&(savedRoot||setup.existing)){setModelRoot(setup.modelRoot);setModelRootDraft(setup.modelRoot)}
    }
    setSetupLoaded(true)});return()=>{live=false}},[]);
  const setupReady=setupLoaded&&!setupOptions&&!setupFailure;
  const [promptCache,setPromptCache]=useState<PromptCacheStatus|null>(null);
  const [promptCacheTotal,setPromptCacheTotal]=useState<number|null>(null);
  const [cacheBusy,setCacheBusy]=useState(false);
  const refreshPromptCache=useCallback(async()=>{
    const result=await invoke<PromptCacheStatus|null>("prompt_cache_action",{serverRoot:root,action:"status"});
    setPromptCache(result);
    setPromptCacheTotal(result?.limitMiB ?? null);
  },[root]);
  useEffect(()=>{
    if(!setupReady||!root||(tab!=="Meine Modelle"&&tab!=="Einstellungen"&&!monitoringLive))return;
    void refreshPromptCache().catch(()=>{});
    if(tab==="Meine Modelle"||monitoringLive){
      const timer=setInterval(()=>{if(!document.hidden)void refreshPromptCache().catch(()=>{});},monitoringLive?15000:5000);
      return()=>clearInterval(timer);
    }
  },[tab,root,setupReady,refreshPromptCache,monitoringLive]);
  const clearPromptCache=async(id?:string)=>{
    const bytes=id ? promptCache?.profiles.find(profile=>profile.id===id.toLowerCase())?.bytes : promptCache?.totalBytes;
    if(!bytes||cacheBusy)return;
    const size=cacheSize(bytes/1024**2);
    const message=id ? t("Gespeicherten Cache für {0} löschen? Frei werden {1}.",[id,size])
      : t("Gespeicherte Caches für {0} Profile löschen? Frei werden {1}.",[promptCache?.profileCount ?? 0,size]);
    if(!await confirmAction(message,t("Cache löschen"),t("Löschen")))return;
    setCacheBusy(true);
    try {
      const result=await invoke<PromptCacheStatus>("prompt_cache_action",{serverRoot:root,action:"clear",id:id??null});
      setPromptCache(result);
    } catch(error) { setError(String(error)); }
    finally { setCacheBusy(false); }
  };
  const savePromptCacheTotal=async()=>{
    if(!promptCacheTotal||!Number.isInteger(promptCacheTotal)||promptCacheTotal<1||promptCacheTotal>2147483647)return;
    if(promptCache&&promptCacheTotal*1024**2<promptCache.totalBytes &&
        !await confirmAction(t("Das neue Limit ist kleiner als der belegte Speicherplatz. Ältere Cache-Dateien werden entfernt.")))return;
    setCacheBusy(true);
    try {
      const result=await invoke<PromptCacheStatus>("prompt_cache_action",{serverRoot:root,action:"limit",limitMib:promptCacheTotal});
      setPromptCache(result);
      setNotice(t("Cache-Gesamtlimit gespeichert."));
    } catch(error) { setError(String(error)); }
    finally { setCacheBusy(false); }
  };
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
  const refreshKeys=useCallback(async()=>{setApiKeys(await invoke<ApiKeyEntry[]>("list_api_keys",{serverRoot:root}))},[root]);
  useEffect(()=>{if(tab==="API & Zugang")void refreshKeys().catch(e=>setError(String(e)))},[tab,refreshKeys]);
  const saveKeyPermissions=async(key:ApiKeyEntry,profileManagement:boolean,advancedProfileManagement:boolean)=>{
    for (const [permission,value,scope] of [
      ["profileManagement",profileManagement,"profile-management"],
      ["advancedProfileManagement",advancedProfileManagement,"advanced-profile-management"],
    ] as const) {
      if ((key[permission]??false)===value) continue;
      const message = await invoke<string>("change_api_key",{serverRoot:root,
        action:(value?"grant-":"revoke-")+scope,keyId:key.id,name:null});
      setApiKeys(keys=>keys.map(entry=>entry.id===key.id?{...entry,[permission]:value}:entry));
      setEditedApiKey(entry=>entry?.id===key.id?{...entry,[permission]:value}:entry);
      setNotice(t(message));
    }
  };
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
    if (activeDownloads || downloadStarting) {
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
  const checkStrataUpdate=useCallback(async(remind=false)=>{
    if(strataPendingRoot.current===root)return;
    strataPendingRoot.current=root;
    const request=++strataRequest.current;
    setStrataCheck(previous=>({root,offer:previous?.root===root ? previous.offer : null,error:"",pending:true}));
    try {
      const offer=await invoke<StrataUpdate>("check_strata_update",{serverRoot:root});
      if(strataRequest.current===request){
        setStrataCheck({root,offer,error:"",pending:false});
        if(remind)setStrataReminder(value=>value+1);
      }
    } catch(error) {
      if(strataRequest.current===request)setStrataCheck({root,offer:null,error:String(error),pending:false});
    } finally {
      if(strataRequest.current===request)strataPendingRoot.current=null;
    }
  },[root]);
  const checkAllRuntimeUpdates=useCallback((remind=false)=>{
    void checkRuntimeUpdate(remind);
    void checkStrataUpdate(remind);
  },[checkRuntimeUpdate,checkStrataUpdate]);
  useEffect(()=>{
    if(!setupReady||!root)return;
    checkAllRuntimeUpdates();
    return ()=>{
      runtimeRequest.current++;runtimePendingRoot.current=null;
      strataRequest.current++;strataPendingRoot.current=null;
    };
  },[root,setupReady,checkAllRuntimeUpdates]);
  useEffect(()=>{
    let disposed=false;
    let unlisten: (()=>void)|undefined;
    void listen("nms-update-check-due",()=>{
      if(disposed||nmsInstalling||runtimeOperation.current)return;
      void checkNmsUpdate(true);
      if(setupReady&&root)checkAllRuntimeUpdates(true);
    }).then(stop=>{
      if(disposed)stop();
      else unlisten=stop;
    }).catch(()=>{});
    return ()=>{disposed=true;unlisten?.()};
  },[checkNmsUpdate,checkAllRuntimeUpdates,nmsInstalling,root,setupReady]);
  const installRuntimeUpdate=async(target:RuntimeComponent|"all")=>{
    if(runtimeOperation.current || runtimeUpdateBusy || strataStatus?.pending || nmsInstalling)return;
    runtimeOperation.current=true;
    let completed=false;
    try {
      const strataOffer=strataStatus?.offer;
      const offer=runtimeUpdate ?? (target!=="all" && target!=="strata" && runtimeMissing ? await checkRuntimeUpdate() : null);
      if(target!=="strata" && target!=="all" && !offer)return;
      if(target==="strata" && !strataOffer?.updateAvailable)return;
      const vulkan=offer?.vulkan;
      const queue=target==="all"
        ? runtimeUpdateQueue(selectedRuntimeCheck?.failed ? null : offer??null,strataOffer)
        : [target];
      if(!queue.length || (target==="vulkan" && !vulkan?.updateAvailable))return;

      const missing=offer?.runtimeMissing === true;
      let title=t("Alle aktualisieren");
      let message=t("Alle verfügbaren Laufzeitupdates installieren? Der Modellserver kann währenddessen neu starten.");
      if(target==="strata"){
        title=t(strataOffer?.repairRequired ? "Strata reparieren" : strataOffer?.installed ? "Strata aktualisieren" : "Strata installieren");
        message=t("Strata Control und die passenden CUDA-Engines in den NMS-Serverordner herunterladen und installieren?");
      } else if(target==="vulkan"){
        title=t("AMD/Vulkan installieren");
        message=t("Offizielle AMD/Vulkan-Laufzeit herunterladen und installieren? Wenn sie aktiv ist, startet der Server kurz neu.");
      } else if(target!=="all"){
        title=missing ? t("Laufzeit installieren") : target==="llama" ? t("llama.cpp aktualisieren") : t("CUDA aktualisieren");
        const name=target==="llama" ? "llama.cpp b"+offer?.latestBuild : t("die CUDA-12.4-Laufzeit");
        message=missing ? t("llama.cpp und die passende CUDA-Laufzeit herunterladen und installieren?")
          : t("Jetzt ")+name+t(" herunterladen und installieren? Ein laufender Modellserver wird kurz neu gestartet.");
      }
      if(!await confirmAction(message,title,t("Installieren")))return;
      setRuntimeUpdateError("");
      for(const component of queue){
        setRuntimeInstalling(component);
        setRuntimeProgress({phase:"checking"});
        const onProgress=new Channel<RuntimeProgress>(setRuntimeProgress);
        try {
          if(component==="strata" && strataOffer){
            const result=await invoke<StrataUpdate>("install_strata_update",{serverRoot:root,expectedSequence:strataOffer.sequence,onProgress});
            setStrataCheck(previous=>previous?.root===root ? {root,offer:result,error:"",pending:false} : previous);
          } else if(component==="vulkan" && vulkan && offer){
            const result=await invoke<VulkanUpdate>("install_vulkan_runtime",{
              serverRoot:root,expectedBuild:vulkan.latestBuild,expectedDigest:vulkan.digest,onProgress
            });
            setRuntimeCheck(previous=>previous?.root===root ? {root,result:{...(previous.result??offer),vulkan:result},pending:false,failed:false} : previous);
          } else if(offer && (component==="llama" || component==="cuda")){
            const result=await invoke<RuntimeUpdate>("install_runtime_update",{
              serverRoot:root,component,expectedBuild:offer.latestBuild,expectedCudaDigest:offer.cudaDigest,onProgress
            });
            setRuntimeCheck(previous=>previous?.root===root ? {root,result:{...result,vulkan:result.vulkan??previous.result?.vulkan??vulkan},pending:false,failed:false} : previous);
          }
          completed=true;
        } finally {
          onProgress.onmessage=()=>{};
        }
      }
      setNotice(target==="all" ? t("Alle verfügbaren Laufzeitupdates wurden installiert.")
        : target==="strata" ? t("Strata-Laufzeit installiert.")
        : target==="vulkan" ? t("AMD/Vulkan-Laufzeit installiert.")
        : missing ? t("Modellserver-Laufzeit installiert.")
        : target==="llama" ? t("llama.cpp wurde aktualisiert.") : t("CUDA wurde aktualisiert."));
    } catch(error){setRuntimeUpdateError(String(error));}
    finally{
      if(completed)await Promise.allSettled([refresh(),refreshGpuConfiguration()]);
      runtimeOperation.current=false;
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
  const [pendingDownloadError,setPendingDownloadError]=useState("");
  const pendingSequence=useRef(0);
  const [projector,setProjector]=useState("");
  const [ngramFile,setNgramFile]=useState("");
  type LocalModelFile = {registered?:boolean;path:string;size:number;modelTask?:string|null;infoError?:boolean;role?:ModelFileRole;llamaFileIssues?:ModelFileIssue[];sameDownloadFiles?:string[];sameDownloadFileCount?:number};
  const [modelScan,setModelScan]=useState<{root:string;files:LocalModelFile[];error:string}|null>(null);
  const [scanningModelRoot,setScanningModelRoot]=useState<string|null>(null);
  const scanSequence=useRef(0);
  const [selectedFile,setSelectedFile]=useState("");
  type StrataPlan = {family:string|null; model:string|null; files:string[]; issues:string[]; canPrepare:boolean};
  const [strataPlan,setStrataPlan]=useState<{root:string;file:string;ple:string;plan:StrataPlan}|null>(null);
  const [localPle,setLocalPle]=useState<{root:string;file:string;required:boolean;candidates:string[];error?:string}|null>(null);
  const currentScan=modelScan?.root===modelRoot ? modelScan : null;
  const localFiles=currentScan?.files??[];
  const scanError=currentScan?.error??"";
  const scanFiles=useCallback(async()=>{
    const request=++scanSequence.current;
    setScanningModelRoot(modelRoot);
    try {
      const files=await invoke<LocalModelFile[]>("scan_model_files",{modelRoot});
      if(request===scanSequence.current)setModelScan({root:modelRoot,files,error:""});
    } catch(error) {
      if(request===scanSequence.current)setModelScan({root:modelRoot,files:[],error:String(error)});
    } finally {
      if(request===scanSequence.current)setScanningModelRoot(null);
    }
  },[modelRoot]);
  useEffect(()=>{if(tab==="Meine Modelle"&&modelRoot)void scanFiles()},[tab,modelRoot,scanFiles]);
  const normalizePath=(v:string)=>v.replace(/\\/g,"/").replace(/^\/\/\?\//,"").toLowerCase();
  const duplicateDownloadHint=(file:LocalModelFile|undefined)=>!!file?.sameDownloadFileCount&&
    <small title={file.sameDownloadFiles?.join("\n")}>{t("Weitere Dateien mit derselben gespeicherten SHA-256-Prüfsumme ({0})",[file.sameDownloadFileCount])}</small>;
  const localProjectors = localFiles.filter(file => file.role ? file.role==="projector" : isVisionProjector(file.path));
  const unusedFiles = localFiles.filter(file => (file.role ? file.role==="main" : !isAuxiliaryModelFile(file.path) && !/-(?!00001-)\d{5}-of-\d{5}\.gguf$/i.test(file.path)) &&
    !data?.profiles.some(profile => profile.path && normalizePath(profile.path) === normalizePath(file.path)));
  const supportsNgramSelection=istaPackage.models.some(model => normalizePath(selectedFile).split("/").pop()===model.path.toLowerCase());
  useEffect(()=>{
    if(!selectedFile||!modelRoot||isNativeStrata(selectedFile)||supportsNgramSelection)return;
    let active=true;
    void invoke<{required:boolean;candidates:string[]}>("inspect_local_ple",{modelRoot,modelFile:selectedFile})
      .then(plan=>{if(active)setLocalPle({root:modelRoot,file:selectedFile,...plan})})
      .catch(error=>{if(active)setLocalPle({root:modelRoot,file:selectedFile,required:false,candidates:[],error:String(error)})});
    return ()=>{active=false;};
  },[selectedFile,modelRoot,supportsNgramSelection]);
  const currentPle=localPle?.root===modelRoot && localPle.file===selectedFile ? localPle : null;
  const ngramChoices=supportsNgramSelection ? localFiles.filter(file =>
    !file.infoError && istaPackage.alternatives.some(table => file.size===table.size)).map(file=>file.path) : currentPle?.candidates??[];
  const selectedPle=(file:string)=>file===selectedFile ? ngramFile : "";
  const selectLocal=(path:string)=>{setSelectedFile(path);setProjector("");setNgramFile("")};
  const inspectStrata=async(file:string)=>{
    const ple=selectedPle(file);
    setBusy(true);setError("");setStrataPlan(null);
    try {
      const plan=await invoke<StrataPlan>("inspect_strata_model",{serverRoot:root,modelRoot,modelFile:file,...(ple&&{ple})});
      setStrataPlan({root,file,ple,plan});
    } catch(error) {setError(String(error));}
    finally {setBusy(false);}
  };
  const prepareStrata=async(file:string)=>{
    if(!await confirmAction(t("Strata bereitet die vorhandenen Modelldateien vor und kann zusätzliche Dateien herunterladen. Das Modell wird dabei nicht geladen."),t("Strata-Profil einrichten"),t("Einrichten")))return;
    setBusy(true);setError("");setNotice(t("Strata-Profil wird vorbereitet …"));
    try {
      const ple=selectedPle(file);
      const id=await invoke<string>("prepare_strata_model",{serverRoot:root,modelRoot,modelFile:file,...(file===selectedFile && projector && {projector}),...(ple&&{ple})});
      setNotice(t("Strata-Profil {0} wurde angelegt.",[id]));setSelectedFile("");setStrataPlan(null);
      await refresh();setSelected(id);
    } catch(error) {setNotice("");setError(String(error));}
    finally {setBusy(false);}
  };
  const strataImportActions=(file:string)=>{
    const plan=strataPlan?.root===root && strataPlan.file===file && strataPlan.ple===selectedPle(file) ? strataPlan.plan : null;
    return <div className="strata-import-actions">
      {plan && <>
        <p>{[plan.family,plan.model].filter(Boolean).join(" · ") || t("Modelltyp unbekannt")}</p>
        {plan.files.length>0&&<ul>{plan.files.map(path=><li key={path}>{path}</li>)}</ul>}
        {plan.issues.length>0&&<ul>{plan.issues.map(issue=><li key={issue}>{errorText(issue,language)}</li>)}</ul>}
        {!plan.canPrepare&&<p className="hint">{t("Für diese Dateien liegt noch kein Strata-Installationsplan vor.")}</p>}
      </>}
      <button className="button" disabled={busy} onClick={()=>void inspectStrata(file)}>{t("Für Strata prüfen")}</button>
      {plan?.canPrepare&&<button className="button" disabled={busy} onClick={()=>void prepareStrata(file)}>{t("Strata-Profil einrichten")}</button>}
    </div>;
  };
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
  const createLocal=async()=>{
    const model=localFiles.find(file=>file.path===selectedFile);
    const warning=model?.modelTask?"":t("Der Modelltyp ist unbekannt. Die Eignung als Chatmodell ist nicht geprüft.")+"\n\n";
    const message=data?.routerAvailable
      ? t("{0}Das Modell zur laufenden Modellliste hinzufügen?", [warning])
      : t("{0}Das Profil hinzufügen? Es ist beim nächsten Serverstart verfügbar.", [warning]);
    if(!await confirmAction(message))return;
    setBusy(true);setError("");setNotice(t("Modell wird hinzugefügt"));
    try {
      const result=await invoke<string>("add_local_model",{serverRoot:root,modelRoot,modelFile:selectedFile,projector:projector||null,ngramFile:ngramFile||null});
      setNotice(t(result));logAction(result);setSelectedFile("");await refresh();
    } catch(error) {
      setNotice("");setError(String(error));logAction(String(error));
    } finally {setBusy(false);}
  };
  const scanPendingDownloads=useCallback(async()=>{
    const request=++pendingSequence.current;
    try {
      const files=modelRoot?await invoke<PendingDownload[]>("pending_downloads",{modelRoot}):[];
      if(request===pendingSequence.current){setPendingDownloads(files);setPendingDownloadError("");}
    } catch(error) {
      if(request===pendingSequence.current){setPendingDownloads([]);setPendingDownloadError(String(error));}
    }
  },[modelRoot]);
  useEffect(()=>{
    if(tab==="Downloads")void scanPendingDownloads();
    return ()=>{pendingSequence.current++};
  },[tab,scanPendingDownloads,pendingTransfers]);
  const resumePending=async(p:PendingDownload)=>{
    if(downloadStarting||!p.resumable||!p.repo||!p.revision)return;
    setDownloadStarting(true);setError("");
    try {
      await invoke("start_download",{repo:p.repo,revision:p.revision,file:p.file,modelRoot,hfToken:hfToken.trim()||null,serverRoot:root});
      await pollDownloads();
    } catch(e) {setError(String(e));}
    finally {setDownloadStarting(false);}
  };
  const discardPending=async(expected:PendingDownload)=>{
    if(!await confirmAction(t("Downloadrest dauerhaft entfernen?\n\n{0}\n\nFertige Modelldateien bleiben erhalten.",[expected.target])))return;
    try {
      const message=await invoke<string>("discard_pending_download",{modelRoot,expected});
      setNotice(t(message));
      await Promise.all([scanPendingDownloads(),pollDownloads(),refreshStorage()]);
    } catch(error) {
      setError(String(error));
      await scanPendingDownloads();
    }
  };

  useEffect(()=>{if(!setupReady||!root||!modelRoot)return;let stopped=false;const reconcile=()=>{void invoke<string[]>("reconcile_auto_models",{serverRoot:root,modelRoot}).then(messages=>{const ready=messages.filter(m=>m.startsWith("Modell automatisch hinzugefügt:"));if(!stopped&&messages.length){setNotice(messages.join(" "));if(ready.length)void refresh()}}).catch(()=>{})};reconcile();const timer=setInterval(reconcile,30000);return()=>{stopped=true;clearInterval(timer)}},[root,modelRoot,setupReady]);
  useEffect(()=>{
    if(!setupReady)return;
    const update=()=>void invoke<{configured:boolean}>("package_registry_status")
      .then(status=>status.configured?invoke("refresh_package_registry"):undefined).catch(()=>{});
    update();
    const timer=setInterval(update,6*60*60*1000);
    return()=>clearInterval(timer);
  },[setupReady]);
  const showDetail = async (repo: string) => {
    if (catalogDetailRef.current) catalogDetailRef.current.scrollTop = 0;
    const request = ++detailRequest.current;
    setSelectedHub(repo);
    setDetailLoading(true);
    setHubError("");
    try {
      const result = await invoke<HubDetail>("hub_details", {repo, hfToken:hfToken.trim() || null});
      if (request !== detailRequest.current) return;
      setDetail(result);
      const choices = modelVariants(result.files,result.id,result.revision);
      const byFormat = choices.filter(choice => isNativeStrata(choice.path)===(hubFormat==="strata"));
      const candidates = byFormat.length ? byFormat : choices;
      const registered = result.registeredVariants ?? [];
      const registeredInitial = registered.find(v => v.layouts.some(layout => layout.runtime === (hubFormat==="strata"?"strata":"llama"))) ?? registered[0];
      const initial = registeredInitial?.main.path ?? candidates.find(v => v.recommended)?.path ?? (candidates.length === 1 ? candidates[0].path : "");
      setVariant(initial);
      setPackageProjector("");
      return result;
    } catch (error) {
      if (request === detailRequest.current) {
        setHubError(String(error));
        setDetail(null);
      }
    } finally {
      if (request === detailRequest.current) setDetailLoading(false);
    }
  };
  const startDownload=async(file:string)=>{if(!detail||downloadStarting)return;const special=fileBadges(file).filter(b=>b.tone==="warning");const type=modelType(detail.pipeline,detail.tags);const cautions=[...special.map(b=>b.detail),...(!canAutoChat(detail.pipeline)?[detail.pipeline==="image-text-to-text"?t("Vision-Modell: Bitte anschließend unter Meine Modelle die passende Vision-Zusatzdatei auswählen und das Modell manuell hinzufügen."):t("{0}: Für diesen Modelltyp wird kein Chatprofil automatisch eingerichtet.", [type.label])]:[])];if(cautions.length&&!await confirmAction(t("{0}\n\nTrotzdem herunterladen?", [cautions.join("\n\n")])))return;setDownloadStarting(true);setHubError("");try{await invoke("start_download",{repo:detail.id,revision:detail.revision,file,modelRoot,hfToken:hfToken.trim()||null,serverRoot:root});setTab("Downloads");void pollDownloads().catch(()=>{});}catch(e){setHubError(String(e))}finally{setDownloadStarting(false)}};
  const pollDownloads=useCallback(async()=>{
    const [files,packages]=await Promise.all([
      invoke<DownloadJob[]>("download_status"),invoke<PackageJob[]>("package_status"),
    ]);
    setDownloadJobs(current => current.length || files.length ? files : current);
    setPackageJobs(current => current.length || packages.length ? packages : current);
  },[]);
  useEffect(()=>{
    const poll=()=>void pollDownloads().catch(()=>{});
    poll();
    const timer=setInterval(poll,1000);
    return()=>clearInterval(timer);
  },[pollDownloads]);

  useEffect(()=>{
    if(packagePlans.length)localStorage.setItem("nmsPackagePlan",JSON.stringify(packagePlans));
    else localStorage.removeItem("nmsPackagePlan");
  },[packagePlans]);
  useEffect(()=>{
    const completed=packageJobs.filter(job=>job.status==="complete");
    const pending=packageJobs.filter(job=>job.status==="registration_pending");
    const hasCompleted=packagePlans.some(plan=>completed.some(job=>samePlan(job,plan)));
    if(!hasCompleted&&!packagePlans.some(plan=>!plan.verifiedFiles&&pending.some(job=>samePlan(job,plan))))return;
    setPackagePlans(plans=>plans.filter(plan=>!completed.some(job=>samePlan(job,plan))).map(plan=>
      !plan.verifiedFiles&&pending.some(job=>samePlan(job,plan)) ? {...plan,verifiedFiles:true} : plan));
    if(hasCompleted)void refresh();
  },[packageJobs,packagePlans]);

  const startPackage=async(plan:PackagePlan,existingOnly=false)=>{
    if(downloadStarting)return;
    setDownloadStarting(true);setHubError("");setError("");
    try {
      const {verifiedFiles,...request}=plan;
      await invoke(request.registrySequence ? "start_registered_package_download" : "start_package_download",{...request,hfToken:hfToken.trim()||null,...(existingOnly&&{existingOnly})});
      setPackagePlans(items=>[...items.filter(item=>packageTarget(item)!==packageTarget(plan)),plan]);
      setTab("Downloads");
      void pollDownloads().catch(()=>{});
    } catch(e) {setHubError(String(e));setError(String(e));}
    finally {setDownloadStarting(false);}
  };
  const cancelPackage=(id:string,cancel:boolean)=>void invoke("pause_package",{id,cancel}).then(pollDownloads).catch(e=>setError(String(e)));
  const dismissPackage=async(plan?:PackagePlan,id?:string)=>{
    if(plan&&!await confirmAction(t("Paketfortsetzung aus der Liste entfernen? Bereits heruntergeladene Dateien und Teildateien bleiben erhalten.")))return;
    try {
      if(id)await invoke("dismiss_package",{id});
      if(plan)setPackagePlans(items=>items.filter(item=>!samePlan(item,plan)));
      await pollDownloads();
    } catch(e) {setError(String(e));}
  };
  const controlDownload=(action:string,id:string)=>void invoke(action,{id}).then(pollDownloads).catch(e=>setError(String(e)));
  const downloadHistory=packageJobs.filter(job=>job.status==="complete").length
    +downloadJobs.filter(job=>!job.packageFile&&job.status==="complete").length;

  const refresh = useCallback(async () => {
    if(!root)return;
    try { const d = await invoke<Snapshot>("server_snapshot",{ serverRoot:root }); setData(d); setLast(new Date());
      const trayError=await invoke<string|null>("take_tray_error").catch(()=>null);
      if(trayError)setError(trayError); }
    catch (e) { setData(null);setError(String(e)); }
  },[root]);
  useEffect(() => {
    if (!setupReady) return;
    let pending = false;
    const poll = async () => {
      if (pending) return;
      pending = true;
      try { await refresh(); } finally { pending = false; }
    };
    void poll();
    const timer = setInterval(poll, 5000);
    return () => clearInterval(timer);
  }, [refresh, setupReady]);
  useEffect(() => { if(!setupReady||!root)return; invoke<NetworkSettings>("get_network_settings",{serverRoot:root}).then(setNetworkSettings).catch(e=>setError(String(e))); },[root,setupReady]);
  const managedGpu = !!data?.info?.gpus?.length;
  const strataControlPid = data?.profiles.find(profile=>profile.state==="loaded" && profile.runtime==="strata")?.strataControlPid ?? null;
  const showMonitoring = tab==="Monitoring";
  useEffect(() => {
    if (!setupReady || !root || !showMonitoring) return;
    let active = true;
    let pending: Promise<void> | null = null;
    async function readMonitoring() {
      const readGpu = async () => {
        const snapshot = await invoke<{adapters:GpuAdapterActivity[];strata:StrataProcessActivity|null}>(
          "gpu_adapters_activity",{serverRoot:root,strataControlPid}).catch(()=>null);
        const adapters = snapshot?.adapters ?? [];
        const legacy = !managedGpu && !adapters.length ? await invoke<GpuActivity>("gpu_activity").catch(()=>null) : null;
        return {adapters,legacy,strata:snapshot?.strata ?? null};
      };
      const [api, server, gpuSnapshot] = await Promise.all([
        invoke<ApiEvent[]>("api_activity",{serverRoot:root}).catch(()=>[]),
        monitoringLogs ? invoke<string[]>("server_activity",{serverRoot:root}).catch(()=>[]) : Promise.resolve([]),
        monitoringLive ? readGpu() : Promise.resolve(null),
      ]);
      if (active) {
        setApiEvents(api);
        setEvents(server);
        if (gpuSnapshot) {
          setGpuAdapters(gpuSnapshot.adapters);
          setGpu(gpuSnapshot.legacy);
          setStrataProcess(gpuSnapshot.strata);
        }
      }
    }
    const poll = () => {
      if (document.hidden) return Promise.resolve();
      return pending ??= readMonitoring().finally(() => { pending = null; });
    };
    refreshMonitoring.current = poll;
    void poll();
    const timer=setInterval(()=>void poll(),monitoringRequests ? 1000 : 5000);
    return ()=>{active=false;refreshMonitoring.current=null;clearInterval(timer);};
  }, [setupReady, root, showMonitoring, monitoringLive, monitoringRequests, monitoringLogs, managedGpu, strataControlPid]);
  const refreshView = async () => {
    if (refreshingView) return;
    setRefreshingView(true);
    try {
      const updates = [refresh()];
      if (tab === "Monitoring" && refreshMonitoring.current) updates.push(refreshMonitoring.current());
      if (tab === "Meine Modelle" && modelRoot) updates.push(scanFiles(), refreshStorage());
      if (tab === "Downloads") updates.push(pollDownloads(), refreshStorage());
      if (tab === "API & Zugang") updates.push(refreshKeys());
      const results = await Promise.allSettled(updates);
      const failure = results.find(result => result.status === "rejected");
      if (failure) setError(String(failure.reason));
    } finally {
      setRefreshingView(false);
    }
  };
  const searchHub = async () => { detailRequest.current++;setSelectedHub("");setDetail(null);setDetailLoading(false);setHubLoading(true);setHubError("");setSearchSuggestion("");setSearched(true);setHub([]);setHubCards(new Map());setHubNext(null);setActiveHubSearch(null);try{
    const repo = query.trim();
    if (isHubRepositoryId(repo)) {
      const result = await showDetail(repo);
      if (result) setHub([{id:result.id, sha:result.revision, pipeline_tag:result.pipeline ?? undefined, tags:result.tags ?? undefined}]);
      return;
    }
    let request:HubSearch={query,task:hubTask||null,author:hubAuthor.trim()||null,sort:hubSort,...(hubFormat==="strata" && {format:"strata" as const})};let page=await searchHubPage(request,null);const corrected=query.trim().replace(/\bgwen(?=\d|\b)/i,"qwen");if(!page.models.length&&corrected!==query.trim()){const suggestedRequest={...request,query:corrected};const suggested=await searchHubPage(suggestedRequest,null);if(suggested.models.length){page=suggested;request=suggestedRequest;setSearchSuggestion(t("Keine Treffer für „{0}“. Ergebnisse für „{1}“:", [query.trim(), corrected]))}}setHub(page.models);setHubNext(page.nextCursor);setActiveHubSearch(request)}catch(e){setHub([]);setHubError(String(e))}finally{setHubLoading(false)}};
  const loadMoreHub=async()=>{if(!activeHubSearch||!hubNext||hubLoading)return;setHubLoading(true);setHubError("");try{const page=await searchHubPage(activeHubSearch,hubNext);setHub(existing=>{const ids=new Set(existing.map(m=>m.id));return [...existing,...page.models.filter(m=>!ids.has(m.id))]});setHubNext(page.nextCursor)}catch(e){setHubError(t("Weitere Ergebnisse konnten nicht geladen werden: {0}", [errorText(e)]))}finally{setHubLoading(false)}};
  const removeSelectedModel=async(id:string)=>{
    setError("");setNotice("");setBusy(true);
    try{
      const plan=await invoke<RemovalPlan>("prepare_model_removal",{serverRoot:root,modelRoot,id});
      const profileOnly=plan.files.length===0;
      const retained=[...(plan.retainedFiles??[]),...(plan.retainedFolders??[])];
      const details=profileOnly
        ? t("Die Modelldatei fehlt ({0}). Nur der Profileintrag {1} wird entfernt.",[plan.modelPath,plan.profiles.join(", ")])
        : t("Modell dauerhaft von der Festplatte löschen?\n\nDateien:\n{0}\n\nDiese Serverprofile werden ebenfalls entfernt:\n{1}\n\nGeladene Profile dieser Datei werden vorher entladen. Laufende Anfragen an diese Profile müssen zuerst abgeschlossen sein. Dieser Vorgang lässt sich nicht rückgängig machen.",[plan.files.join("\n"),plan.profiles.join(", ")])
          +(retained.length?t("\n\nDiese Zusatzdateien und Ordner bleiben erhalten:\n{0}",[retained.join("\n")]):"")
          +(plan.missingFiles?.length?t("\n\nDiese Modellteile fehlen bereits:\n{0}",[plan.missingFiles.join("\n")]):"");
      if(!await confirmAction(details,t(profileOnly?"Verwaistes Profil entfernen?":"Modell endgültig löschen?"),t(profileOnly?"Profil entfernen":"Modell löschen")))return;
      setNotice(profileOnly?t("Profil wird entfernt …"):t("Modell und zugehörige Profile werden entfernt …"));
      const message=await invoke<string>("remove_model",{serverRoot:root,modelRoot,id,expected:plan});
      setNotice(t(message));logAction(message);setSelected("");setLocalMeta(null);
      await Promise.all([refresh(),scanFiles(),refreshStorage()]);
    }catch(error){setNotice("");setError(String(error));logAction(String(error));}
    finally{setBusy(false);}
  };
  const profiles = data?.profiles ?? [];
  const loaded=profiles.find(p=>p.state==="loaded"||p.state==="sleeping");
  const activeGpus = data?.info?.gpus ?? [];
  const modelWorking = profiles.some(p => p.slotBusy === true);
  const canPollModelActivity = !!data?.routerAvailable && data.info?.capabilities?.schemaVersion === 1;
  const [liveModelActivity, setLiveModelActivity] = useState<ModelActivity | null>(null);
  const [modelOperation,setModelOperation]=useState<ModelPhase|null>(null);
  const [showTokenCounts,setShowTokenCounts]=useState(false);
  const includeTokenRate = tab === "Übersicht" || monitoringLive || monitoringRequests;
  useEffect(() => {
    setLiveModelActivity(null);
    if (!canPollModelActivity) return;
    let active = true;
    let pending = false;
    const poll = async () => {
      if (pending || document.hidden) return;
      pending = true;
      try {
        const activity = await invoke<ModelActivity | null>("local_model_activity", {serverRoot:root,includeTokenRate});
        if (active) setLiveModelActivity(previous => sameModelActivity(previous, activity) ? previous : activity);
      } catch {
        if (active) setLiveModelActivity(null);
      } finally {
        pending = false;
      }
    };
    void poll();
    const timer = setInterval(poll, includeTokenRate ? 500 : 1000);
    return () => {active = false; clearInterval(timer)};
  }, [canPollModelActivity, includeTokenRate, root]);
  const liveModelPhase = liveModelActivity?.phase;
  const lastModelPhase = useRef<ModelPhase | undefined>(undefined);
  useEffect(() => {
    if (lastModelPhase.current && !liveModelPhase && canPollModelActivity && includeTokenRate) void refresh();
    lastModelPhase.current = liveModelPhase;
  }, [liveModelPhase, canPollModelActivity, includeTokenRate, refresh]);
  const modelPhase = liveModelPhase ??
    (profiles.some(profile=>profile.state==="unloading") ? "unloading" :
      profiles.some(profile=>profile.state==="loading") ? "loading" : modelOperation);
  const sidebarTone = serverOperation || data?.portConflict ? "warning" : data?.routerAvailable ? "online" : "offline";
  const modelActive = sidebarTone === "online" && ((canPollModelActivity ? liveModelActivity?.working : null) ?? modelWorking);
  const samples = modelActive ? liveModelActivity?.rates ?? [] : [];
  const rate = samples.reduce((sum,sample)=>sum+(sample.tokensPerSecond??0),0);
  const tokenSamples = samples.filter(sample=>sample.inputTokens!=null && sample.outputTokens!=null);
  const alternateActivity = tab === "Übersicht" && !modelPhase && rate > 0 && tokenSamples.length > 0;
  useEffect(()=>{
    setShowTokenCounts(false);
    if (!alternateActivity) return;
    const timer=setInterval(()=>setShowTokenCounts(show=>!show),2200);
    return ()=>clearInterval(timer);
  },[alternateActivity]);
  const modelReady = profiles.some(p => p.state === "loaded" && p.slotBusy === false);
  const legacyGpu = useMemo(() => gpu ? {
    percent: gpu.gpuPercent, dedicatedTotalBytes: gpu.vramTotalMiB * 1024 ** 2,
    dedicatedUsedBytes: gpu.vramUsedMiB * 1024 ** 2, sharedUsedBytes: null,
  } : undefined, [gpu]);
  const current=data?.profiles.find(p=>p.id===selected) ?? loaded ?? data?.profiles[0];
  const currentPromptCache=promptCache?.profiles.find(profile=>profile.id===current?.id.toLowerCase());
  const [profileSettings,setProfileSettings]=useState<{id:string;original:ProfileSettings;draft:ProfileSettings}|null>(null);const [profileError,setProfileError]=useState("");
  const [draftProgress,setDraftProgress]=useState<DraftPackProgress|null>(null);
  const openProfileSettings=async(id:string)=>{setError("");setProfileError("");setProfileSettings(null);setBusy(true);try{const settings=await invoke<ProfileSettings>("get_profile_settings",{serverRoot:root,id});setProfileSettings({id,original:settings,draft:{...settings}})}catch(e){setError(String(e))}finally{setBusy(false)}};
  const saveProfileSettings=async()=>{if(!profileSettings||!current||current.id!==profileSettings.id)return;const {id,original,draft}=profileSettings;const gpu=draft.gpuLayers.trim().toLowerCase();const context=draft.strata ? draft.strata.context ?? 0 : draft.context;if(!Number.isInteger(context)||(context!==0&&(context<512||context>1048576))){setProfileError(t("Kontextgröße: 0 (Standard) oder 512 bis 1048576 Token."));return}if(!/^(auto|all|\d{1,3})$/.test(gpu)){setProfileError(t("GPU-Schichten: 0 bis 999, auto oder all verwenden."));return}if(draft.temperature!==null&&(!Number.isFinite(draft.temperature)||draft.temperature<0||draft.temperature>5)){setProfileError(t("Temperatur muss zwischen 0 und 5 liegen."));return}if(draft.maxTokens!==null&&(!Number.isInteger(draft.maxTokens)||draft.maxTokens< -1||draft.maxTokens>1048576)){setProfileError(t("Antwortlimit muss zwischen -1 und 1048576 liegen."));return}
    if (draft.fitTargetMib != null && (!Number.isInteger(draft.fitTargetMib) || draft.fitTargetMib < 0 || draft.fitTargetMib > 1048576)) {
      setProfileError(t("Die VRAM-Reserve muss zwischen 0 und 1024 GiB liegen.")); return;
    }
    if (draft.ramBudgetMib != null && (!Number.isInteger(draft.ramBudgetMib) || draft.ramBudgetMib < 128 || draft.ramBudgetMib > 1048576)) {
      setProfileError(t("Das RAM-Budget muss zwischen 0,125 und 1024 GiB liegen.")); return;
    }
    if ([draft.promptCacheMib,draft.promptCacheDiskMib].some((size,index)=>size != null &&
        (!Number.isInteger(size)||size<(index===0?-1:1)||size>2147483647))) {
      setProfileError(t("Die Cache-Größe ist ungültig.")); return;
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
    const settings={...draft,gpuLayers:gpu};if(JSON.stringify(settings)===JSON.stringify(original)){setProfileSettings(null);return}const match=/(?:^|[-_])(\d+)k(?:$|[-_])/i.exec(id);const mismatch=match&&context!==Number(match[1])*1024?t("\n\nAchtung: Die API-ID enthält eine andere Kontextgröße und bleibt unverändert."):"";if(!await confirmAction(t(data?.apiAvailable?"Einstellungen für {0} speichern? Das betroffene Profil wird bei Bedarf entladen.{1}":"Einstellungen für {0} speichern? Sie gelten ab dem nächsten Serverstart.{1}", [id, mismatch])))return;setBusy(true);setProfileError("");
    try {
      if (settings.strata?.server?.drafting==="dflash2") {
        setDraftProgress({stage:"checking"});
        const onProgress = new Channel<DraftPackProgress>();
        onProgress.onmessage = setDraftProgress;
        await invoke("prepare_strata_dflash2",{serverRoot:root,runConfig:settings.strata.runConfig,onProgress});
        setDraftProgress(null);
      }
      setNotice(t("Modelleinstellungen werden gespeichert …"));
      const message=await invoke<string>("set_profile_settings",{serverRoot:root,modelRoot,id,expected:original,settings});
      setNotice(t(message));logAction(message);setProfileSettings(null);await refresh();
    } catch (error) {
      setNotice("");setProfileError(String(error));
    } finally {setBusy(false);setDraftProgress(null);}
  };
  const [localMeta,setLocalMeta]=useState<{path:string;data:LocalMetadata|null}|null>(null);
  const metaCache=useRef(new Map<string,LocalMetadata>());
  const localMetaPending = !!current?.path && localMeta?.path !== current.path;
  useEffect(() => {
    if (tab !== "Meine Modelle" || !current?.path) return;
    const path = current.path;
    const native = isNativeStrata(path);
    if (native && (!root || !modelRoot)) return;
    const cacheKey = native ? `${root}|${modelRoot}|${path}` : path;
    const cached = metaCache.current.get(cacheKey);
    if (cached) { setLocalMeta({path,data:cached}); return; }
    let active = true;
    const metadata = native
      ? invoke<LocalMetadata>("strata_model_metadata",{serverRoot:root,modelRoot,modelFile:path})
      : invoke<LocalMetadata>("model_metadata",{modelFile:path});
    void metadata.then(data => {
      if (!active) return;
      if (!native || data.strata) metaCache.current.set(cacheKey,data);
      setLocalMeta({path,data});
    }).catch(() => {
      if (active) setLocalMeta({path,data:null});
    });
    return () => {active = false;};
  }, [tab,current?.path,root,modelRoot]);
  const local=localMeta && localMeta.path===current?.path?localMeta.data:null;const g=local?.gguf;const architecture=typeof g?.["general.architecture"]==="string"?g["general.architecture"]:null;const localContext=architecture?g?.[`${architecture}.context_length`]:null;const quantName=current?.path?.split(/[\\/]/).pop()?.match(/(?:UD-)?(?:IQ[0-9]+_[A-Za-z0-9_]+|Q[0-9]+_[A-Za-z0-9_]+)/i)?.[0];
  const [strataFeatures,setStrataFeatures] = useState<{root:string; id:string; vision:boolean; mtp:boolean; loop:boolean}>();
  useEffect(()=>{
    if(tab!=="Meine Modelle" || !root || current?.runtime!=="strata" || profileSettings) return;
    const id=current.id;
    let active=true;
    void invoke<{vision:boolean;mtp:boolean;loop:boolean}>("prepared_strata_features",{serverRoot:root,id})
      .then(features=>{if(active)setStrataFeatures({...features,root,id});},()=>{if(active)setStrataFeatures(undefined);});
    return ()=>{active=false;};
  },[tab,root,current?.id,current?.runtime,profileSettings]);
  const currentStrataFeatures = strataFeatures?.root===root && strataFeatures?.id===current?.id ? strataFeatures : undefined;
  const ggufName = [g?.["general.name"], g?.["general.basename"]].find(value =>
    typeof value === "string" && value.trim() && !isGgufSourceLabel(value));
  const modelFileName = current?.path?.split(/[\\/]/).pop();
  const localSource = local?.source;
  const localRepo = localSource?.repo;
  const localRevision = localSource?.revision;
  const localCardKey = localRepo && localRevision ? hubCardKey({id:localRepo,sha:localRevision}) : null;
  const matchesCatalog = !!localRepo && detail?.id===localRepo && detail.revision===localRevision;
  const localCard = matchesCatalog ? detailCard : localCardKey ? hubCards.get(localCardKey) : undefined;
  useEffect(()=>{
    if(tab!=="Meine Modelle"||!localRepo||!localRevision||!localCardKey||localCard)return;
    let active=true;
    void invoke<(HubCard|null)[]>("hub_capability_cards",{models:[{repo:localRepo,revision:localRevision}]})
      .catch(()=>[]).then(cards=>{
        if(!active)return;
        setHubCards(previous=>new Map(previous).set(localCardKey,catalogCardEvidence(cards[0])));
      });
    return()=>{active=false;};
  },[tab,localRepo,localRevision,localCardKey,localCard]);
  const localType = localSource && catalogModelType(localSource.pipeline, localSource.tags, localCard?.baseModel);
  const ggufVendor = g?.["general.organization"] ?? g?.["general.base_model.0.organization"];
  const experts = architecture ? g?.[`${architecture}.expert_count`] : undefined;
  const activeExperts = architecture ? g?.[`${architecture}.expert_used_count`] : undefined;
  const saveGpuConfiguration=async(settings:GpuSettings,modeSwitch=false)=>{
    if(gpuSettingsBusy||busy||runtimeInstalling||nmsInstalling)return;
    if(!modeSwitch && data?.routerAvailable && !await confirmAction(
      t("Die API ist während des Serverneustarts kurz nicht erreichbar."),
      t("GPU-Auswahl übernehmen"),t("Übernehmen")))return;
    setGpuSettingsBusy(true);
    setError("");
    try {
      const result=await invoke<GpuConfiguration>("set_gpu_configuration",{serverRoot:root,settings});
      gpuRequest.current++;
      setGpuConfiguration(result);
      setNotice(t(modeSwitch?"GPU-Betriebsmodus übernommen.":"GPU-Auswahl übernommen."));
      await refresh();
    } catch(error){setError(String(error));}
    finally{setGpuSettingsBusy(false);}
  };
  const run = async (command: "server_action" | "model_action", action: string, target?: Profile, verifyReasoning = false) => {
    if (busy || gpuSettingsBusy) return;
    const profile = target ?? current;
    if (action === "stop" && !await confirmAction(t("Laufende Anfragen werden beendet."),t("Server wirklich stoppen?"),t("Server stoppen"))) return;
    if (action === "restart" && !await confirmAction(t("Laufende Anfragen werden beendet."),t("Server wirklich neu starten?"),t("Neustart"))) return;
    if (command === "model_action" && (!profile || !await confirmAction(t("{0}: {1}. Diese Aktion kann laufende Anfragen beeinflussen. Fortfahren?", [label(profile.state), profile.id])))) return;
    setBusy(true);
    if(command==="server_action")setServerOperation(action==="restart"?"restart":action==="start"?"start":"stop");
    else setModelOperation(action==="unload"?"unloading":"loading");
    setError(""); setNotice("");
    try { const message=await invoke<string>(command,{ serverRoot:root, action, ...(profile ? {model:profile.id,...(verifyReasoning ? {verifyReasoning:true} : {})}: {}) }); setNotice(t(message)); logAction(message); await refresh(); }
    catch(e){setError(String(e));logAction(String(e));} finally {setBusy(false);if(command==="server_action")setServerOperation(null);else setModelOperation(null);}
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
    : serverOperation === "restart" ? t("Startet neu …")
    : data?.routerAvailable ? t("Läuft") : data ? t("Gestoppt") : t("Status unbekannt");
  const throughput = rate > 0 ? t("{0} Tok/s", [rate.toLocaleString(getAppLanguage(), {maximumFractionDigits:1})]) : "";
  const usage = tokenSamples.length ? t("Eingabe {0} · Ausgabe {1}", [
    number(tokenSamples.reduce((sum,sample)=>sum+sample.inputTokens!,0)),
    number(tokenSamples.reduce((sum,sample)=>sum+sample.outputTokens!,0)),
  ]) : "";
  const idleActivityStatus = runtimeMissing ? t("Laufzeit fehlt") : serverOperation ? sidebarStatus :
    !data?.routerAvailable ? t("Server aus") : modelPhase === "loading" ? t("Modell wird geladen") :
    modelPhase === "unloading" ? t("Modell wird entladen") :
    modelReady ? t("Bereit") : loaded?.state === "sleeping" ? t("Ruhezustand") :
    loaded ? t("Status unbekannt") : t("Kein Modell geladen");
  const activePhase = !runtimeMissing && !serverOperation && !modelPhase && modelActive;
  const activityStatus = activePhase ? (showTokenCounts && usage ? usage : throughput || usage || t("Aktiv")) : idleActivityStatus;
  const monitorIdle = !runtimeMissing && !serverOperation && !modelPhase && data?.routerAvailable &&
    loaded?.state === "loaded" && liveModelActivity?.working === false ? t("Bereit") : idleActivityStatus;
  const monitorStatus = activePhase ? t(rate > 0 || samples.some(sample=>sample.phase === "decode") ? "Generiert"
    : samples.some(sample=>sample.phase === "prefill" || (sample.promptTokensPerSecond ?? 0) > 0) ? "Prompt wird verarbeitet"
    : "Anfrage läuft") : monitorIdle;
  const sidebarLampLabel = t(modelActive ? "Modell arbeitet" : "Keine Modellaktivität");
  const renderDownloadRows=(history:boolean)=><>
      {[
        ...packageJobs.filter(job=>(job.status==="complete")===history).map(job=>({job,plan:packagePlans.find(plan=>samePlan(job,plan))})),
        ...(history?[]:packagePlans.filter(plan=>!packageJobs.some(job=>samePlan(job,plan))).map(plan=>({job:undefined,plan}))),
      ].map(({job,plan})=>{
        const item=job??plan!;
        const transfer=job?.transferId?downloadJobs.find(file=>file.id===job.transferId):undefined;
        const status=job?.status;
        const verificationTotal=status==="verifying" ? job?.verificationTotal : undefined;
        const active=!!status&&activeTransfer(status);
        const setupPending=status==="registration_pending" || !status&&plan?.verifiedFiles;
        const resumable=plan&&(!status||["paused","cancelled","error","registration_pending"].includes(status));
        return <div key={job?.id??packageTarget(item)} className="access-card package-progress">
          <div className="eyebrow">{t("MODELLPAKET")}</div><h2>{item.repo}</h2><p>{item.modelFile}</p>
          {job&&<>
            <p>{active ? <BadgeProgress label={downloadLabel(job.status)}/> : downloadLabel(job.status)}{job.total > 0 && <> · {job.completed} / {job.total}{" "}{t("Dateien")}</>}</p>
            {job.currentFile&&<p>{t("Aktuelle Datei:")}{" "}{job.currentFile}</p>}
            <p>{errorText(job.message,language)}</p>
            {transfer&&<><progress max={transfer.total||1} value={transfer.downloaded}/><p>{downloadProgress(transfer)}</p></>}
            {!!verificationTotal&&<><progress aria-label={downloadLabel(job.status)} max={verificationTotal} value={job.verificationRead??0}/><p>{gb(job.verificationRead??0)} / {gb(verificationTotal)}{job.verificationBytesPerSecond != null && <> · {t("Prüftempo {0}", [transferSpeed(job.verificationBytesPerSecond)])}</>}</p></>}
            {["preparing","downloading","verifying"].includes(job.status)&&<div className="buttons">
              <button className="button" onClick={()=>cancelPackage(job.id,false)}>{t("Paket pausieren")}</button>
              <button className="button" onClick={()=>cancelPackage(job.id,true)}>{t("Paket abbrechen")}</button>
            </div>}
          </>}
          {resumable&&<>
            <p>{t(setupPending?"Für die Einrichtung werden die lokalen Paketdateien erneut geprüft.":"Das Paket kann fortgesetzt werden. Bereits vorhandene Dateien werden erneut anhand ihrer Prüfsumme geprüft.")}</p>
            <div className="buttons">
              <button className="button" disabled={downloadStarting||downloadSlotsFull} onClick={()=>void startPackage(plan,!!setupPending)}>{t(setupPending?"Einrichtung erneut versuchen":"Paket fortsetzen")}</button>
              {(setupPending||!status)&&plan.strataProfile&&!plan.registrySequence&&!isNativeStrata(plan.modelFile)&&<button className="button" disabled={downloadStarting||downloadSlotsFull}
                onClick={()=>void startPackage({...plan,strataProfile:false},true)}>{t("Mit llama.cpp einrichten")}</button>}
              <button className="button" onClick={()=>void dismissPackage(plan,job?.id)}>{t("Aus Liste entfernen")}</button>
            </div>
          </>}
          {job&&!active&&!resumable&&<button className="button" onClick={()=>void dismissPackage(undefined,job.id)}>{t("Aus Liste entfernen")}</button>}
        </div>;
      })}
      {downloadJobs.filter(job=>!job.packageFile&&(job.status==="complete")===history).map(job=>{
        const pending=pendingDownloads.find(item=>sameFile(item,job));
        return <div key={job.id} className="access-card">
          <b>{job.file}</b><p>{job.repo} · {downloadLabel(job.status)} · {downloadProgress(job)}</p>
          <progress max={job.total||1} value={job.downloaded}/><p>{job.message?errorText(job.message,language):" "}</p><p className="path">{job.target}</p>
          {job.status==="downloading"&&<div className="buttons">
            <button className="button" onClick={()=>controlDownload("pause_download",job.id)}>{t("Pausieren")}</button>
            <button className="button" onClick={()=>controlDownload("cancel_download",job.id)}>{t("Abbrechen")}</button>
          </div>}
          {!activeTransfer(job.status)&&<div className="buttons">
            {pending?.resumable&&<button className="button" disabled={downloadStarting||downloadSlotsFull} onClick={()=>void resumePending(pending)}>{t("Fortsetzen")}</button>}
            {pending&&<button className="button" disabled={downloadStarting||activeDownloads>0} onClick={()=>void discardPending(pending)}>{t("Downloadrest verwerfen")}</button>}
            <button className="button" onClick={()=>controlDownload("dismiss_download",job.id)}>{t("Aus Liste entfernen")}</button>
          </div>}
        </div>;
      })}
  </>;

  return <main className="shell"><aside className="sidebar"><div className="brand"><svg className="brand-logo" viewBox="0 0 512 512" aria-hidden="true" onContextMenu={e=>e.preventDefault()} onDragStart={e=>e.preventDefault()}><rect x="16" y="16" width="480" height="480" rx="112" fill="#1b1b1b"/><path d="M94 134h64l112 151V134h59v244h-60L153 222v156H94z" fill="#f68a17"/><rect x="347" y="157" width="84" height="78" rx="15" fill="#f68a17"/><rect x="347" y="248" width="84" height="78" rx="15" fill="#f68a17"/><circle cx="370" cy="196" r="7" fill="#1b1b1b"/><circle cx="370" cy="287" r="7" fill="#1b1b1b"/><path d="M388 196h23M388 287h23" stroke="#1b1b1b" strokeWidth="9" strokeLinecap="round"/></svg><div><b>Nemory</b><small>Model Server</small></div></div><div className="nav-label">Dashboard</div><nav>{tabs.map(({name,icon:Icon})=><button key={name} className={tab===name?"nav active":"nav"} onClick={()=>{setGuideSection(null);if(name==="Monitoring"){setMonitorView("live");setMonitorRequest("");}setTab(name)}}><Icon size={18}/>{t(name)}</button>)}</nav><div className="side-bottom"><div><b>{t("Lokaler Server")}</b><small className={"side-state "+sidebarTone} role="status"><i className="side-dot" aria-hidden="true"/><i className={modelActive ? "side-lamp working" : "side-lamp"} role="img" aria-label={sidebarLampLabel} title={sidebarLampLabel}/>{sidebarStatus}</small></div></div></aside>
    <section className={`content ${tab==="Modellkatalog"||tab==="Meine Modelle"?"model-workspace":""}`}>{confirmation&&<ConfirmDialog {...confirmation} onAnswer={answerConfirmation}/>}
    {tab==="API & Zugang" && editedApiKey && <ApiKeySettingsDialog key={editedApiKey.id}
      name={editedApiKey.name} profileManagement={editedApiKey.profileManagement??false}
      advancedProfileManagement={editedApiKey.advancedProfileManagement??false}
      onClose={()=>setEditedApiKey(null)} onSave={(allowed,advanced)=>saveKeyPermissions(editedApiKey,allowed,advanced)}/>}
    <button type="button" className="icon-button global-refresh" title={t(refreshingView ? "Wird aktualisiert …" : "Ansicht aktualisieren")}
      aria-label={t("Ansicht aktualisieren")} aria-busy={refreshingView} disabled={refreshingView} onClick={()=>void refreshView()}>
      <RefreshCw size={16} aria-hidden="true"/>
    </button><div className={`page ${tab==="Modellkatalog"?"catalog-page":tab==="Meine Modelle"?"models-page":tab==="Übersicht"?"overview-page":""}`}>
    <div className="status-overlays" aria-label={t("Meldungen")}>
      {error && <StatusToast key={"error:" + error} tone="error" message={t("Verbindung oder Aktion fehlgeschlagen: ") + errorText(error,language)} onDismiss={() => setError("")} />}
      {notice && <StatusToast key={"notice:" + notice} tone="success" message={notice} hold={busy || settingsBusy || downloadStarting || certExportBusy} onDismiss={() => setNotice("")} />}
      {data?.portConflict && <StatusToast key={"port:" + data.portConflict} tone="warning" message={errorText(data.portConflict,language) + t(" Bitte den Port freigeben oder eine andere Servereinrichtung auswählen.")} />}
      {tab === "Einstellungen" && startupError && <StatusToast key={"startup:" + startupError} tone="error" message={errorText(startupError,language)} />}
      <UpdateNotices appVersion={availableUpdateVersion} runtime={runtimeUpdate} strata={strataStatus?.offer??null} appReminder={appReminder} runtimeReminder={runtimeReminder} strataReminder={strataReminder} />
      {tab === "Einstellungen" && nmsUpdateError && <StatusToast key={"app-update:" + nmsUpdateError} tone="error" message={errorText(nmsUpdateError,language)} onDismiss={() => setNmsUpdateError("")} />}
      {tab === "Einstellungen" && runtimeUpdateError && <StatusToast key={"runtime-update:" + runtimeUpdateError} tone="error" message={errorText(runtimeUpdateError,language)} onDismiss={() => setRuntimeUpdateError("")} />}
      {tab === "Modellkatalog" && hubError && <StatusToast key={"hub:" + hubError} tone="error" message={errorText(hubError,language)} onDismiss={() => setHubError("")} />}
      {tab === "Modellkatalog" && searchSuggestion && <StatusToast key={"suggestion:" + searchSuggestion} tone="warning" message={searchSuggestion} onDismiss={() => setSearchSuggestion("")} />}
    </div>
    {tab==="Handbuch" && <><div className="eyebrow">{t("HILFE")}</div><h1>{t("Handbuch")}</h1><p>{t("Einrichtung, Bedienung, Updates und HTTPS-Zertifikat – offline in der App.")}</p><Suspense fallback={null}><OfflineGuide language={language} section={guideSection} /></Suspense></>}
    {tab==="Übersicht" && <><div className="heading"><div><div className="eyebrow">{t("ÜBERSICHT")}</div><h1>{t("Serverübersicht")}</h1><p>{t("Deinen lokalen Modellserver verwalten und überwachen.")}</p></div><div className="pills"><span className="pill"><i className={data?.routerAvailable?"dot on":"dot"}/>{data?.portConflict ? <span title={errorText(data.portConflict,language)}>{t("Port belegt")}</span> : data?.routerAvailable?t("Server bereit"):t("Server nicht erreichbar")}</span><span className="pill">HTTP :{networkSettings?.httpPort ?? 11111} {data?.http?"✓":"–"}</span><span className="pill"><LockKeyhole size={14}/> HTTPS :{networkSettings?.httpsPort ?? 11112} {data?.https?"✓":"–"}</span></div></div>
      <div className="overview-actions">
        {runtimeMissing ? <button className="primary" disabled={busy || runtimeUpdateBusy || runtimeInstalling!==null || nmsInstalling} onClick={()=>{setTab("Einstellungen");if(!activeGpuWorkers.length)void installRuntimeUpdate("llama")}}><Download size={16}/>{t("Laufzeit installieren")}</button> : <div className="overview-server-actions">
          <button disabled={busy || !data || !!data.portConflict} className="primary" aria-busy={serverOperation==="start"||serverOperation==="stop"} onClick={()=>void run("server_action",data?.routerAvailable?"stop":"start")}>
            {serverOperation==="start"||serverOperation==="stop"?<span className="button-spinner" aria-hidden="true"/>:data?.routerAvailable?<Square size={16}/>:<Play size={16}/>}
            <span className="overview-action-label">
              <span aria-hidden="true">{t("Server startet …")}</span>
              <span aria-live="polite">{serverOperation==="start"?t("Server startet …"):serverOperation==="stop"?t("Server stoppt …"):data?.routerAvailable?t("Server stoppen"):t("Server starten")}</span>
            </span>
          </button>
          <button disabled={busy || !data?.routerAvailable || !!data.portConflict} className="button" aria-busy={serverOperation==="restart"} onClick={()=>void run("server_action","restart")}>
            {serverOperation==="restart"?<span className="button-spinner" aria-hidden="true"/>:<RefreshCw size={16}/>}
            <span className="overview-action-label">
              <span aria-hidden="true">{t("Startet neu …")}</span>
              <span aria-live="polite">{serverOperation==="restart"?t("Startet neu …"):t("Neustart")}</span>
            </span>
          </button>
        </div>}
        <div className="activity-indicator">
          <span className={`activity-orb ${!data?.routerAvailable?"offline":modelActive?"working active":modelPhase?"working":"idle"}`} aria-hidden="true"><i/></span>
          <div className="activity-indicator-copy">
            <b>{t("Modellaktivität")}</b>
            <small className="activity-status-line" title={activityStatus}>{activityStatus}</small>
          </div>
        </div>
      </div>
      {gpuConfiguration && <GpuModePicker configuration={gpuConfiguration} active={activeGpuMode} busy={gpuSettingsBusy||busy||!!runtimeInstalling||nmsInstalling}
        onMode={mode=>void saveGpuConfiguration({...gpuConfiguration.settings,mode},true)}/>}
      <div className="divider overview-header-divider"/>
      <div className="section-title overview-gpu-heading"><h2>{t("Aktuelles Modell")}</h2><div className="overview-model-links">
        <button className="text-button" onClick={()=>{setMonitorView("live");setTab("Monitoring")}}>{t("Modellspeicher")} <ChevronRight size={15}/></button>
        <button className="text-button" onClick={()=>setTab("Meine Modelle")}>{t("Alle Modelle")} <ChevronRight size={15}/></button>
      </div></div>
      <div className="gpu-dashboard-stack">
        {activeGpus.length ? <>
          <GpuOverview key={root+activeGpuMode} gpus={activeGpus} profiles={profiles} adapters={[]} showMetrics={false} busy={busy||gpuSettingsBusy} status={label} shared={activeGpuMode==="shared"}
            onAction={(id,action)=>void run("model_action",action,profiles.find(profile=>profile.id===id))}/>
        </> : <div className="access-card gpu-model-slot">
          {loaded && <p>{profileDisplayLabel(loaded)} · {profileRuntimeName(loaded.runtime)} · {label(loaded.state)}{loaded.loadedContext != null &&
            <> · {t("Aktiver Kontext:")} {contextTokenCount(loaded.loadedContext)}</>}</p>}
          <div className="model-controls"><select value={current?.id ?? ""} onChange={e=>setSelected(e.target.value)} disabled={!data?.profiles.length}>{!data?.profiles.length && <option>{t("Keine Profile verfügbar")}</option>}{data?.profiles.map(p=><option key={p.id} value={p.id} title={p.id}>{profileDisplayLabel(p)} · {profileRuntimeName(p.runtime)}</option>)}</select><button className="button" disabled={busy||!current||current.state==="loaded"||current.modelFileIssues?.some(issue=>issue.blocking)} onClick={()=>void run("model_action","load")}><Play size={15}/>{" "}{t("Laden")}</button><button className="button" disabled={busy||!current||!(["loaded","sleeping"].includes(current.state))} onClick={()=>void run("model_action","unload")}><Square size={15}/>{" "}{t("Entladen")}</button><span className="status"><i className={current?.state==="loaded"?"dot on":"dot"}/>{current?label(current.state):t("Unbekannt")}</span></div>
        </div>}
      </div>
      <div className="divider"/><div className="section-title"><div><h2 id="server-status-heading">{t("Serverstatus")}</h2><p>{t("Zuletzt aktualisiert:")}{" "}{last?.toLocaleTimeString(getAppLanguage()) ?? t("noch nicht verfügbar")}</p></div></div><section className="info-card" aria-labelledby="server-status-heading">
        {activeGpus.length ? <>
          <span>{t("Serverbetrieb")}</span><b>{t(gpuModeNames[activeGpuMode])}</b>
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
    {tab==="Meine Modelle" && <><div className="eyebrow">{t("BIBLIOTHEK")}</div><div className="library-heading"><div><h1>{t("Meine Modelle")}</h1><p>{t(data?.apiAvailable?"Profile und zugehörige GGUF-Dateien vom verbundenen Server.":"Gespeicherte Profile und lokale GGUF-Dateien.")}</p></div>
      {promptCache && <div className="library-cache-actions">
        <small>{t("Gespeicherte Caches: {0} von {1}", [cacheSize(promptCache.totalBytes/1024**2),cacheSize(promptCache.limitMiB)])}</small>
        <button className="button" disabled={cacheBusy||!promptCache.totalBytes} onClick={()=>void clearPromptCache()}>{t("Alle Caches löschen")}</button>
      </div>}
    </div><div className="profile-layout"><div className="profiles" tabIndex={0} role="region" aria-label={t("Meine Modelle – scrollbar")}>{data?.profiles.map(p=><button key={p.id} className={`profile ${current?.id===p.id?"chosen":""}`} onClick={()=>{setSelected(p.id);if(libraryDetailRef.current)libraryDetailRef.current.scrollTop=0}}><div className="model-icon"><Boxes size={18}/></div><div><b title={p.id}>{profileDisplayLabel(p)}</b><small>{profileRuntimeName(p.runtime)} · {gb(p.size)} · {label(p.state)}</small></div><ChevronRight size={16}/></button>) ?? <div className="empty">{t("Keine Verbindung zum Server.")}</div>}</div><div className="library-detail" ref={libraryDetailRef} tabIndex={0} role="region" aria-label={t("Meine Modelldetails – scrollbar")}>{current && <div className="detail"><div className="eyebrow">{t("PROFILDETAILS")}</div><div className="model-detail-heading"><h2>{profileDisplayLabel(current)}</h2><button className="icon-button model-gear" title={t("Modelleinstellungen")} aria-label={t("Einstellungen für {0}", [current.id])} disabled={busy} onClick={()=>void openProfileSettings(current.id)}><Settings size={18}/></button></div><span className="pill"><i className={current.state==="loaded"?"dot on":"dot"}/>{current.fileMissing?t("Modelldatei fehlt"):current.gpuAssignmentMissing?t("GPU neu zuordnen"):label(current.state)}</span>{duplicateDownloadHint(localFiles.find(file=>current.path&&pathKey(file.path)===pathKey(current.path)))}{!!current.modelFileIssues?.length&&<div className="hint"><b>{t("Fehlende oder ungültige Paketdateien")}</b><ul>{current.modelFileIssues.map((issue,index)=><li key={issue.path+":"+index}>{fileRoleLabel(issue.role)} · {issue.path}</li>)}</ul></div>}{profileSettings?.id===current.id && <ModelSettingsDialog serverRoot={root} offline={!data?.apiAvailable} reasoningCapability={current.confirmedCapabilities?.reasoning} cachePath={currentPromptCache?.path} gpuChoices={activeGpuMode==="separate"?activeGpuWorkers:undefined} sharedGpuChoices={activeGpuMode==="shared"?activeGpuWorkers:undefined} id={profileSettings.id} original={profileSettings.original} draft={profileSettings.draft} busy={busy} error={errorText(profileError,language)} draftProgress={draftProgress} projectors={localProjectors.map(f=>f.path)} modelContext={typeof localContext==="number"?localContext:current.modelContext} loadedContext={current.loadedContext} moe={local?.gguf && architecture ? Number(experts)>0 : undefined} visionLikely={current.reported?.vision===true||local?.source?.pipeline==="image-text-to-text"} onChange={draft=>{setProfileError("");setProfileSettings({...profileSettings,draft})}} onSave={()=>void saveProfileSettings()} onClose={()=>{if(!busy){setProfileSettings(null);setProfileError("")}}}/>}<div className="facts"><span>{t(current.path&&isNativeStrata(current.path)?"Modellname (Strata)":ggufName?"Modellname (GGUF)":"Modellname (Dateiname)")}</span><b>{local?.strata?.model ?? ggufName ?? modelFileName ?? t("Unbekannt")}</b>{ggufVendor && <><span>{t("Anbieter (GGUF)")}</span><b>{ggufVendor}</b></>}{local?.strata?.family ? <><span>{t("Modellfamilie (Strata)")}</span><b>{local.strata.family}</b></> : architecture && <><span>{t("Modellfamilie (GGUF)")}</span><b>{architecture}</b></>}{localType && localType.tone!=="unknown" && <><span>{t("Modelltyp (Hugging Face)")}</span><b>{localType.label}</b></>}{localSource?.repo && <><span>{t("Hugging-Face-Repository")}</span><b>{localSource.repo}</b></>}{g?.["general.license"] && <><span>{t("Lizenz (GGUF)")}</span><b>{g["general.license"]}</b></>}{current.path && <><span>Format</span><b>{isNativeStrata(current.path)?"Strata":"GGUF"}</b></>}<span>{t("API-Modell-ID")}</span><b>{current.id}</b><span>{t("Laufzeit")}</span><b>{profileRuntimeName(current.runtime)}</b><span>{t("Nachdenken (Reasoning)")}</span><b>{current.confirmedCapabilities?.reasoning === undefined ? t("Unbekannt") : reasoningSummary(current.confirmedCapabilities.reasoning,current.reasoningDefault)}</b><span>{t("Profile dieser Datei")}</span><b>{current.path ? data?.profiles.filter(p=>p.path && normalizePath(p.path)===normalizePath(current.path!)).map(p=>p.id).join(", ") || t("Unbekannt") : t("Unbekannt")}</b><span>{t("Datei")}</span><b className="path">{current.path ?? t("Unbekannt")}</b><span>{t("Dateigröße")}</span><b>{gb(current.size)}</b><span>{t("Konfigurierter Profilkontext")}</span><b>{contextTokenCount(current.configuredContext)}</b><span>{t("Geladener Profilkontext")}</span><b>{current.loadedContext==null?t("Nicht geladen oder unbekannt"):contextTokenCount(current.loadedContext)}</b><span>{t("Modellkontext (Metadaten)")}</span><b>{contextTokenCount((typeof localContext==="number"?localContext:null) ?? current.modelContext)}</b>{(current.meta?.n_params!=null || g?.["general.size_label"]) && <><span>{t("Parameter gesamt")}</span><b>{current.meta?.n_params!=null?`${number(current.meta.n_params)} · Server`:t("{0} · GGUF-Größenangabe", [g?.["general.size_label"]])}</b></>}{(experts!=null || activeExperts!=null) && <><span>{t("Experten gesamt / aktiv (GGUF)")}</span><b>{experts ?? "–"} / {activeExperts ?? "–"}</b></>}<span>{t("Quantisierung")}</span><b>{current.meta?.ftype?`${current.meta.ftype} · Server`:quantName?`${quantName} · Dateiname`:t("Unbekannt")}</b><span>{t("Gemessener VRAM-Verbrauch")}</span><b>{t("Nicht gemessen")}</b>{currentStrataFeatures && (currentStrataFeatures.mtp || currentStrataFeatures.loop) && <><span>{t("Vorbereitete Strata-Zusätze")}</span><b>{[currentStrataFeatures.mtp&&"MTP",currentStrataFeatures.loop&&"Loop"].filter(Boolean).join(" · ")}</b></>}</div><div className="capabilities catalog-capabilities">{localMetaPending ? <BadgeProgress label={t("Wird geprüft …")}/> : modelDetailBadges(localSource?.pipeline,localSource?.tags,{...localCard,profileSchema:true,reported:current.reported,confirmed:current.confirmedCapabilities,template:current.embeddedTemplate===false?undefined:local?.template,projector:currentStrataFeatures?.vision?"configured":current.configuredProjector?(current.configuredProjectorPresent===false?"unreadable":"configured"):"missing"}).map(b=><CatalogBadge key={b.label} badge={b}/>)}</div><p className="hint">{t("Serverangaben gelten für das geladene Profil. Hub-Angaben und Zusatzdateien geben Hinweise zur Modelldatei.")}</p><div className="buttons"><button className="button" disabled={busy||!data?.apiAvailable||current.fileMissing||current.gpuAssignmentMissing||current.state==="loaded"||current.modelFileIssues?.some(issue=>issue.blocking)} onClick={()=>void run("model_action","load")}><Play size={15}/>{" "}{t("Laden")}</button><button className="button" disabled={busy||!(["loaded","sleeping"].includes(current.state))} onClick={()=>void run("model_action","unload")}><Square size={15}/>{" "}{t("Entladen")}</button><button className="button" disabled={busy||!data?.apiAvailable||current.fileMissing||current.gpuAssignmentMissing||current.modelFileIssues?.some(issue=>issue.blocking)} onClick={()=>void run("model_action","load",current,true)}>{t("Reasoning prüfen")}</button><button className="button" disabled={cacheBusy||!currentPromptCache?.bytes} onClick={()=>void clearPromptCache(current.id)}>{t("Cache löschen")}</button><button className="button danger-button model-delete-button" disabled={busy||!current.path||(!data?.apiAvailable&&!current.fileMissing)} onClick={()=>void removeSelectedModel(current.id)}>{t(current.fileMissing?"Profil entfernen":"Modell löschen")}</button></div>{current.path && !current.fileMissing && current.runtime!=="strata" && strataImportActions(current.path)}</div>}<div className="divider"/><div className="section-title"><div><h2>{t("Noch nicht zum Server hinzugefügt")}</h2><p>{t("Suche im gewählten Modellordner; vorhandene Dateien werden nicht verändert.")}</p></div><div className="bulk-actions"><button className="button" disabled={busy||!modelRoot||!!scanError} onClick={()=>void addAllLocal()}>{t("Alle Modelle hinzufügen")}</button><button className="button" disabled={scanningModelRoot===modelRoot} onClick={()=>void scanFiles()}>{t("Aktualisieren")}</button></div></div>{scanningModelRoot===modelRoot && <BadgeProgress label={t("Modellordner wird geprüft …")}/>}<label className="field">{t("Modellordner")}<input value={modelRoot} readOnly aria-label={t("Modellordner (in Einstellungen ändern)")}/></label>{storageInfo}{scanError && <p>{errorText(scanError,language)}</p>}{unusedFiles.map(f=><div key={f.path} className="file-row"><div><b>{f.path}</b><small>{gb(f.size)} · {isNativeStrata(f.path)?"Strata":isDraftFile(f.path)?t("Vermutlich EAGLE-/Draft-Zusatzmodell"):f.infoError?t("Modellinformationen fehlerhaft"):f.modelTask?t("{0} · Hugging Face", [modelType(f.modelTask).label]):(data?.apiAvailable?t("Modelltyp unbekannt · noch keinem Profil zugeordnet"):t("Modelltyp unbekannt"))}</small>{duplicateDownloadHint(f)}{f.llamaFileIssues?.map(issue=><small key={issue.path}>{t("Für llama.cpp fehlt: {0}",[issue.path])}</small>)}</div><button type="button" className="button file-add-icon" title={t("Modell zum Server hinzufügen")} aria-label={t("{0} zum Server hinzufügen", [f.path])} disabled={busy||!data||!!f.infoError||(!f.registered&&(!!(f.modelTask&&!canChat(f.modelTask))||isDraftFile(f.path)||(/-(\d{5})-of-\d{5}\.gguf$/i.exec(f.path)?.[1] ?? "00001")!=="00001"))} onClick={()=>selectLocal(f.path)}><Plus size={18} aria-hidden="true"/></button></div>)}{!scanError && !data?.apiAvailable && unusedFiles.length>0 && <p>{t("Zum Laden hinzugefügter Modelle den Server starten.")}</p>}{currentScan && scanningModelRoot!==modelRoot && !scanError && !unusedFiles.length && <p>{t("Keine weiteren GGUF-Dateien gefunden.")}</p>}{selectedFile && <div className="access-card"><b>{selectedFile}</b><LocalRegisteredPackage key={selectedFile+modelRoot} file={selectedFile} modelRoot={modelRoot} serverRoot={root} registered={!!localFiles.find(file=>file.path===selectedFile)?.registered} busy={busy} onAdded={async id=>{setSelectedFile("");setSelected(id);await scanFiles();await refresh()}} fallback={<>{strataImportActions(selectedFile)}{!isNativeStrata(selectedFile)&&<>{currentPle?.error&&<p className="hint">{errorText(currentPle.error,language)}</p>}{currentPle?.required&&ngramChoices.length===0&&<p className="hint">{t("Dieses Modell benötigt eine passende externe PLE-GGUF-Datei.")}</p>}{ngramChoices.length>0&&<label className="field">{t("n-Gram-Zusatzdatei")}<select value={ngramFile} onChange={event=>setNgramFile(event.target.value)}><option value="">{t("Automatisch erkennen")}</option>{ngramChoices.map(path=><option key={path} value={path}>{path}</option>)}</select></label>}<label className="field">{t("Vision-Zusatzdatei (optional)")}<select value={projector} onChange={e=>setProjector(e.target.value)}><option value="">{t("Keine")}</option>{localProjectors.map(f=><option key={f.path} value={f.path}>{f.path}</option>)}</select></label><button className="button" disabled={busy} onClick={()=>void createLocal()}>{t("Modell zum Server hinzufügen")}</button><p className="hint">{t("Bei mehrteiligen Modellen den ersten Teil wählen; alle Teile müssen im selben Ordner liegen. Eine passende mmproj-Datei kann ergänzt werden. Fähigkeiten und Kompatibilität werden dadurch nicht automatisch als getestet angenommen.")}</p></>}</>}/></div>}</div></div></>}
    {tab==="API & Zugang" && <><div className="eyebrow">{t("VERBINDUNG")}</div><h1>{t("API & Zugang")}</h1><p>{t("Endpunkte und Schlüssel des lokalen Modellservers verwalten.")}</p>
    <div className="access-card"><div className="section-title"><div><h2>{t("API-Zugriff")}</h2><p>{t("Unabhängig einschalten und die Netzwerkadresse festlegen. Änderungen starten den Server neu.")}</p></div></div>{networkSettings && <><label className="toggle-row"><input type="checkbox" checked={networkSettings.localEnabled} onChange={e=>setNetworkSettings({...networkSettings,localEnabled:e.target.checked})}/>{" "}{t("Zugriff auf diesem PC (127.0.0.1)")}</label><label className="toggle-row"><input type="checkbox" checked={networkSettings.lanEnabled} onChange={e=>setNetworkSettings({...networkSettings,lanEnabled:e.target.checked})}/>{" "}{t("Zugriff im privaten Netzwerk")}</label><div className="network-inputs"><label>{t("Netzwerkadresse")}<input value={networkSettings.lanAddress} onChange={e=>setNetworkSettings({...networkSettings,lanAddress:e.target.value})}/></label><label>{t("HTTP-Port")}<input type="number" min="1024" max="65535" value={networkSettings.httpPort} onChange={e=>setNetworkSettings({...networkSettings,httpPort:Number(e.target.value)})}/></label><label>{t("HTTPS-Port")}<input type="number" min="1024" max="65535" value={networkSettings.httpsPort} onChange={e=>setNetworkSettings({...networkSettings,httpsPort:Number(e.target.value)})}/></label></div><button className={`primary ${busy?"busy-preserve":""}`} disabled={busy} onClick={()=>void saveNetwork()}>{t("Zugriff übernehmen")}</button><p className="hint">{t("Beim erstmaligen Netzwerkzugriff fragt Windows nach Administratorrechten für die Firewallregel. HTTPS benötigt ein zur gewählten IP passendes Zertifikat.")}</p></>}</div><div className="divider"/>
    <div className="section-title"><div><h2>{t("Endpunkte")}</h2><p>{t("Die Erreichbarkeit wird lokal geprüft. LAN-Freigabe und Clientvertrauen werden separat geprüft.")}</p></div></div>
    <div className="info-card wide"><span>HTTP</span><b>HTTP · {data?.http?"erreichbar":t("aus oder nicht erreichbar")}</b><span>HTTPS</span><b>HTTPS · {data?.https?t("mit Zertifikat geprüft"):t("aus oder nicht erreichbar")}</b><span>{t("Modell-API")}</span><b>{data?.apiAvailable?t("Mit aktuellem Zugang erreichbar"):t("Nicht geprüft oder nicht erreichbar")}</b><span>{t("LAN-Erreichbarkeit")}</span><b>{network ? t("Firewallregeln geprüft, Zugriff von außen separat testen") : t("Hier noch nicht geprüft")}</b></div><div className="buttons"><button className={`button ${busy?"busy-preserve":""}`} disabled={busy} onClick={()=>void checkNetwork()}><RefreshCw size={15}/>{" "}{t("Netzwerk & Firewall prüfen")}</button><button className={`button ${busy?"busy-preserve":""}`} disabled={busy} onClick={()=>void ensureFirewall()}>{t("Windows-Firewall freigeben")}</button></div><p className="hint">{t("Die Freigabe verwendet die gespeicherte Netzwerkadresse und Ports für das private Netzwerk. Änderungen oben zuerst mit „Zugriff übernehmen“ speichern. Windows fragt bei Bedarf nach Administratorrechten.")}</p>{network && <div className="network-result"><h2>{t("Netzwerkadressen")}</h2>{network.ips.length ? network.ips.map(ip=><p key={ip}>HTTP: http://{ip}:{networkSettings?.httpPort ?? 11111}{t("/v1")}<br/>HTTPS: https://{ip}:{networkSettings?.httpsPort ?? 11112}{t("/v1")}</p>) : <p>{t("Keine IPv4-Adresse gefunden.")}</p>}<h2>{t("Gefundene Firewallregeln")}</h2>{network.rules.length ? network.rules.map(r=><p key={r.name}>Port {r.port}: {r.enabled ? t("aktiv") : "deaktiviert"} · {r.direction} · {r.action}{" "}{t("· Profil")}{" "}{r.profile}{" "}{t("· Gegenstellen:")}{" "}{r.remote.join(", ")}</p>) : <p>{t("Keine zugehörige Regel gefunden.")}</p>}<p>{t("Die Prüfung zeigt benannte Regeln. Andere Regeln, das aktive Netzwerkprofil und die Erreichbarkeit vom Client können das Ergebnis beeinflussen.")}</p></div>}
    <div className="divider"/><div className="section-title"><div><h2>{t("HTTPS-Zertifikat")}</h2><p>{t("Öffentliches Zertifikat für Geräte und Anwendungen im privaten Netzwerk.")}</p></div></div><div className="access-card cert-card"><div className="cert-header"><div><b>{t("Öffentliches NMS-Zertifikat")}</b><p>{t("Zum Einrichten einer geprüften HTTPS-Verbindung auf der Gegenstelle.")}</p></div><div className="cert-actions">
      <button className="button" disabled={busy||certExportBusy||!certFingerprint} onClick={()=>void exportCertificate()}><Download size={15}/>{" "}{t("Zertifikat speichern")}</button>
      <button className="button" disabled={busy||certExportBusy||!networkSettings} onClick={()=>void saveNetwork(true)}><RefreshCw size={15}/>{" "}{t("Zertifikat erneuern")}</button>
    </div></div><p className="cert-fingerprint">{t("SHA-256-Fingerabdruck:")}{" "}<span>{certFingerprint??t("Nicht verfügbar")}</span></p><p>{t("Bei IP-Wechsel das Zertifikat für die unter API-Zugriff eingetragene Netzwerkadresse erneuern.")}</p><details className="cert-help"><summary>{t("Wie richte ich HTTPS auf einem anderen Gerät ein?")}</summary><p>{t("Das Zertifikat speichern, über einen vertrauenswürdigen Weg auf die Gegenstelle übertragen und den Fingerabdruck vergleichen. In der Client-Anwendung als vertrauenswürdiges Serverzertifikat hinterlegen. Die Adresse muss zum Zertifikat passen. Weitere Schritte und ein Test stehen in der Anleitung.")}</p><button type="button" className="button" onClick={()=>{setGuideSection("zertifikat");setTab("Handbuch")}}>{t("Zertifikat erklärt")}</button><p>{t("Das ist ein öffentliches Zertifikat. Der private Server-Schlüssel bleibt auf diesem Rechner; der API-Schlüssel ist davon getrennt.")}</p></details></div>
    <div className="divider"/><div className="section-title"><div><h2>{t("API-Schlüssel")}</h2><p>{t("Der Schlüsselmodus gilt gemeinsam für HTTP und HTTPS.")}</p></div><span className="pill"><i className={data?.apiKeyEnabled?"dot on":"dot"}/>{data?.apiKeyEnabled == null?t("Unbekannt"):data.apiKeyEnabled?t("Aktiv"):t("Aus")}</span></div>
    <div className="access-card"><p>{t("Benannte Schlüssel für verschiedene Anwendungen. Neue Schlüssel beginnen mit NMS-. Vorhandene Schlüssel bleiben gültig.")}</p><p>{t("Die Profilverwaltung benötigt aktivierten Schlüsselmodus und HTTPS.")}</p><div className="buttons"><button className={`button ${busy&&!!data&&data.apiKeyEnabled!=null&&(data.apiKeyEnabled||apiKeys.length>0)?"busy-preserve":""}`} disabled={busy||!data||data.apiKeyEnabled==null||(data.apiKeyEnabled===false&&!apiKeys.length)} onClick={()=>void manageAccess(data?.apiKeyEnabled?"disable":"enable")}>{data?.apiKeyEnabled?t("Schlüssel deaktivieren"):t("Schlüssel aktivieren")}</button></div><label className="field">{t("Name des neuen Schlüssels")}<input value={apiKeyName} maxLength={60} placeholder={t("z. B. Nemory")} onChange={e=>setApiKeyName(e.target.value)}/></label><button className={`button ${busy&&apiKeyName.trim()?"busy-preserve":""}`} disabled={busy||!apiKeyName.trim()} onClick={()=>void changeKey("create")}>{t("Schlüssel erstellen")}</button>{apiKeys.map(k=><div className="file-row" key={k.id}><b>{k.name}</b><div className="buttons"><button type="button" className="button" disabled={busy} aria-label={t("Schlüssel {0} bearbeiten",[k.name])}
      onClick={()=>setEditedApiKey(k)}>{t("Bearbeiten")}</button><button className={`button ${busy?"busy-preserve":""}`} disabled={busy} onClick={()=>void changeKey("copy",k.id)}>{t("Kopieren")}</button><button className={`button ${busy?"busy-preserve":""}`} disabled={busy} onClick={()=>void changeKey("remove",k.id)}>{t("Entfernen")}</button></div></div>)}</div>
    <p className="hint">{t("Aktivieren, Deaktivieren und Änderungen an Schlüsseln im aktiven Schlüsselmodus starten den Server neu. Bestehende Anfragen werden dabei beendet. HTTP überträgt einen Schlüssel unverschlüsselt; für Clients mit Zertifikatsvertrauen HTTPS verwenden.")}</p></>}
    {tab==="Einstellungen" && <><div className="eyebrow">{t("ANWENDUNG")}</div><h1>{t("Einstellungen")}</h1><p>{t("Grundlegende Einstellungen für Nemory Model Server.")}</p>{promptCache && <section className="prompt-cache-settings">
      <h2>{t("Gespeicherte Prompt-Caches")}</h2>
      <CacheLimitSelect label={t("Gesamtlimit für Cache-Dateien")} value={promptCacheTotal}
        presets={totalCachePresets} disabled={cacheBusy} onChange={setPromptCacheTotal}/>
      <button className="button" disabled={cacheBusy||promptCacheTotal===promptCache.limitMiB||!Number.isInteger(promptCacheTotal)||!promptCacheTotal||promptCacheTotal<1||promptCacheTotal>2147483647}
        onClick={()=>void savePromptCacheTotal()}>{t("Cache-Gesamtlimit speichern")}</button>
      <p className="hint">{t("Das Limit gilt über alle Modellpfade hinweg. Bei Bedarf entfernt die App die am längsten ungenutzten Cache-Dateien.")}</p>
      <div className="divider"/>
    </section>}<label className="field app-language">{t("Sprache")}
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
    <RuntimeUpdateSettings serverRoot={root} strataOffer={strataStatus?.offer??null} strataError={errorText(strataStatus?.error??"",language)} update={runtimeUpdate} missing={cudaMissing || (!activeGpuWorkers.length && runtimeMissing)} busy={!root||runtimeUpdateBusy||!!strataStatus?.pending||runtimeInstalling!==null} installBlocked={nmsInstalling}
      checking={runtimeUpdateBusy||!!strataStatus?.pending} strataChecking={!!strataStatus?.pending} failed={selectedRuntimeCheck?.failed??false} installing={runtimeInstalling} progress={runtimeProgress} onCheck={()=>{checkAllRuntimeUpdates();void refreshGpuConfiguration()}}
      onInstall={component=>void installRuntimeUpdate(component)} onInstallAll={()=>void installRuntimeUpdate("all")} />
    <div className="divider"/><MemoryPolicySettings serverRoot={root} disabled={!root||settingsBusy||busy} />
    <div className="divider"/><PackageRegistrySettings modelRoot={modelRoot} serverRoot={root} disabled={settingsBusy||busy} confirmAction={confirmAction} onRefresh={()=>{void refreshStorage();if(selectedHub)void showDetail(selectedHub);}}/><div className="divider"/><LogRetentionSettings serverRoot={root} disabled={!root||settingsBusy||busy} confirmAction={confirmAction} />
    {gpuConfiguration && <><div className="divider"/><GpuModeSettings key={root+JSON.stringify(gpuConfiguration.settings)}
      configuration={gpuConfiguration} busy={gpuSettingsBusy || busy || runtimeInstalling!==null || nmsInstalling}
      onRefresh={()=>void refreshGpuConfiguration()} onSave={settings=>void saveGpuConfiguration(settings)}/></>}<div className="divider"/><h2>Hugging Face</h2><label className="field">{t("Hugging-Face-Token (optional)")}<input type="password" autoComplete="off" value={hfToken} onChange={e=>{setHfToken(e.target.value);setHfTokenSaved(false)}} placeholder={t("Für zugangsbeschränkte Modelle")}/></label><p className="hint">{hfTokenSaved?t("Token ist für dein Windows-Benutzerkonto geschützt gespeichert."):t("Das Token wird erst mit Speichern dauerhaft für dein Windows-Benutzerkonto geschützt abgelegt.")}</p><div className="buttons"><button className="button" disabled={settingsBusy||!hfToken.trim()} onClick={()=>void saveToken()}>{t("Token speichern")}</button><button className="button" disabled={settingsBusy||!hfTokenStored} onClick={()=>void clearToken()}>{t("Token entfernen")}</button></div></>}
    {tab==="Modellkatalog" && <><div className="eyebrow">HUGGING FACE</div><h1>{t("Modellkatalog")}</h1><p>{t("GGUF- und Strata-Modelle auf Hugging Face suchen. Mit einer vollständigen Repository-ID öffnest du das Paket direkt.")}</p><form className="hub-search" onSubmit={e=>{e.preventDefault();void searchHub();}}><input placeholder={t("Modelle suchen, z. B. Qwen")} value={query} onChange={e=>setQuery(e.target.value)} /><select aria-label={t("Modelltyp filtern")} disabled={hubFormat==="strata"} value={hubTask} onChange={e=>setHubTask(e.target.value)}><option value="">{t("Alle Modelltypen")}</option><option value="text-generation">{t("Textgenerierung")}</option><option value="image-text-to-text">{t("Bild + Text")}</option><option value="feature-extraction">Embeddings</option><option value="sentence-similarity">{t("Textähnlichkeit")}</option><option value="automatic-speech-recognition">{t("Sprache → Text")}</option><option value="text-to-audio">{t("Text → Audio")}</option><option value="text-to-image">{t("Bildgenerierung")}</option></select><PublisherFilter value={hubAuthor} onChange={setHubAuthor}/><select className="hub-sort" aria-label={t("Ergebnisse sortieren")} value={hubSort} onChange={e=>setHubSort(e.target.value)}><option value="downloads">{t("Meiste Downloads")}</option><option value="likes">{t("Meiste Likes")}</option><option value="lastModified">{t("Zuletzt aktualisiert")}</option><option value="createdAt">{t("Neueste Modelle")}</option></select><button className="primary" disabled={hubLoading}>{t("Suchen")}</button></form>
      <div className="hub-capability-filters" role="group" aria-label={t("Katalogfilter")}>
        <label className="hub-format">{t("Modellformat")}
          <select value={hubFormat} onChange={event=>setHubFormat(event.target.value==="strata"?"strata":"gguf")}>
            <option value="gguf">GGUF</option><option value="strata">Strata</option>
          </select>
        </label>
        {hubCapabilities.map(([key, name]) =>
          <ToggleSwitch key={key} label={t(name)} checked={capabilityFilter[key]}
            onChange={checked => setCapabilityFilter(previous => ({...previous, [key]:checked}))} />)}
        {filteringCapabilities && <small className="hint">{t("Die Filter gelten für die geladenen Suchergebnisse.")}</small>}
      </div>
      <div className="catalog-layout"><div className={`hub-list-shell ${hubNext?"has-more":""}`}><div className="hub-list" tabIndex={0} role="region" aria-label={t("Suchergebnisse – scrollbar")}>{visibleHub.map(({model:m, states, modelBadge})=><button key={m.id} className={`hub-item ${selectedHub===m.id?"chosen":""}`} onClick={()=>void showDetail(m.id)}><div className="model-icon"><Boxes size={18}/></div><div><b>{m.id}</b><div className="badge-row">{modelBadge.tone!=="unknown" && <CatalogBadge badge={modelBadge}/>} {Object.entries(states).map(([key,state]) => state.badge.tone!=="unknown" && <CatalogBadge key={key} badge={state.badge}/>)}</div><small>{number(m.downloads)} Downloads{m.likes!=null?` · ${number(m.likes)} Likes`:""}</small></div></button>)}{hubLoading && <BadgeProgress label={t("Suchergebnisse werden geladen …")}/>}{hubCardsPending.length>0 && <BadgeProgress label={t("Modellkarten werden geprüft …")}/>} {filteringCapabilities && hub.length>0 && !hubLoading && !hubCardsPending.length && !visibleHub.length && <p>{t("Kein geladenes Suchergebnis passt zu den Filtern.")}</p>}{searched && !hubLoading && !hub.length && !hubError && <p>{t("Keine GGUF-Repositories gefunden. Prüfe die Schreibweise sowie Modelltyp und Herausgeber.")}</p>}</div>{hubNext && <button type="button" className="button hub-load-more" disabled={hubLoading} onClick={()=>void loadMoreHub()}>{hubLoading?t("Lädt …"):t("Mehr laden")}</button>}</div><div className="catalog-detail" ref={catalogDetailRef} tabIndex={0} role="region" aria-label={t("Modelldetails – scrollbar")}>{detailLoading?<BadgeProgress label={t("Modelldetails werden geladen …")}/>:detail?<><div className="eyebrow">{t("MODELLDETAILS · HUGGING FACE")}</div>
        <div className="hub-detail-heading">
          <h2>{detail.id}</h2>
          {isHubRepositoryId(detail.id) && <a className="hub-repository-link" href={"https://huggingface.co/" + detail.id}
            onClick={event => {
              event.preventDefault();
              setHubError("");
              void openUrl(event.currentTarget.href).catch(() => setHubError(t("Hugging Face konnte im Browser nicht geöffnet werden.")));
            }}>
            <ExternalLink size={14} aria-hidden="true"/>{t("Auf Hugging Face öffnen")}
          </a>}
        </div>{detailModelBadge&&detailModelBadge.tone!=="unknown"&&<div className="badge-row catalog-heading"><CatalogBadge badge={detailModelBadge}/></div>}<p className="catalog-explainer">{t("Die Katalogangaben stammen von Hugging Face. Ob das Modell auf deinem Server läuft, hängt von der Laufzeit und der Hardware ab.")}</p>{storageInfo}<ModelPackagePicker key={detail.id} registeredVariants={detail.registeredVariants} registrySequence={detail.registrySequence} repo={detail.id} revision={detail.revision} files={detail.files} pipeline={detail.pipeline} tags={detail.tags} incomplete={detail.limitReached} gated={!!detail.gated} hasToken={!!hfToken.trim()} hfToken={hfToken.trim()} busy={downloadStarting} slotsFull={downloadSlotsFull} variant={variant} projector={packageProjector} onVariant={v=>{setVariant(v);setPackageProjector("")}} onProjector={setPackageProjector} onDownload={(externalWeights,strataProfile,registrySequence)=>void startPackage({repo:registrySequence?(detail.registeredVariants?.find(v=>v.main.path===variant)?.repo??detail.id):detail.id,revision:registrySequence?(detail.registeredVariants?.find(v=>v.main.path===variant)?.revision??detail.revision):detail.revision,modelFile:variant,projectorFile:registrySequence?null:packageProjector||null,registrySequence,...(externalWeights.length&&{externalWeights}),...(strataProfile&&{strataProfile}),modelRoot,serverRoot:root})}/><div className="facts"><span>{t("Herausgeber")}</span><b>{detail.id.split("/")[0]}</b>{(detail.card?.base_model || detail.baseModel) && <><span>{t("Basismodell laut Modellkarte")}</span><b>{String(detail.card?.base_model ?? detail.baseModel?.repo)}</b></>}{typeof detail.card?.license==="string" && <><span>{t("Lizenz laut Modellkarte")}</span><b>{detail.card.license}</b></>}{detail.gated!=null && <><span>{t("Zugang")}</span><b>{detail.gated ? t("Eingeschränkt – Freigabe und Anmeldung nötig") : t("Laut Hub offen")}</b></>}{detail.gguf?.architecture && <><span>{t("Familie laut Hub")}</span><b>{detail.gguf.architecture}</b></>}{detail.gguf?.total!=null && <><span>{t("Parameter gesamt laut Hub")}</span><b>{number(detail.gguf.total)}</b></>}{detail.gguf?.context_length!=null && <><span>{t("Modellkontext laut Hub")}</span><b>{contextTokenCount(detail.gguf.context_length)}</b></>}<span>Revision</span><b>{detail.revision}</b></div><div className="capabilities catalog-capabilities">{modelDetailBadges(detail.pipeline,detail.tags,{...detailCard,catalog:true,projector:variant&&!detail.limitReached?(projectorFiles(detail.files,variant).some(file=>file.size>0&&/^[a-f0-9]{64}$/i.test(file.sha256??""))?"available":"unavailable"):undefined}).map(b=><CatalogBadge key={b.label} badge={b}/>)}</div><label className="field">{t("Modellordner")}<input value={modelRoot} readOnly aria-label={t("Modellordner (in Einstellungen ändern)")}/></label>{storageInfo}<details className="individual-files"><summary>{t("Dateien einzeln anzeigen (erweitert)")}</summary><h2>{t("Paketdateien")}</h2><p className="file-guide">{t("Die Dateien sind oft verschiedene Quantisierungen desselben Modells. Für einen ersten Test meist")}{" "}<b>{t("eine")}</b>{" "}{t("passende Einzeldatei auswählen; Q4_K_M ist häufig ein guter Einstieg. „Teil x von y“ bedeutet, dass alle Teile benötigt werden. Vision-/Draft-Zusatzdateien ersetzen das Hauptmodell nicht. Dateigröße ist nicht gleich VRAM-Bedarf: Kontext und Laufzeit benötigen zusätzlich Speicher.")}</p>{detail.limitReached && <p>{t("Die Dateiliste ist möglicherweise unvollständig.")}</p>}{detail.files.length===0 && <p>{t("Keine Paketdateien gefunden.")}</p>}{detail.files.map(f=><div className="file-row" key={f.path}><div><b>{f.path}</b><small>{gb(f.size)} · {isNativeStrata(f.path)?"Strata":"GGUF"} · {f.path.match(/(?:UD-)?(?:IQ[0-9]+_[A-Za-z0-9_]+|Q[0-9]+_[A-Za-z0-9_]+)/i)?.[0] ?? t("Quantisierung unbekannt")} · {f.sha256?t("SHA-256 verfügbar"):t("Keine SHA-256-Prüfsumme")}{/mmproj/i.test(f.path)?t(" · Vision-Zusatzdatei"):""}{isDraftFile(f.path)?t(" · Vermutlich EAGLE-/Draft-Zusatzmodell"):""}{/\d{5}-of-\d{5}/i.test(f.path)?t(" · Mehrteilige Datei"):""}</small><small className="quant-hint">{quantizationHint(f.path)}</small><div className="badge-row file-badges">{fileBadges(f.path).map(b=><CatalogBadge key={b.label} badge={b}/>)}</div></div><button className="button" disabled={downloadStarting||downloadSlotsFull||!f.sha256||(!!detail.gated&&!hfToken.trim())} onClick={()=>void startDownload(f.path)}>{downloadStarting?t("Wird vorbereitet …"):"Download"}</button></div>)}<p className="hint">{t("Eingeschränkte Modelle benötigen eine Freigabe bei Hugging Face und ein passendes Token. Das Token wird nicht gespeichert. Mehrteilige Modelle: jeden Teil einzeln herunterladen; sie werden nach Prüfung aller Teile gemeinsam erkannt. Eine passende Vision-Zusatzdatei muss bei Einzeldownloads separat heruntergeladen und zugeordnet werden.")}</p></details>{detail.readme && <details><summary>{t("Modellkarte anzeigen")}</summary><pre className="model-card">{detail.readme}</pre></details>}</>:<div className="empty">{t("Wähle ein Suchergebnis für Details und Dateien.")}</div>}</div></div></>}
{showMonitoring && <>
      <h1>{t("Monitoring")}</h1>
      <div className="monitoring-views" role="group" aria-label={t("Monitoring-Ansicht")}>
        <button type="button" className="button" aria-pressed={monitoringLive} onClick={()=>setMonitorView("live")}>{t("Live")}</button>
        <button type="button" className="button" aria-pressed={monitoringRequests} onClick={()=>setMonitorView("requests")}>{t("Anfragen")}</button>
        <button type="button" className="button" aria-pressed={monitoringLogs} onClick={()=>{setMonitorRequest("");setMonitorView("logs")}}>{t("Anfragen & Logs")}</button>
      </div>
      {monitoringLive && <Monitoring key={root} modelRoot={modelRoot} status={monitorStatus} profiles={profiles} rates={samples}
        gpus={activeGpus} adapters={gpuAdapters} legacyGpu={legacyGpu} apiEvents={apiEvents} cache={promptCache} strataProcess={strataProcess}
        onRequest={id=>{if(id){setActivityFilter("api");setMonitorRequest(id);setMonitorView("logs");}else setMonitorView("requests");
          document.querySelector(".content")?.scrollTo?.(0,0)}}/>}
      {monitoringRequests && <div className="monitor-request-view">
        <MonitoringModelStatus profiles={profiles} status={monitorStatus}/>
        <MonitoringRequests key={root} events={apiEvents}
          gatewayStartedAt={data?.routerAvailable ? data.gatewayStartedAt : null}
          onOpen={id=>{setActivityFilter("api");setMonitorRequest(id);setMonitorView("logs");document.querySelector(".content")?.scrollTo?.(0,0)}}/>
        <MonitoringCache profiles={profiles} events={apiEvents} cache={promptCache}/>
      </div>}
      {monitoringLogs && <>
        <label className="activity-filter">{t("Ereignisse anzeigen")}{" "}
          <select aria-label={t("Ereignisse filtern")} value={activityFilter} onChange={event=>setActivityFilter(event.target.value)}>
            <option value="all">{t("Alle Ereignisse")}</option><option value="api">{t("API-Anfragen")}</option><option value="server">{t("Server & Modell")}</option>
          </select>
        </label>
        {activityFilter!=="server" && <ApiRequestLog key={monitorRequest} initialQuery={monitorRequest} events={apiEvents} serverRoot={root}/>}
        {activityFilter!=="api" && <><h2 className="activity-section">{t("Server & Modell")}</h2>
          <div className="log">{(events.length || appEvents.length) ? [...events,...appEvents].map((event,index)=><div key={index}>{event}</div>)
            : <div>{t("Keine unterstützten Ereignisse verfügbar.")}</div>}</div>
          <p className="hint">{t("Modell- und Serverereignisse sind gefiltert; einige Serverzeiten bezeichnen die Laufzeit des Prozesses.")}</p>
        </>}
      </>}
    </>}{tab==="Downloads" && <>
      <div className="eyebrow">{t("DATEIEN")}</div><h1>Downloads</h1>
      <p>{t("Bis zu zwei Downloads laufen gleichzeitig, solange die App geöffnet ist. Teildateien können später fortgesetzt werden.")}</p>
      {storageInfo}
      {downloadSlotsFull&&<p className="hint">{t("Es können höchstens zwei Downloads gleichzeitig laufen.")}</p>}
      {renderDownloadRows(false)}
      {downloadHistory>0&&<details>
        <summary>{t("Abgeschlossene Downloads ({0})",[downloadHistory])}</summary>
        {renderDownloadRows(true)}
      </details>}
      {!packageJobs.length&&!packagePlans.length&&!downloadJobs.length&&<div className="empty">{t("Noch kein Download in dieser App-Sitzung.")}</div>}
      <div className="divider"/><h2>{t("Wiedergefundene Downloadreste")}</h2>
      <p>{t("Modellordner")}{" "}{modelRoot}.</p>
      {pendingDownloadError&&<p>{errorText(pendingDownloadError,language)}</p>}
      {pendingDownloads.filter(pending=>!downloadJobs.some(job=>!job.packageFile&&job.status!=="complete"&&sameFile(pending,job))).map(pending=>
        <div className="file-row" key={pending.target}>
          <div><b>{pending.file}</b>{pending.repo&&<small>{pending.repo}</small>}
            <small>{pending.partialExists&&gb(pending.downloaded)}{pending.partialExists&&pending.total!==null&&" / "+gb(pending.total)}</small>
            {!pending.resumable&&<small>{t(pending.finalExists?"Fertige Datei vorhanden · Downloadrest":"Downloadrest kann nicht fortgesetzt werden.")}</small>}
          </div>
          <div className="buttons">
            {pending.resumable&&<button className="button" disabled={downloadStarting||downloadSlotsFull} onClick={()=>void resumePending(pending)}>{t("Fortsetzen")}</button>}
            <button className="button" disabled={downloadStarting||activeDownloads>0} onClick={()=>void discardPending(pending)}>{t("Downloadrest verwerfen")}</button>
          </div>
        </div>
      )}
    </>}
    </div></section></main>;
}
export default App;
