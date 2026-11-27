import { errorText, t, type AppLanguage } from "./language";
import { LanguageSelect } from "./LanguageSelect";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Server } from "lucide-react";

export type SetupOptions = { installed?:boolean; language?:AppLanguage|null; installationId?:string|null; available:boolean; serverRoot:string; modelRoot:string; existing?:boolean };

export function SetupDialog({options,language,onLanguageChange,onComplete}:{options:SetupOptions;language:AppLanguage;onLanguageChange:(language:AppLanguage)=>void;onComplete:(server:string,models:string,message:string)=>void}) {
  const [mode,setMode]=useState<"new"|"existing">(options.existing?"existing":"new");
  const [server,setServer]=useState(options.serverRoot);const [models,setModels]=useState(options.modelRoot);
  const [address,setAddress]=useState("");const [ips,setIps]=useState<string[]>([]);
  const [busy,setBusy]=useState(false);const [selecting,setSelecting]=useState(false);const [error,setError]=useState("");
  const browse=async(purpose:"server"|"model")=>{setSelecting(true);setError("");try{const selected=await invoke<string|null>("select_folder",{purpose,initial:purpose==="server"?server:models,...(language==="en"?{language}:{})});if(selected!==null)(purpose==="server"?setServer:setModels)(selected)}catch(e){setError(String(e))}finally{setSelecting(false)}};
  useEffect(()=>{let live=true;void invoke<{ips:string[]}>("network_diagnostics").then(result=>{if(!live||!result?.ips)return;const privateIps=result.ips.filter(ip=>/^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(ip));setIps(privateIps);setAddress(privateIps[0]??"")}).catch(()=>{});return()=>{live=false}},[]);
  const save=async()=>{if(!server.trim()||!models.trim()||(mode==="new"&&!address.trim())){setError(t("Bitte alle erforderlichen Angaben ausfüllen."));return}setBusy(true);setError("");try{
    const chosenServer=server.trim(),chosenModels=models.trim();
    let message=t("Vorhandene Einrichtung ausgewählt. Daten und Einstellungen wurden nicht verändert.");
    if(mode==="new")message=await invoke<string>("setup_new_instance",{serverRoot:chosenServer,modelRoot:chosenModels,lanAddress:address.trim()});
    await invoke("model_storage",{modelRoot:chosenModels});await invoke("set_tray_root",{serverRoot:chosenServer});await invoke("record_install_locations",{serverRoot:chosenServer,modelRoot:chosenModels});
    onComplete(chosenServer,chosenModels,message);
  }catch(e){setError(String(e))}finally{setBusy(false)}};
  return <main className="setup-shell"><section className="setup-panel"><div className="setup-brand"><Server size={24}/><span>Nemory Model Server</span></div><div className="eyebrow">{t("ERSTEINRICHTUNG")}</div><h1>{t("Server einrichten")}</h1><p>{t("Das Programm liegt im bei der Installation gewählten Programmordner. Hier bestimmst du getrennt davon die Ordner für Serverdaten und Modelle oder wählst eine vorhandene Einrichtung.")}</p>
    <LanguageSelect className="field app-language" value={language} onChange={onLanguageChange} disabled={busy}/>
    <div className="setup-choices"><label><input type="radio" name="setup-mode" checked={mode==="new"} disabled={busy} onChange={()=>setMode("new")}/>{" "}{t("Neue Einrichtung erstellen")}</label><label><input type="radio" name="setup-mode" checked={mode==="existing"} disabled={busy} onChange={()=>setMode("existing")}/>{" "}{t("Vorhandene Einrichtung verwenden")}</label></div>
    <div className="field"><label htmlFor="setup-server">{t("Serverordner")}</label><div className="folder-select"><input id="setup-server" value={server} disabled={busy} onChange={e=>setServer(e.target.value)} /><button type="button" className="button" disabled={busy} aria-label={t("Serverordner auswählen")} onClick={()=>void browse("server")}>{t("Durchsuchen")}</button></div></div><p className="hint">{mode==="new"?t("Wähle einen neuen oder leeren Ordner für die Serverdaten. Die Laufzeit wird direkt in deiner Auswahl eingerichtet. Der Windows-Programmordner ist geschützt."):t("Wähle einen bestehenden Serverordner mit launcher.ps1. Seine Daten werden nicht geändert.")}</p>
    <div className="field"><label htmlFor="setup-models">{t("Modellordner")}</label><div className="folder-select"><input id="setup-models" value={models} disabled={busy} onChange={e=>setModels(e.target.value)}/><button type="button" className="button" disabled={busy} aria-label={t("Modellordner auswählen")} onClick={()=>void browse("model")}>{t("Durchsuchen")}</button></div></div><p className="hint">{t("Ein bestehender Modellordner bleibt erhalten. Modelle werden nicht ungefragt heruntergeladen.")}</p>
    {mode==="new"&&<><label className="field">{t("Private IPv4-Adresse dieses PCs")}<input value={address} disabled={busy} list="setup-ip-list" onChange={e=>setAddress(e.target.value)} placeholder={t("z. B. 192.168.1.10")}/></label><datalist id="setup-ip-list">{ips.map(ip=><option key={ip} value={ip}/>)}</datalist><p className="hint">{t("Diese Adresse wird im eigenen HTTPS-Zertifikat hinterlegt. Der Zugriff aus dem Netzwerk ist zunächst ausgeschaltet und kann später unter API & Zugang freigegeben werden.")}</p></>}
    {error&&<div className="alert" role="alert">{errorText(error,language)}</div>}<div className="setup-actions"><button className="primary" disabled={busy||selecting} onClick={()=>void save()}>{busy?t("Wird eingerichtet …"):t("Einrichtung übernehmen")}</button></div>{busy&&<p>{t("Die mitgelieferte Serverlaufzeit wird kopiert. Das kann einen Moment dauern.")}</p>}
  </section></main>;
}
