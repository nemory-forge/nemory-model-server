import { english } from "./english";
import diagnostics from "./diagnostics.en.json";

export type AppLanguage = "de" | "en";
const languageKey = "nmsAppLanguage";
const labels: Record<string, string> = { ...english, ...diagnostics };
const englishLabels = new Set(Object.values(labels));

export function hasAppLanguage() {
  const saved = localStorage.getItem(languageKey);
  return saved === "de" || saved === "en";
}
export function getAppLanguage(): AppLanguage {
  return localStorage.getItem(languageKey) === "en" ? "en" : "de";
}
export function saveAppLanguage(language: AppLanguage) {
  localStorage.setItem(languageKey, language);
}
export function changeDocumentLanguage(language: AppLanguage) {
  document.documentElement.lang = language;
}
export function t(german: string, values?: readonly unknown[]): string {
  const text = getAppLanguage() === "en" && Object.prototype.hasOwnProperty.call(labels, german)
    ? labels[german] : german;
  return values ? text.replace(/\{(\d+)\}/g, (match, index: string) => {
    const value = values[Number(index)];
    return value === undefined ? match : String(value);
  }) : text;
}

const prefixes = Object.entries(diagnostics)
  .filter(([key]) => key.endsWith(":"))
  .sort(([first], [second]) => second.length - first.length);
const win32: Record<string, string> = {
  "2": "The file could not be found.",
  "3": "The folder could not be found.",
  "5": "Windows denied access. Check the folder permissions.",
  "32": "A file is in use. Close the other program and try again.",
  "80": "The file already exists.",
  "87": "Windows rejected an invalid argument.",
  "112": "There is not enough disk space.",
  "145": "The folder is not empty.",
  "183": "The file or folder already exists.",
  "267": "The folder path is invalid.",
  "1223": "The Windows permission request was cancelled.",
};

function explain(message: string): string | null {
  if (Object.prototype.hasOwnProperty.call(labels, message)) return labels[message];
  if (englishLabels.has(message)) return message;
  const port = message.match(/^Port (\d+) ist durch (.+) \(PID (\d+)\) belegt und gehört nicht zu dieser Servereinrichtung\.$/);
  if (port) return "Port " + port[1] + " is in use by " + port[2] + " (PID " + port[3] + "), which belongs to another setup.";
  const setup = message.match(/^Ersteinrichtung fehlgeschlagen: (.*)\. Der neu angelegte Serverordner kann unvollständig sein: (.+)$/);
  if (setup) return "Initial setup failed: " + (explain(setup[1]) ?? setup[1]) + " The new server folder may be incomplete: " + setup[2];
  const sharedRam = message.match(/^Zu wenig gemeinsamer RAM: geschätzt (\d+) MiB, frei (\d+) MiB, Windows-Reserve (\d+) MiB\.$/);
  if (sharedRam) return "Not enough shared RAM. Estimated: " + sharedRam[1] + " MiB, free: " + sharedRam[2] + " MiB, Windows reserve: " + sharedRam[3] + " MiB.";
  const loadRam = message.match(/^Zu wenig RAM zum Laden: geschätzt (\d+) MiB \((\d+) MiB Hostbedarf \+ (\d+) MiB Ladepuffer\), frei (\d+) MiB, Windows-Reserve (\d+) MiB\.$/);
  if (loadRam) return "Not enough RAM to load. Estimated: " + loadRam[1] + " MiB (" + loadRam[2] +
    " MiB host memory + " + loadRam[3] + " MiB loading allowance), free: " + loadRam[4] + " MiB, Windows reserve: " + loadRam[5] + " MiB.";
  const ramBudget = message.match(/^RAM-Budget überschritten: geschätzt (\d+) MiB, Budget (\d+) MiB\.$/);
  if (ramBudget) return "Estimated RAM use is " + ramBudget[1] + " MiB. The profile budget is " + ramBudget[2] + " MiB.";
  const availableRam = message.match(/^Zu wenig freier RAM: geschätzt (\d+) MiB, aktuell frei (\d+) MiB\.$/);
  if (availableRam) return "Estimated RAM use is " + availableRam[1] + " MiB. Currently available: " + availableRam[2] + " MiB.";
  const gpuLayers = message.match(/^(\d+\/\d+) Modellschichten auf der GPU geladen$/);
  if (gpuLayers) return "Model layers loaded on GPU: " + gpuLayers[1];
  const context = message.match(/^Geladener Kontext: (\d+) Token$/);
  if (context) return "Loaded context: " + context[1] + " tokens";
  if (message.startsWith("Startprofil übersprungen: ")) {
    const reason = message.slice("Startprofil übersprungen: ".length);
    return "Startup profile skipped. " + (explain(reason) ?? reason);
  }
  const pending = message.match(/^Dateien geprüft; Servereinrichtung ausstehend: (.+)$/s);
  if(pending)return "Files verified. Setup pending: " + (explain(pending[1]) ?? pending[1]);
  const missingFile = message.match(/^Für die Einrichtung fehlt eine lokale Paketdatei: (.+)$/);
  if(missingFile)return "A local package file is missing: " + missingFile[1];
  const mismatchedShard = message.match(/^GGUF-Metadaten von (.+) passen nicht zu den übrigen Modellteilen\.$/);
  if(mismatchedShard)return "The GGUF metadata of " + mismatchedShard[1] + " does not match the other model shards.";
  const hubAccess = message.match(/^(?:Hugging Face meldet|Dateiliste nicht verfügbar:|Download abgelehnt:) HTTP (401|403)\. Bitte Repository-Freigabe und Hugging-Face-Token prüfen\.$/);
  if(hubAccess)return "Hugging Face denied access (HTTP " + hubAccess[1] + "). Check the repository access and Hugging Face token.";
  const freeSpace = message.match(/^Zu wenig freier Speicherplatz im Serverordner: benötigt werden mindestens ([\d.]+) GiB\.$/);
  if (freeSpace) return "Not enough free space in the server folder. At least " + freeSpace[1] + " GiB is required.";
  const webview = message.match(/^Die WebView2-Einrichtung ist fehlgeschlagen \(Code ([^)]+)\)\.$/);
  if (webview) return "WebView2 setup failed (code " + webview[1] + ").";
  const httpStatus = message.match(/\bHTTP (\d{3})\b/)?.[1];
  if (httpStatus) return "The request failed (HTTP " + httpStatus + "). Technical details: " + message;
  for (const [german, english] of prefixes) {
    if (!message.startsWith(german + " ")) continue;
    const details = message.slice(german.length).trim();
    return english + " " + (explain(details) ?? details);
  }
  const windowsCode = message.match(/\(os error (\d+)\)$/i)?.[1];
  if (windowsCode && win32[windowsCode]) return win32[windowsCode] + " (Windows " + windowsCode + ")";
  return null;
}

export function errorText(error: unknown, language = getAppLanguage()): string {
  const message = (error instanceof Error ? error.message : String(error)).replace(/^Error:\s*/, "").trim();
  if (!message || language === "de") return message;
  return explain(message) ?? "The operation failed. Technical details: " + message;
}
