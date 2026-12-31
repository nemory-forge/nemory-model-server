import { t } from "./language";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { RegisteredPackage, type RegisteredVariant } from "./PackageRegistry";
import { ChevronDown, Download } from "lucide-react";
import { externalPleRecipe, isExternalWeightFile, isNativeStrata, modelVariants, projectorFiles, requiresExternalWeights, strataPackageFiles, verifiedIstaRecipe, type CatalogFile } from "./catalog";
type Props={repo?:string;revision?:string;files:CatalogFile[];pipeline:string|null;tags:string[]|null;incomplete:boolean;gated:boolean;hasToken:boolean;hfToken?:string;busy:boolean;slotsFull?:boolean;variant:string;projector:string;onVariant:(v:string)=>void;onProjector:(v:string)=>void;registeredVariants?:RegisteredVariant[];registrySequence?:number|null;onDownload:(externalWeights:string[],strataProfile:boolean,registrySequence?:number)=>void};
type PlePlan={required:boolean;tables:string[]};
const size=(n:number)=>`${(n/1024**3).toFixed(2)} GiB`;
export function ModelPackagePicker(p:Props) {
 const registered=p.registeredVariants??[];
 const chosen=registered.find(item=>item.main.path===p.variant);
 if(!chosen || !p.registrySequence) return <LegacyPackagePicker {...p}/>;
 const legacy=modelVariants(p.files,p.repo,p.revision).filter(item=>!registered.some(entry=>entry.main.path===item.path));
 return <>
  {registered.length+legacy.length>1&&<label className="field">{t("Modellvariante")}
    <select value={p.variant} onChange={event=>p.onVariant(event.target.value)}>
      {registered.map(variant=><option key={variant.main.path} value={variant.main.path}>{variant.label} · {variant.main.path}</option>)}
      {legacy.map(variant=><option key={variant.path} value={variant.path}>{variant.quant} · {variant.path}</option>)}
    </select>
  </label>}
  <RegisteredPackage key={`${p.registrySequence}/${chosen.main.path}`} variant={chosen} busy={p.busy}
    disabled={!!(p.slotsFull||p.incomplete||(p.gated&&!p.hasToken))}
    submit={(runtime,selections)=>p.onDownload(selections,runtime==="strata",p.registrySequence!)}/>
 </>;
}
function LegacyPackagePicker(p:Props){
 const [expanded,setExpanded]=useState(false);
 const [shards,setShards]=useState<string[]>([]);
 const [pleChoice,setPleChoice]=useState("");
 const [pleResult,setPleResult]=useState<{key:string;plan?:PlePlan;failed?:boolean}>();
 const [strataProfile,setStrataProfile]=useState(false);
 const native = isNativeStrata(p.variant);
 const ista=verifiedIstaRecipe(p.repo,p.revision);
 const gsq=ista?.models.find(file=>file.path===p.variant);
 const knownExternal=externalPleRecipe(p.repo,p.revision,p.variant)?.model;
 const verifiedCustom=knownExternal?.customStrata && p.files.some(file=>file.path===knownExternal.path
   && file.size===knownExternal.size && file.sha256===knownExternal.sha256);
 const strataCompatible=!gsq?.strataBackends || gsq.strataBackends.includes("cuda");
 const prepareStrata=strataCompatible && strataProfile;
 const singleModelFile=t(native?"Native Strata-Datei":"Eine Modell-GGUF");
 const variants=modelVariants(p.files,p.repo,p.revision),projectors=native?[]:projectorFiles(p.files,p.variant||undefined),suggested=variants.find(v=>v.path===p.variant),extra=projectors.find(f=>f.path===p.projector);
 const detectPle=!!(p.repo && p.revision && suggested && !native && !gsq && !knownExternal
   && !p.incomplete && (!p.gated || p.hasToken)
   && (requiresExternalWeights(p.variant) || p.files.some(file=>isExternalWeightFile(file.path))));
 const pleKey=JSON.stringify([p.repo,p.revision,p.variant]);
 const detected=detectPle && pleResult?.key===pleKey ? pleResult : undefined;
 useEffect(()=>{
   if(!detectPle)return;
   let active=true;
   setPleResult(undefined);
   void invoke<PlePlan>("inspect_hub_ple",{repo:p.repo,revision:p.revision,modelFile:p.variant,hfToken:p.hfToken||null})
     .then(plan=>{if(active)setPleResult({key:pleKey,plan})},()=>{if(active)setPleResult({key:pleKey,failed:true})});
   return()=>{active=false};
 },[detectPle,pleKey,p.repo,p.revision,p.variant,p.hfToken]);
 const availableTables=gsq && ista
   ? ista.alternatives.flatMap(table => p.files.find(file=>file.path===table.path && file.size===table.size && file.sha256===table.sha256)??[])
   : (detected?.plan?.tables??[]).flatMap(path=>p.files.find(file=>file.path===path)??[]);
 const selectedTable=availableTables.find(file=>file.path===pleChoice)??availableTables[0];
 const mainFile=p.files.find(file=>file.path===p.variant);
 const chosen=suggested && selectedTable && mainFile ? {...suggested,files:[mainFile,selectedTable],
   complete:[mainFile,selectedTable].every(file=>file.size>0 && /^[a-f0-9]{64}$/i.test(file.sha256??"")),
   size:mainFile.size+selectedTable.size} : suggested;
 const externalFiles=native?strataPackageFiles(p.files,p.repo,p.variant)?.optional??[]:gsq||detected?.plan?.required?[]:p.files.filter(file=>isExternalWeightFile(file.path) && !chosen?.files.some(part=>part.path===file.path) &&
   (!file.path.toLowerCase().endsWith(".gguf_file") || requiresExternalWeights(p.variant) || chosen?.files.length===1));
 const selectedWeights=externalFiles.filter(file=>shards.includes(file.path));
 const externalReady=(!requiresExternalWeights(p.variant)||!!selectedTable||selectedWeights.length>0) &&
   selectedWeights.every(file=>!!file.sha256&&/^[a-f0-9]{64}$/i.test(file.sha256));
 const bytes=(chosen?.size??0)+(extra?.size??0)+selectedWeights.reduce((total,file)=>total+file.size,0);
 const vision=["image-text-to-text","image-to-text","visual-question-answering"].some(t=>p.pipeline===t||p.tags?.includes(t))||projectors.length>0;
 const extraReady=!p.projector||!!extra?.sha256&&/^[a-f0-9]{64}$/i.test(extra.sha256);
 const missingVision=!native&&vision&&projectors.length===0;
 const checkingPle=detectPle&&!detected;
 const unresolvedPle=detected?.failed || (detected?.plan?.required && !selectedTable);
 const disabled=p.busy||p.slotsFull||p.incomplete||!chosen||!chosen.complete||!extraReady||!externalReady||checkingPle||unresolvedPle||(p.gated&&!p.hasToken);
 return <section className="package-picker" aria-labelledby="package-title"><div className="package-heading"><div><div className="eyebrow">{t("MODELLPAKET")}</div><h2 id="package-title">{t("Modell herunterladen")}</h2></div><button className="primary" disabled={disabled} onClick={()=>p.onDownload(selectedTable?[selectedTable.path]:selectedWeights.map(file=>file.path),prepareStrata)}><Download size={16}/>{p.busy?t("Wird vorbereitet …"):t("Modellpaket herunterladen")}</button></div>{p.slotsFull&&<p className="hint">{t("Es können höchstens zwei Downloads gleichzeitig laufen.")}</p>}
  {chosen?<div className="package-compact"><b>{chosen.recommended?t("Startvorschlag"):t("Gewählt")}: {chosen.quant}</b><small>{chosen.path}</small><small>{chosen.files.length>1?t("{0} Paketdateien",[chosen.files.length]):singleModelFile}{" "}{t("· Paketgröße")}{" "}{size(bytes)}</small>{extra&&<small>{t("Vision-Zusatz:")}{" "}{extra.path}{" "}{t("· Kompatibilität ungeprüft")}</small>}</div>:<p className="package-compact-message">{variants.length?t("Bitte unter „Dateien und Optionen“ eine Modellvariante auswählen."):t("Keine eindeutige Hauptmodell-Datei erkannt.")}</p>}
  {missingVision&&<div className="alert">{t("Keine passende Vision-Zusatzdatei erkannt. Das Textpaket ist verfügbar.")}</div>}
  {chosen&&<p className="hint compact-hint">{native ? t("Natives Strata-Format. Strata prüft die benötigten Zusatzdateien beim Einrichten.")
    : verifiedCustom && chosen.complete ? t("Strata-Import unter NVIDIA CUDA geprüft.") : t("Strata-Eignung ungeprüft")}</p>}
  {chosen&&<label className="toggle-row"><input type="checkbox" checked={prepareStrata} disabled={p.busy||!strataCompatible}
    onChange={event=>setStrataProfile(event.target.checked)}/>{t("Nach dem Download als Strata-Profil einrichten")}</label>}
  {!strataCompatible&&<p className="hint">{t("Diese Modellvariante wird von Strata unter NVIDIA CUDA nicht unterstützt.")}</p>}
  {prepareStrata&&<p className="hint">{t("Strata kann dabei weitere benötigte Dateien herunterladen. Das Modell wird dabei nicht geladen.")}</p>}
  {p.incomplete&&<div className="alert">{t("Die Dateiliste ist möglicherweise unvollständig. Ein vollständiges Paket kann nicht sicher zusammengestellt werden.")}</div>}
  {checkingPle&&<p className="hint" role="status">{t("n-Gram-Dateien werden geprüft …")}</p>}
  {unresolvedPle&&<div className="alert">{t("Keine passende n-Gram-Datei konnte bestätigt werden. Prüfe die Modellkarte und importiere die Dateien manuell.")}</div>}
  {chosen&&!chosen.complete&&!checkingPle&&!unresolvedPle&&<div className="alert">{t("Modellteile oder Prüfsummen fehlen. Bitte die Dateiauswahl prüfen.")}</div>}
  {projectors.length>0&&!extraReady&&<div className="alert">{t("Bitte eine Vision-Zusatzdatei mit Prüfsumme auswählen.")}</div>}
  {!externalReady&&<div className="alert">{t("Wähle die passenden externen Gewichte unter „Dateien und Optionen“.")}</div>}
  {p.gated&&!p.hasToken&&<p className="hint compact-hint">{t("Für dieses Repository sind eine Hugging-Face-Freigabe und ein Token nötig.")}</p>}
  <p className="hint package-brief">{t("Beim automatischen Hinzufügen kann der Server kurz neu starten.")}</p>
  <button type="button" className="package-toggle" aria-expanded={expanded} aria-controls="package-details" onClick={()=>setExpanded(!expanded)}><ChevronDown size={16} className={expanded?"expanded":""}/>{" "}{t("Dateien und Optionen")}{" "}{expanded?"ausblenden":"anzeigen"}</button>
  <div id="package-details" hidden={!expanded}><p>{t("Eine Variante auswählen. Das Paket enthält alle erkannten Modellteile und, falls vorhanden, die ausgewählte Vision-Zusatzdatei.")}</p>
  {(variants.length>0||!!p.registeredVariants?.length)?<label className="field">{t("Modellvariante")}<select aria-label={t("Modellvariante")} value={p.variant} onChange={e=>{setShards([]);p.onVariant(e.target.value);}}><option value="">{t("Bitte Modellvariante auswählen")}</option>{p.registeredVariants?.map(variant=><option key={variant.main.path} value={variant.main.path}>{variant.label} · {variant.main.path}</option>)}{variants.filter(variant=>!p.registeredVariants?.some(entry=>entry.main.path===variant.path)).map(variant=>{
    const v=chosen?.path===variant.path?chosen:variant;
    return <option key={v.path} value={v.path}>{v.recommended?t("Startvorschlag · "):""}{v.quant} · {size(v.size)}{v.files.length>1?` · ${v.files.length} Teile`:""}{v.complete?"":t(" · unvollständig / ohne Prüfsumme")} · {v.path}</option>;
  })}</select></label>:<div className="alert">{t("Keine eindeutige Hauptmodell-Datei erkannt. Bitte die Modellkarte und die erweiterten Dateien prüfen.")}</div>}
  {chosen&&<div className="package-choice"><b>{chosen.recommended?t("Startvorschlag"):t("Gewählte Variante")}: {chosen.quant}</b><small>{chosen.path}</small><small>{chosen.files.length>1?t("{0} Paketdateien",[chosen.files.length]):singleModelFile} · {size(chosen.size)}{chosen.complete?t(" · SHA-256 verfügbar"):t(" · Teile oder Prüfsummen fehlen")}</small></div>}
  {chosen && chosen.files.length > 1 && <div className="package-required-files">
    <b>{t("Erkannte Pflichtdateien")}</b>
    <ul>{chosen.files.map(file => <li key={file.path}>{file.path}</li>)}</ul>
  </div>}
  {availableTables.length>1&&<label className="field">{t("n-Gram-Zusatzdatei")}
    <select value={selectedTable?.path??""} onChange={event=>setPleChoice(event.target.value)}>
      {availableTables.map(file=><option key={file.path} value={file.path}>{file.path} · {size(file.size)}</option>)}
    </select>
  </label>}
  {chosen?.recommended&&<p className="hint compact-hint">{t("Vorschlag anhand Dateiname und Dateigröße, nicht anhand einer gemessenen VRAM-Belegung. Die Kompatibilität ist nicht getestet.")}</p>}
  {projectors.length>0&&<label className="field">{t("Vision-Zusatzdatei")}<select aria-label={t("Vision-Zusatzdatei für Download")} value={p.projector} onChange={e=>p.onProjector(e.target.value)}><option value="">Text</option>{projectors.map(f=><option key={f.path} value={f.path}>{f.path} · {size(f.size)}{f.sha256?"":t(" · ohne Prüfsumme")}</option>)}</select><small>{t("Bitte anhand der Modellkarte prüfen, ob die Vision-Zusatzdatei zur gewählten Variante passt.")}</small></label>}
  {chosen&&externalFiles.length>0&&<fieldset>
    <legend>{t(native?"Optionale Strata-Zusatzdateien":"Externe GGUF-Gewichte (PLE)")}</legend>
    <p className="hint">{t("Wähle nur die in der Modellkarte für diese Variante genannten Zusatzdateien.")}</p>
    {externalFiles.map(file=><label key={file.path} className="toggle-row">
      <input type="checkbox" checked={shards.includes(file.path)} disabled={!file.sha256||p.busy}
        onChange={event=>setShards(event.target.checked?[...shards,file.path]:shards.filter(path=>path!==file.path))}/>
      {file.path} · {size(file.size)}
    </label>)}
  </fieldset>}
  {chosen&&<p className="package-total">{t("Paketgröße:")}{" "}{size(bytes)}</p>}
  <p className="hint compact-hint">{t("Bereits vorhandene Dateien werden geprüft und nicht überschrieben. Erkannte Chat- und Vision-Modelle werden nach Möglichkeit automatisch zum Server hinzugefügt; dafür kann der Server kurz neu starten, sobald der Slot frei ist. Nicht erkannte Spezialdateien oder Hinweise der Modellkarte können weitere Schritte erfordern.")}</p>
  </div>
 </section>
}
