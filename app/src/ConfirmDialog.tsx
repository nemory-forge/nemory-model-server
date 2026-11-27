import { t } from "./language";
import { useEffect, useRef } from "react";
import { AlertTriangle, X } from "lucide-react";

type Props={title:string;message:string;confirmLabel:string;onAnswer:(accepted:boolean)=>void};
export function ConfirmDialog({title,message,confirmLabel,onAnswer}:Props){
 const ref=useRef<HTMLDialogElement>(null);
 useEffect(()=>{const previous=document.activeElement instanceof HTMLElement?document.activeElement:null;const dialog=ref.current;if(dialog){if(typeof dialog.showModal==="function")dialog.showModal();else dialog.setAttribute("open","")}return()=>{if(dialog?.open&&typeof dialog.close==="function")dialog.close();previous?.focus()}},[]);
 return <dialog ref={ref} className="confirm-modal" aria-labelledby="confirm-title" aria-describedby="confirm-message" onCancel={e=>{e.preventDefault();onAnswer(false)}}>
  <div className="modal-head"><div className="modal-title-icon"><AlertTriangle size={19}/></div><h2 id="confirm-title">{title}</h2><button type="button" className="icon-button modal-close" aria-label={t("Dialog schließen")} onClick={()=>onAnswer(false)}><X size={19}/></button></div>
  <div className="confirm-content" id="confirm-message">{message}</div>
  <div className="modal-actions"><span/><button type="button" className="button" onClick={()=>onAnswer(false)} autoFocus>{t("Abbrechen")}</button><button type="button" className="primary" onClick={()=>onAnswer(true)}>{confirmLabel}</button></div>
 </dialog>;
}
