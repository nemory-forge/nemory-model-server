import { useEffect, useRef, useState } from "react";
import { KeyRound, X } from "lucide-react";
import { errorText, t } from "./language";

type Props = {
  name: string;
  profileManagement: boolean;
  advancedProfileManagement: boolean;
  onClose: () => void;
  onSave: (allowed: boolean, advanced: boolean) => Promise<void>;
};

export function ApiKeySettingsDialog({name,profileManagement,advancedProfileManagement,onClose,onSave}:Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const [allowed,setAllowed] = useState(profileManagement);
  const [advanced,setAdvanced] = useState(advancedProfileManagement);
  const [saving,setSaving] = useState(false);
  const [error,setError] = useState("");

  useEffect(()=>{
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const dialog = ref.current;
    if (typeof dialog?.showModal === "function") dialog.showModal();
    else dialog?.setAttribute("open","");
    return ()=>{
      if (dialog?.open && typeof dialog.close === "function") dialog.close();
      previous?.focus();
    };
  },[]);

  const save = async () => {
    if (saving) return;
    if (allowed === profileManagement && advanced === advancedProfileManagement) { onClose(); return; }
    setSaving(true);
    setError("");
    try {
      await onSave(allowed,advanced);
      onClose();
    } catch (failure) {
      setError(errorText(failure));
      setSaving(false);
    }
  };

  return <dialog ref={ref} className="confirm-modal" aria-labelledby="api-key-settings-title"
    onCancel={event=>{event.preventDefault();if(!saving)onClose();}}>
    <div className="modal-head">
      <div className="modal-title-icon"><KeyRound size={19}/></div>
      <h2 id="api-key-settings-title">{t("Schlüssel bearbeiten")}</h2>
      <button type="button" className="icon-button modal-close" aria-label={t("Dialog schließen")}
        disabled={saving} onClick={onClose}><X size={19}/></button>
    </div>
    <form onSubmit={event=>{event.preventDefault();void save();}}>
      <div className="confirm-content">
        <p className="api-key-settings-name">{name}</p>
        <label className="profile-management-key">
          <input type="checkbox" role="switch" checked={allowed} disabled={saving}
            onChange={event=>setAllowed(event.target.checked)} aria-describedby="profile-management-help"/>
          {t("Profilverwaltung erlauben")}
        </label>
        <p id="profile-management-help" className="hint">{t("Erlaubt diesem Schlüssel, über HTTPS die Kontextgröße eines Modellprofils zu speichern oder beim Laden einmalig zu überschreiben.")}</p>
        <label className="profile-management-key">
          <input type="checkbox" role="switch" checked={advanced} disabled={saving}
            onChange={event=>setAdvanced(event.target.checked)} aria-describedby="advanced-profile-management-help"/>
          {t("Erweiterte Profilverwaltung erlauben")}
        </label>
        <p id="advanced-profile-management-help" className="hint">{t("Erlaubt diesem Schlüssel, über HTTPS Profile zu ändern oder zu kopieren, Ladeoptionen zu setzen und den SSD-Cache zu verwalten.")}</p>
        {error && <div role="alert" className="alert">{error}</div>}
      </div>
      <div className="modal-actions">
        <span/>
        <button type="button" className="button" onClick={onClose} disabled={saving} autoFocus>{t("Abbrechen")}</button>
        <button type="submit" className="primary" disabled={saving}>{t("Speichern")}</button>
      </div>
    </form>
  </dialog>;
}
