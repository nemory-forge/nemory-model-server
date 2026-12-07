import { t } from "./language";
import { useState } from "react";
import { ChevronDown, Download } from "lucide-react";
import { isExternalWeightFile, modelVariants, projectorFiles, requiresExternalWeights, type CatalogFile } from "./catalog";
type Props={files:CatalogFile[];pipeline:string|null;tags:string[]|null;incomplete:boolean;gated:boolean;hasToken:boolean;busy:boolean;slotsFull?:boolean;variant:string;projector:string;onVariant:(v:string)=>void;onProjector:(v:string)=>void;onDownload:(externalWeights:string[])=>void};
const size=(n:number)=>`${(n/1024**3).toFixed(2)} GiB`;
export function ModelPackagePicker(p:Props){
 const [expanded,setExpanded]=useState(false);
 const [shards,setShards]=useState<string[]>([]);
 const variants=modelVariants(p.files),projectors=projectorFiles(p.files,p.variant||undefined),chosen=variants.find(v=>v.path===p.variant),extra=projectors.find(f=>f.path===p.projector);
 const externalFiles=p.files.filter(file=>isExternalWeightFile(file.path) && !chosen?.files.some(part=>part.path===file.path));
 const selectedWeights=externalFiles.filter(file=>shards.includes(file.path));
 const externalReady=(!requiresExternalWeights(p.variant)||selectedWeights.length>0) &&
   selectedWeights.every(file=>!!file.sha256&&/^[a-f0-9]{64}$/i.test(file.sha256));
 const bytes=(chosen?.size??0)+(extra?.size??0)+selectedWeights.reduce((total,file)=>total+file.size,0);
 const vision=["image-text-to-text","image-to-text","visual-question-answering"].some(t=>p.pipeline===t||p.tags?.includes(t))||projectors.length>0;
 const extraReady=!projectors.length||!!extra?.sha256&&/^[a-f0-9]{64}$/i.test(extra.sha256);
 const missingVision=vision&&projectors.length===0;
 const disabled=p.busy||p.slotsFull||p.incomplete||!chosen||!chosen.complete||!extraReady||!externalReady||missingVision||(p.gated&&!p.hasToken);
 return <section className="package-picker" aria-labelledby="package-title"><div className="package-heading"><div><div className="eyebrow">{t("MODELLPAKET")}</div><h2 id="package-title">{t("Modell herunterladen")}</h2></div><button className="primary" disabled={disabled} onClick={()=>p.onDownload(selectedWeights.map(file=>file.path))}><Download size={16}/>{p.busy?t("Wird vorbereitet …"):t("Modellpaket herunterladen")}</button></div>{p.slotsFull&&<p className="hint">{t("Es können höchstens zwei Downloads gleichzeitig laufen.")}</p>}
  {chosen?<div className="package-compact"><b>{chosen.recommended?t("Startvorschlag"):t("Gewählt")}: {chosen.quant}</b><small>{chosen.path}</small><small>{chosen.files.length>1?`${chosen.files.length} Modellteile`:t("Eine Modell-GGUF")}{" "}{t("· Paketgröße")}{" "}{size(bytes)}</small>{extra&&<small>{t("Vision-Zusatz:")}{" "}{extra.path}{" "}{t("· Kompatibilität ungeprüft")}</small>}</div>:<p className="package-compact-message">{variants.length?t("Bitte unter „Dateien und Optionen“ eine Modellvariante auswählen."):t("Keine eindeutige Hauptmodell-Datei erkannt.")}</p>}
  {missingVision&&<div className="alert">{t("Vision ist angegeben, aber im Repository wurde keine mmproj-Datei erkannt. Die benötigten Dateien lassen sich nicht sicher automatisch bestimmen; bitte die Modellkarte prüfen.")}</div>}
  {p.incomplete&&<div className="alert">{t("Die Dateiliste ist möglicherweise unvollständig. Ein vollständiges Paket kann nicht sicher zusammengestellt werden.")}</div>}
  {chosen&&!chosen.complete&&<div className="alert">{t("Modellteile oder Prüfsummen fehlen. Bitte die Dateiauswahl prüfen.")}</div>}
  {projectors.length>0&&!extraReady&&<div className="alert">{t("Bitte eine Vision-Zusatzdatei mit Prüfsumme auswählen.")}</div>}
  {!externalReady&&<div className="alert">{t("Wähle die passenden externen Gewichte unter „Dateien und Optionen“.")}</div>}
  {p.gated&&!p.hasToken&&<p className="hint compact-hint">{t("Für dieses Repository sind eine Hugging-Face-Freigabe und ein Token nötig.")}</p>}
  <p className="hint package-brief">{t("Beim automatischen Hinzufügen kann der Server kurz neu starten.")}</p>
  <button type="button" className="package-toggle" aria-expanded={expanded} aria-controls="package-details" onClick={()=>setExpanded(!expanded)}><ChevronDown size={16} className={expanded?"expanded":""}/>{" "}{t("Dateien und Optionen")}{" "}{expanded?"ausblenden":"anzeigen"}</button>
  <div id="package-details" hidden={!expanded}><p>{t("Eine Variante auswählen. Das Paket enthält alle erkannten Modellteile und, falls vorhanden, die ausgewählte Vision-Zusatzdatei.")}</p>
  {variants.length>0?<label className="field">{t("Modellvariante")}<select aria-label={t("Modellvariante")} value={p.variant} onChange={e=>{setShards([]);p.onVariant(e.target.value);}}><option value="">{t("Bitte Modellvariante auswählen")}</option>{variants.map(v=><option key={v.path} value={v.path}>{v.recommended?t("Startvorschlag · "):""}{v.quant} · {size(v.size)}{v.files.length>1?` · ${v.files.length} Teile`:""}{v.complete?"":t(" · unvollständig / ohne Prüfsumme")} · {v.path}</option>)}</select></label>:<div className="alert">{t("Keine eindeutige Hauptmodell-Datei erkannt. Bitte die Modellkarte und die erweiterten Dateien prüfen.")}</div>}
  {chosen&&<div className="package-choice"><b>{chosen.recommended?t("Startvorschlag"):t("Gewählte Variante")}: {chosen.quant}</b><small>{chosen.path}</small><small>{chosen.files.length>1?`${chosen.files.length} Modellteile`:t("Eine Modell-GGUF")} · {size(chosen.size)}{chosen.complete?t(" · SHA-256 verfügbar"):t(" · Teile oder Prüfsummen fehlen")}</small></div>}
  {chosen?.recommended&&<p className="hint compact-hint">{t("Vorschlag anhand Dateiname und Dateigröße, nicht anhand einer gemessenen VRAM-Belegung. Die Kompatibilität ist nicht getestet.")}</p>}
  {projectors.length>0&&<label className="field">{t("Vision-Zusatzdatei")}<select aria-label={t("Vision-Zusatzdatei für Download")} value={p.projector} onChange={e=>p.onProjector(e.target.value)}><option value="">{t("Bitte auswählen")}</option>{projectors.map(f=><option key={f.path} value={f.path}>{f.path} · {size(f.size)}{f.sha256?"":t(" · ohne Prüfsumme")}</option>)}</select><small>{t("Ein Vorschlag aus demselben Modellordner ist vorausgewählt. Bitte anhand der Modellkarte prüfen, ob er zur gewählten Variante passt; der Download beweist die Kompatibilität nicht.")}</small></label>}
  {chosen&&externalFiles.length>0&&<fieldset>
    <legend>{t("Externe GGUF-Gewichte (PLE)")}</legend>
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
