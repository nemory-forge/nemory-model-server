import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { LoaderCircle } from "lucide-react";
import { errorText, getAppLanguage, t } from "./language";
import type { ProfileSettings } from "./ModelSettingsDialog";
import { ToggleSwitch } from "./ToggleSwitch";

type Preset = {
  id: "compact" | "balanced" | "long";
  context: number;
  q8: boolean;
  placement: "cpu" | "gpu" | "automatic" | "shared";
  needsRecheck: boolean;
  ramMiB: number;
  vramMiB: number | null;
  devices?:{device:string;used:number;shared:boolean}[];
};
type PresetResult = {
  state: "ready" | "no_fit" | "model_missing" | "runtime_missing" | "unavailable";
  presets: Preset[];
};

const names = { compact:"Kompakt", balanced:"Ausgewogen", long:"Mehr Kontext" };
const placements = {
  cpu:"CPU-Laden",
  gpu:"GPU-Speicher berücksichtigt",
  automatic:"GPU + RAM",
  shared:"Gemeinsamer RAM",
};
const emptyMessages = {
  no_fit:"Mit diesen Speichergrenzen wurde kein passender Vorschlag gefunden.",
  model_missing:"Die Modelldatei fehlt.",
  runtime_missing:"Für diese GPU-Laufzeit fehlt das llama.cpp-Schätzwerkzeug.",
  unavailable:"Für diese Kombination konnte llama.cpp den Speicherbedarf nicht verlässlich schätzen.",
};

export function ProfilePresets({ serverRoot, id, draft, busy, defaultGpuSlot=1, onApply }: {
  serverRoot: string;
  id: string;
  draft: ProfileSettings;
  busy: boolean;
  defaultGpuSlot?: number;
  onApply: (change: Partial<ProfileSettings>) => void;
}) {
  const [enabled, setEnabled] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [response, setResponse] = useState<{key:string; result?:PresetResult; error?:string} | null>(null);
  const inputs = JSON.stringify({
    gpuSlot:draft.gpuSlot ?? defaultGpuSlot, gpuLayers:draft.gpuLayers, gpuSplit:draft.gpuSplit,
    fitTargetMib:draft.fitTargetMib, ramBudgetMib:draft.ramBudgetMib,
    cacheTypeK:draft.cacheTypeK, cacheTypeV:draft.cacheTypeV, flashAttention:draft.flashAttention,
    loadMode:draft.loadMode, projector:draft.projector, tuning:draft.tuning,
  });
  const key = JSON.stringify([serverRoot, id, inputs, refresh]);
  const current = response?.key === key ? response : null;
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    const timer = setTimeout(() => {
      void invoke<PresetResult>("suggest_profile_presets", {serverRoot, id, draft:JSON.parse(inputs)}).then(
        result => { if (active) setResponse({key, result}); },
        error => { if (active) setResponse({key, error:errorText(error, getAppLanguage())}); },
      );
    }, 180);
    return () => { active = false; clearTimeout(timer); };
  }, [enabled, id, inputs, key, serverRoot]);

  const result = current?.result;
  const configuredQ8 = draft.cacheTypeK === "q8_0" && draft.cacheTypeV === "q8_0";
  const count = new Intl.NumberFormat(getAppLanguage());
  const gib = new Intl.NumberFormat(getAppLanguage(), {maximumFractionDigits:1});
  const memory = (mib: number) => gib.format(Math.ceil(mib / 102.4) / 10);
  return <section className="profile-preset-panel">
    <ToggleSwitch label={t("Hardware-Empfehlungen")} checked={enabled} disabled={busy} onChange={checked => {
      setResponse(null);
      setEnabled(checked);
    }} />
    {enabled && <>
      <p className="hint">{t("Vorschläge für dieses Modell und den aktuellen GPU-Betriebsmodus. Übernehmen ändert den Entwurf. Speichern übernimmt das Profil.")}</p>
      {!current && <p className="badge-progress" role="status"><LoaderCircle size={14} aria-hidden="true"/>{t("Hardware-Empfehlungen werden berechnet …")}</p>}
      {current?.error && <p className="hint" role="status">{current.error}</p>}
      {result && result.state !== "ready" && <p className="hint" role="status">{t(emptyMessages[result.state])}</p>}
      {result?.presets.map(preset => {
        const applied = draft.context === preset.context && (!preset.q8 ||
          (draft.cacheTypeK === "q8_0" && draft.cacheTypeV === "q8_0" && draft.flashAttention === "on"));
        return <div className="profile-preset-option" key={preset.id}>
          <div>
            <b>{t(names[preset.id])}</b>
            <small>{t("{0} Token", [count.format(preset.context)])} · {t(preset.q8 || configuredQ8 ? "Q8-Kontextspeicher" : "Kontextspeicher wie eingestellt")} · {t(placements[preset.placement])}</small>
            <small>{t("Geschätzt: {0} GiB RAM", [memory(preset.ramMiB)])}{preset.vramMiB != null && preset.vramMiB > 0 &&
              <> · {t("{0} GiB VRAM", [memory(preset.vramMiB)])}</>}</small>
            {!!preset.devices?.length && <small>{preset.devices.map(device=>
              device.device+" · "+t(device.shared?"{0} GiB gemeinsamer RAM":"{0} GiB VRAM",[memory(device.used)])).join(" / ")}</small>}
            {preset.needsRecheck && <small className="preset-recheck">{t("Aktuell wenig freier Speicher. Beim Laden wird erneut geprüft.")}</small>}
          </div>
          <button type="button" className="button" disabled={busy || applied} aria-label={t("{0} übernehmen", [t(names[preset.id])])}
            onClick={() => onApply({context:preset.context, ...(preset.q8 && {
              cacheTypeK:"q8_0", cacheTypeV:"q8_0", flashAttention:"on",
            })})}>{t(applied ? "Im Entwurf" : "Übernehmen")}</button>
        </div>;
      })}
      {current && <button type="button" className="text-button preset-refresh" disabled={busy}
        onClick={() => setRefresh(previous => previous + 1)}>{t("Neu berechnen")}</button>}
    </>}
  </section>;
}
