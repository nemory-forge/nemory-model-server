import { useEffect, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Check, FolderOpen, HardDrive, ShieldCheck, ArrowRight } from "lucide-react";
import { changeDocumentLanguage, errorText, getAppLanguage, saveAppLanguage, t, type AppLanguage } from "./language";
import { LanguageSelect } from "./LanguageSelect";
import { ConfirmDialog } from "./ConfirmDialog";
import logo from "./assets/nemory-server.svg";
import "./InstallerWizard.css";

type DataLocations={serverRoots:string[];modelRoots:string[];profileFiles:string[]};
type CleanupSummary=DataLocations & {serverFiles:number;modelFiles:number;appDataRoot:string|null;appDataFiles:number;modelFilePreview?:string[];modelFilePreviewTruncated?:boolean};
type SetupInfo={defaultDir:string;version:string;language?:AppLanguage;mode?:"install"|"uninstall"|"update";installedVersion?:string;updateBlocked?:string|null;dataLocations?:DataLocations|null;dataLocationsError?:string|null};

const setupPhases = {
 preparing:"Vorgang wird vorbereitet …",
 verifying:"Setup-Paket wird geprüft …",
 extracting:"Paketdateien werden entpackt und kopiert …",
 registering:"Installation wird registriert …",
 checkingData:"Ausgewählte Speicherorte werden geprüft …",
 removingData:"Ausgewählte Daten werden entfernt …",
 removingProgram:"Programmdateien werden bearbeitet …",
 finishingRemoval:"Deinstallation wird abgeschlossen …",
 fetchingSignature:"Update-Signatur wird abgerufen …",
 copyingUpdate:"Update-Paket wird lokal kopiert …",
 verifyingUpdate:"Update-Signatur wird geprüft …",
 applyingUpdate:"Update wird installiert …",
} as const;
type SetupProgress={phase:keyof typeof setupPhases;completed:number|null;total:number|null};
const initialProgress:SetupProgress={phase:"preparing",completed:null,total:null};

function OperationProgress({progress,language}:{progress:SetupProgress;language:AppLanguage}) {
 const label=t(setupPhases[progress.phase]);
 const {completed,total}=progress;
 const count=completed!=null && total!=null && total>0 ? {completed,total} : null;
 const bytes=progress.phase==="verifying" || progress.phase==="extracting" || progress.phase==="copyingUpdate";
 const format=new Intl.NumberFormat(language,{maximumFractionDigits:bytes?1:0});
 const counter=count && (bytes
  ? `${format.format(count.completed/1048576)} / ${format.format(count.total/1048576)} MiB`
  : t("{0} von {1} Dateien",[format.format(count.completed),format.format(count.total)]));
 return <section className="installer-card installer-operation">
  <div className="installer-operation-status"><strong role="status">{label}</strong>{counter && <span>{counter}</span>}</div>
  {count
   ? <progress className="installer-progress-track" aria-label={label} value={count.completed} max={count.total}/>
   : <div className="installer-progress-track installer-progress-pending" role="progressbar" aria-label={label}><span/></div>}
 </section>;
}

export function InstallerWizard(){
 const [language,setLanguage]=useState(getAppLanguage);
 const languageChosen=useRef(false);
 const updateLanguage=(value:AppLanguage)=>{saveAppLanguage(value);setLanguage(value)};
 const [info,setInfo]=useState<SetupInfo|null>(null),[directory,setDirectory]=useState("");
 const [removeServer,setRemoveServer]=useState(false),[removeModels,setRemoveModels]=useState(false),[preview,setPreview]=useState<CleanupSummary|null>(null),[previewBusy,setPreviewBusy]=useState(false),[confirmRemove,setConfirmRemove]=useState(false);
 const [phase,setPhase]=useState<"choose"|"installing"|"done">("choose"),[error,setError]=useState(""),[retained,setRetained]=useState<string[]>([]),[warnings,setWarnings]=useState<string[]>([]);
 const [progress,setProgress]=useState(initialProgress);
 useEffect(()=>{void invoke<SetupInfo>("installer_info").then(v=>{setInfo(v);setDirectory(v.defaultDir);if(!languageChosen.current&&v.language)updateLanguage(v.language)}).catch(e=>setError(String(e)))},[]);
 useEffect(()=>{
  changeDocumentLanguage(language);
  if(info)void getCurrentWindow().setTitle?.(t(info.mode==="update"?"Nemory Model Server – Update":info.mode==="uninstall"?"Nemory Model Server – Deinstallation":"Nemory Model Server – Installation")).catch(()=>{});
 },[language,info]);
 const browse=async()=>{setError("");try{const value=await invoke<string|null>("select_folder",{purpose:"install",initial:directory,language});if(value)setDirectory(value.replace(/[\\/]+$/, "") + "\\Nemory Model Server")}catch(e){setError(String(e))}};
 const toggleRemove=async(server:boolean,models:boolean)=>{setRemoveServer(server);setRemoveModels(models);setPreview(null);setError("");if(!server&&!models)return;setPreviewBusy(true);try{setPreview(await invoke<CleanupSummary>("prepare_uninstall_data"))}catch(e){setError(String(e))}finally{setPreviewBusy(false)}};
 const removeData=removeServer||removeModels;
 const removalScope=removeServer&&removeModels?t("Serverdaten und Modelle"):removeServer?t("Serverdaten"):(language==="en"?"models":t("Modelle"));
 const uninstall=info?.mode==="uninstall";
 const updating=info?.mode==="update";
 const actionLabel=updating?t("App aktualisieren"):uninstall?t("Deinstallieren"):t("Installieren");
 const stepLabel=updating?"Update":uninstall?t("Entfernen"):t("Installieren");
 const heading=updating
  ? t(phase==="done"?"Update abgeschlossen":"Nemory Model Server aktualisieren")
  : phase==="done"?(uninstall?t("Deinstallation abgeschlossen"):t("Installation abgeschlossen"))
   :(uninstall?t("Nemory Model Server entfernen"):t("Nemory Model Server einrichten"));
 const subtitle=updating
  ? t(phase==="done"?"Du kannst die aktualisierte App jetzt öffnen.":"Aktualisiere die vorhandene Installation mit diesem Setup-Paket.")
  : phase==="done"?(uninstall?t("Die Anwendung wurde entfernt."):t("Die Anwendung wurde installiert. Beim ersten Start wählst du die Server- und Modellordner."))
   :(uninstall?t("Die Programmdateien und zugehörigen Verknüpfungen werden entfernt."):t("Dein lokaler Modellserver für Nemory und andere Anwendungen im privaten Netzwerk."));
 const install=async()=>{
  if(!directory.trim()){setError(t("Bitte einen Installationsordner wählen."));return}
  setError("");
  setProgress(initialProgress);
  setPhase("installing");
  const channel=new Channel<SetupProgress>();
  channel.onmessage=setProgress;
  try{
   if(updating){
    await invoke("installer_update",{progress:channel});
   }else if(uninstall){
    const remaining=await invoke<string[]|null>("installer_uninstall",{removeServer,removeModels,progress:channel});
    setRetained(Array.isArray(remaining)?remaining:[]);
   }else{
    const notices=await invoke<string[]|null>("installer_install",{directory:directory.trim(),language,progress:channel});
    setWarnings(Array.isArray(notices)?notices:[]);
   }
   setPhase("done");
  }catch(e){setError(String(e));setPhase("choose")}
  finally{channel.onmessage=()=>{}}
 };
 const close=()=>void getCurrentWindow().close();
 return <main className="installer"><header className="installer-header"><img src={logo} alt=""/><div><strong>Nemory</strong><span>Model Server</span></div><LanguageSelect className="installer-language" value={language} disabled={phase==="installing"} onChange={next=>{languageChosen.current=true;updateLanguage(next)}}/><small>SETUP {info?.version??""}</small></header><div key={phase} className="installer-content" tabIndex={0} role="region" aria-labelledby="installer-title"><div className="installer-steps" aria-label={t("Fortschritt")}><span className={phase==="choose"?"current":"complete"}><i>1</i> {uninstall||updating?t("Prüfen"):t("Einrichten")}</span><span className={phase==="installing"?"current":phase==="done"?"complete":""}><i>2</i> {stepLabel}</span><span className={phase==="done"?"current":""}><i>3</i>{" "}{t("Fertig")}</span></div><div className="installer-eyebrow">WINDOWS · {updating?"UPDATE":uninstall?t("DEINSTALLATION"):"INSTALLATION"}</div><h1 id="installer-title">{heading}</h1><p className="installer-subtitle">{subtitle}</p>
 {phase==="done"?<div className="installer-card installer-success"><Check size={23}/><div><strong>{updating?t("Version {0} installiert",[info?.version??""]):uninstall?t("Programm entfernt"):t("Alles bereit")}</strong><p>{t("Programmverzeichnis:")}{" "}{directory}</p><p>{uninstall&&removeData?(removeServer?(t("Die geprüften Serverdaten wurden entfernt.")+" "):(t("Serverdaten bleiben erhalten.")+" "))+(removeModels?t("Die geprüften Modelldateien wurden entfernt; fremde Dateien bleiben erhalten."):t("Modelle bleiben erhalten.")):t("Modelle, Zertifikate und Serverdaten bleiben erhalten.")}</p>{retained.length>0&&<p>{t("Geänderte oder zusätzliche Dateien bleiben erhalten: {0}", [retained.join(", ")])}</p>}{warnings.length>0&&<p>{warnings.map(notice=>errorText(notice,language)).join(" ")}</p>}</div></div>:phase==="installing"?<OperationProgress progress={progress} language={language}/>:updating?<><div className="installer-card installer-uninstall-destination">
   <HardDrive size={19} aria-hidden="true"/>
   <div><label htmlFor="install-path">{t("Programmverzeichnis")}</label>
    <div className="installer-path"><input id="install-path" value={directory} readOnly /></div>
    <p className="installer-hint">{t("Installiert: {0} · Setup: {1}",[info?.installedVersion??"",info?.version??""])}</p>
   </div>
  </div>
  {info?.updateBlocked?<p className="installer-note" role="status">{t(info.updateBlocked)}</p>:<div className="installer-note"><ShieldCheck size={19}/><p>{t("Beende die App vor dem Update über ihr Symbol im Infobereich. Der Modellserver kann weiterlaufen. Modelle und Einstellungen bleiben erhalten.")}</p></div>}
 </>:<>{uninstall?<div className="installer-card installer-uninstall-destination"><HardDrive size={19} aria-hidden="true"/><div><label htmlFor="install-path">{t("Programmverzeichnis")}</label><div className="installer-path"><input id="install-path" value={directory} readOnly /></div></div></div>:<div className="installer-card"><div className="installer-card-heading"><HardDrive size={19}/><div><strong>{t("Installationsordner")}</strong><p>{t("Hier werden die Anwendung und ihre Laufzeitdateien abgelegt.")}</p></div></div><label htmlFor="install-path">{t("Programmverzeichnis")}</label><div className="installer-path"><input id="install-path" value={directory} onChange={e=>setDirectory(e.target.value)}/><button type="button" onClick={()=>void browse()}><FolderOpen size={16}/>{" "}{t("Durchsuchen")}</button></div><p className="installer-hint">{t("Das Feld zeigt den endgültigen neuen Programmordner. „Durchsuchen“ wählt den übergeordneten Ordner und ergänzt „Nemory Model Server“. Der Modellordner wird beim ersten Start separat festgelegt.")}</p></div>}{(!uninstall||!removeData)&&<div className="installer-note"><ShieldCheck size={19}/><p>{uninstall?t("Deine Modelle, Serverdaten, Zertifikate und Einstellungen bleiben erhalten. Ein laufender Modellserver wird nicht beendet."):t("llama.cpp und CUDA installierst du bei Bedarf in der App. Deine Modelle und vorhandene Serverdaten bleiben erhalten. Für NVIDIA-Beschleunigung ist ein passender Grafiktreiber erforderlich.")}</p></div>}</>}
 {uninstall&&phase==="choose"&&<section className="installer-removal"><div className="installer-removal-options"><label><input type="checkbox" checked={removeServer} disabled={previewBusy||!info?.dataLocations} onChange={e=>void toggleRemove(e.target.checked,removeModels)}/>{" "}{t("Serverdaten entfernen")}</label><label><input type="checkbox" checked={removeModels} disabled={previewBusy||!info?.dataLocations} onChange={e=>void toggleRemove(removeServer,e.target.checked)}/>{" "}{t("Modelle entfernen")}</label></div><p className="installer-hint">{t("Ausgewählte Serverdaten oder Modelldateien werden endgültig gelöscht. Fremde Dateien im Modellordner bleiben erhalten.")}</p>{!info?.dataLocations&&<p className="installer-hint">{t("Speicherorte nicht verfügbar: {0}",[info?.dataLocationsError ? errorText(info.dataLocationsError,language) : t("Es wurden keine Orte für diese Installation erfasst.")])}</p>}{previewBusy&&<p>{t("Speicherorte werden geprüft …")}</p>}{preview&&<div className="installer-preview" tabIndex={0} role="region" aria-label={t("Geprüfte Speicherorte")}><b>{t("Geprüfte Speicherorte")}</b><p>{removeServer&&(t("Serverdateien: {0}",[preview.serverFiles]))}{removeServer&&removeModels&&" · "}{removeModels&&(t("Modelldateien und Zusätze: {0}",[preview.modelFiles]))}</p>{removeServer&&preview.serverRoots.map(path=><p key={path}>{t("Server: {0}",[path])}</p>)}{removeModels&&preview.modelRoots.map(path=><p key={path}>{t("Modelle: {0}",[path])}</p>)}{removeServer&&preview.appDataRoot&&<p>{t("App-Daten: {0} ({1} Dateien)",[preview.appDataRoot,preview.appDataFiles])}</p>}{removeModels&&preview.profileFiles.map(path=><p key={path}>{t("Profil: {0}",[path])}</p>)}{removeModels&&(preview.modelFilePreview?.length??0)>0&&<details><summary>{t("Modelldateien anzeigen")}</summary>{preview.modelFilePreview?.map(path=><p key={path}>{path}</p>)}{preview.modelFilePreviewTruncated&&<p>{t("Die ersten 200 Dateien werden angezeigt; entfernt werden alle {0} geprüften Modelldateien und Zusätze.",[preview.modelFiles])}</p>}</details>}</div>}</section>}{confirmRemove&&<ConfirmDialog title={t("Daten endgültig entfernen?")} message={t("Die angezeigten {0} werden dauerhaft gelöscht. Fremde Dateien in Modellordnern bleiben erhalten. Dieser Vorgang kann nicht rückgängig gemacht werden.",[removalScope])} confirmLabel={t("Endgültig entfernen")} onAnswer={accepted=>{setConfirmRemove(false);if(accepted)void install()}}/>}{error&&<div className="installer-error" role="alert">{errorText(error,language)}</div>}</div><footer className="installer-footer">{phase==="done"?<button className="installer-primary" onClick={close}>{t("Schließen")}</button>:<><button onClick={close} disabled={phase==="installing"}>{t("Abbrechen")}</button><button className="installer-primary" onClick={()=>{if(uninstall&&removeData)setConfirmRemove(true);else void install()}} disabled={!info||phase==="installing"||previewBusy||!!info.updateBlocked||(uninstall&&removeData&&!preview)}>{phase==="installing"?(updating?t("Wird aktualisiert …"):uninstall?t("Wird entfernt …"):t("Wird installiert …")):actionLabel}{phase!=="installing"&&<ArrowRight size={15}/>}</button></>}</footer></main>
}
