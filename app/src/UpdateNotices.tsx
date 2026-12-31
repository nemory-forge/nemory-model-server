import { t } from "./language";
import { useState } from "react";
import { StatusToast } from "./StatusToast";
import type { RuntimeUpdate, StrataUpdate } from "./UpdateSettings";

const ignoredUpdatesKey = "nmsIgnoredUpdates";

function readIgnoredUpdates(): string[] {
  try {
    const raw = localStorage.getItem(ignoredUpdatesKey);
    const saved: unknown = raw === null ? null : JSON.parse(raw);
    if (Array.isArray(saved)) return saved.filter((value): value is string => typeof value === "string");
  } catch {
    // Older installations may only have the original single-version setting.
  }
  const legacyVersion = localStorage.getItem("nmsIgnoredUpdateVersion");
  return legacyVersion ? ["app:" + legacyVersion] : [];
}

export function UpdateNotices({ appVersion, runtime, strata, appReminder, runtimeReminder, strataReminder }: {
  appVersion: string | null;
  runtime: RuntimeUpdate | null;
  strata: StrataUpdate | null;
  appReminder: number;
  runtimeReminder: number;
  strataReminder: number;
}) {
  const [ignored, setIgnored] = useState(readIgnoredUpdates);
  const offers: { id: string; message: string; reminder: number }[] = [];
  if (appVersion) offers.push({
    id: "app:" + appVersion,
    message: "Nemory Model Server " + appVersion + t(" ist verfügbar."),
    reminder: appReminder,
  });
  if (!runtime?.runtimeMissing && runtime?.updateAvailable === true) offers.push({
    id: "llama:b" + runtime.latestBuild,
    message: "llama.cpp b" + runtime.latestBuild + t(" ist verfügbar."),
    reminder: runtimeReminder,
  });
  if (!runtime?.runtimeMissing && runtime?.cudaUpdateAvailable === true) offers.push({
    id: "cuda:" + runtime.cudaDigest,
    message: t("Ein Update für CUDA 12.4 ist verfügbar."),
    reminder: runtimeReminder,
  });

  if (runtime?.vulkan && !runtime.vulkan.runtimeMissing && runtime.vulkan.updateAvailable) offers.push({
    id: "vulkan:b" + runtime.vulkan.latestBuild,
    message: t("Ein Update für AMD/Vulkan ist verfügbar."),
    reminder: runtimeReminder,
  });
  if (strata?.installed && strata.updateAvailable && !strata.repairRequired) offers.push({
    id: ["strata",strata.controlVersion,strata.engineVersion,strata.qwen4Version,...(strata.glimmerVersion ? [strata.glimmerVersion] : [])].join(":"),
    message: t("Ein Update für Strata ist verfügbar."),
    reminder: strataReminder,
  });

  return offers.filter(offer => !ignored.includes(offer.id)).map(offer => (
    <StatusToast key={offer.id + ":" + offer.reminder} tone="warning" message={offer.message}>
      <button type="button" className="update-toast-action" onClick={() => {
        const next = [...ignored, offer.id];
        localStorage.setItem(ignoredUpdatesKey, JSON.stringify(next));
        setIgnored(next);
      }}>{t("Für diese Version nicht mehr anzeigen")}</button>
    </StatusToast>
  ));
}
