import {invoke} from "@tauri-apps/api/core";
import {useEffect, useState} from "react";
import {errorText, getAppLanguage, t} from "./language";

export function MemoryPolicySettings({serverRoot, disabled}: {serverRoot:string;disabled:boolean}) {
  const [values,setValues] = useState<{root:string; saved:number; draft:number | ""}>();
  const [busy,setBusy] = useState(false);
  const [message,setMessage] = useState<{root:string;text:string;error?:boolean}>();
  const current = values?.root===serverRoot ? values : undefined;
  const currentMessage = message?.root===serverRoot ? message : undefined;
  useEffect(()=>{
    if (!serverRoot) return;
    let active = true;
    void invoke<number>("get_ram_reserve",{serverRoot}).then(mib=>{
      if (active && Number.isFinite(mib)) setValues({root:serverRoot,saved:mib,draft:mib/1024});
    },error=>{
      if (active) setMessage({root:serverRoot,text:errorText(error,getAppLanguage()),error:true});
    });
    return ()=>{ active = false; };
  },[serverRoot]);
  const save = async()=>{
    if (!current || current.draft==="") return;
    const ramReserveMib = Math.round(current.draft * 1024);
    setBusy(true);
    setMessage(undefined);
    try {
      await invoke("set_ram_reserve",{serverRoot,ramReserveMib});
      setValues(previous=>previous?.root===serverRoot?{...previous,saved:ramReserveMib}:previous);
      setMessage({root:serverRoot,text:t("RAM-Reserve gespeichert. Sie gilt ab dem nächsten Ladevorgang.")});
    } catch (error) {
      setMessage({root:serverRoot,text:errorText(error,getAppLanguage()),error:true});
    } finally { setBusy(false); }
  };
  const draft = current?.draft;
  return <>
    <h2>{t("Gemeinsamer Arbeitsspeicher")}</h2>
    <label className="field">{t("RAM-Reserve für Windows (GiB)")}
      <input type="number" min={1.5} max={1024} step="any" value={draft??""}
        disabled={disabled||busy||!current} onChange={event=>{
          if (current) setValues({...current,draft:event.target.value===""?"":event.target.valueAsNumber});
        }}/>
      <small>{t("Diese Reserve gilt gemeinsam für alle GPU-Worker und für Hardware-Empfehlungen.")}</small>
    </label>
    <button type="button" className="button" disabled={disabled||busy||draft==null||draft===""||!Number.isFinite(draft)||draft<1.5||draft>1024||Math.round(draft*1024)===current?.saved}
      onClick={()=>void save()}>{t("RAM-Reserve übernehmen")}</button>
    {currentMessage && <p role={currentMessage.error?"alert":"status"}>{currentMessage.text}</p>}
  </>;
}
