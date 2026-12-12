import { Fragment, useEffect, useId, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Search, X } from "lucide-react";
import { getAppLanguage, t } from "./language";

export type ApiEvent = {
  time: string; endpoint: string; route?: string | null; state: "started" | "finished" | "aborted";
  protocol: "HTTP" | "HTTPS"; status: number | null; durationMs: number;
  model?: string | null; inputTokens?: number | null; outputTokens?: number | null;
  cachedInputTokens?: number | null; promptTokensPerSecond?: number | null; tokensPerSecond?: number | null;
  gpuSlot?: number | null; gpuDevice?: string | null;
  requestId?: string | null; correlationId?: string | null; startedAt?: string | null; upstreamStatus?: number | null;
  workerWaitMs?: number | null; modelLoadMs?: number | null; upstreamHeadersAtMs?: number | null; firstSseAtMs?: number | null;
  errorOrigin?: "gateway" | "upstream" | null; errorCode?: string | null; backendBuild?: string | null;
  requestedReasoning?: string | null; responseFormat?: string | null; streaming?: boolean | null; streamDone?: boolean | null;
  streamOutcome?: "completed" | "incomplete" | "failed" | "aborted" | null; method?: string | null;
  finishReason?: string | null; messageCount?: number | null; roles?: string[]; toolCalls?: number | null;
  toolResults?: number | null; unmatchedToolResults?: number | null;
};

export type ApiRequestRow = { key: string | number; event: ApiEvent };

export function apiRequestRows(events: ApiEvent[]): ApiRequestRow[] {
  const rows = new Map<string | number, ApiEvent>();
  for (const [index, event] of events.entries()) {
    const key = event.requestId?.toLowerCase() ?? index;
    const prior = rows.get(key);
    if (prior && prior.state !== "started" && event.state === "started") continue;
    rows.set(key, prior ? {...prior, ...event} : event);
  }
  return Array.from(rows, ([key, event]) => ({key, event}));
}

export function latestCompletedRequests(rows: ApiRequestRow[]): ApiRequestRow[] {
  return rows.filter(({event}) => event.state !== "started")
    .sort((left, right) => Date.parse(right.event.time) - Date.parse(left.event.time))
    .slice(0, 10);
}

const operationNames: Record<string, string> = {
  "/health": "Serverstatus prüfen", "/server-info.json": "Serverinformationen",
  "/v1/models": "Modellliste", "/v1/models/{id}": "Modelldetails", "/models": "Modellliste",
  "/v1/chat/completions": "Chat", "/chat/completions": "Chat",
  "/v1/completions": "Textgenerierung", "/completions": "Textgenerierung", "/completion": "Textgenerierung",
  "/v1/embeddings": "Embeddings", "/embeddings": "Embeddings",
  "/v1/messages": "Nachrichten", "/v1/rerank": "Reranking", "/rerank": "Reranking", "/reranking": "Reranking",
  "/v1/responses": "Responses", "/responses": "Responses",
  "/nms/models/token-preflight": "Tokenprüfung", "/tokenize": "Tokenprüfung",
  "/nms/models/preflight": "Ladeprüfung", "/nms/models/load-status": "Ladezustand",
  "/models/load": "Modell laden", "/models/unload": "Modell entladen",
  "/nms/profiles/manage": "Profilverwaltung", "/nms/profiles/context": "Profilkontext",
  "/nms/profiles/duplicate": "Profil duplizieren", "/nms/cache": "Prompt-Cache",
};
const errorNames: Record<string, string> = {
  upstream_response_parse_error: "Backend konnte die Modellausgabe nicht parsen",
  upstream_chat_template_error: "Backend konnte das Chat-Template nicht rendern",
  upstream_transport_error: "Verbindung zum Modellbackend abgebrochen",
  context_length_exceeded: "Anfrage überschreitet das aktive Kontextfenster",
};

const formatNumber = (value: number) => value.toLocaleString(getAppLanguage());
const formatMs = (value?: number | null) => value == null ? undefined : t("{0} ms", [formatNumber(value)]);
const route = (event: ApiEvent) => event.route ?? (event.endpoint === "/other" ? undefined : event.endpoint);
const method = (event: ApiEvent) => event.method === "OTHER" ? undefined : event.method;
const operation = (event: ApiEvent) => operationNames[event.route ?? ""] ?? operationNames[event.endpoint];
export function apiEventOperation(event: ApiEvent) {
  const name = operation(event);
  return name ? t(name) : route(event) ?? t("Sonstige Anfrage");
}
const localTime = (event: ApiEvent) => new Date(event.time).toLocaleTimeString(getAppLanguage());
const gpu = (event: ApiEvent) => event.gpuSlot != null
  ? t("GPU {0}", [event.gpuSlot]) + (event.gpuDevice ? ` (${event.gpuDevice})` : "") : undefined;

function outcome(event: ApiEvent) {
  if (event.state === "started") return t("gestartet");
  const status = event.status ?? t("Unbekannt");
  if (event.status != null && event.status >= 400) return t("Fehler HTTP {0}", [status]);
  if (event.streamOutcome === "aborted") return t("Stream abgebrochen (HTTP {0})", [status]);
  if (event.streamOutcome === "incomplete") return t("Modellantwort unvollständig (HTTP {0})", [status]);
  if (event.streamOutcome === "failed" || (event.errorCode && event.streamDone === false)) {
    return t("Stream fehlgeschlagen (HTTP {0})", [status]);
  }
  if (event.state === "aborted") return t("abgebrochen");
  return t(event.errorCode ? "Fehler bei der Übertragung (HTTP {0})" : "Übertragung beendet (HTTP {0})", [status]);
}

function duration(event: ApiEvent) {
  if (event.state === "started") return undefined;
  return event.durationMs >= 1000
    ? `${(event.durationMs / 1000).toLocaleString(getAppLanguage(), { maximumFractionDigits: 2 })} s`
    : formatMs(event.durationMs);
}

function modelDetails(event: ApiEvent) {
  return [gpu(event), event.model,
    event.inputTokens == null ? undefined : t("{0} Eingabe-Token", [formatNumber(event.inputTokens)]),
    event.outputTokens == null ? undefined : t("{0} Ausgabe-Token", [formatNumber(event.outputTokens)]),
  ].filter(Boolean).join(" · ");
}

export function apiEventText(event: ApiEvent) {
  return [localTime(event), apiEventOperation(event), event.protocol,
    outcome(event), duration(event), modelDetails(event),
  ].filter(Boolean).join(" · ");
}

function streamOutcome(event: ApiEvent) {
  if (event.streamOutcome) return t({
    completed: "Erfolgreich beendet", incomplete: "Modellantwort unvollständig", failed: "Fehlgeschlagen", aborted: "Abgebrochen",
  }[event.streamOutcome]);
  if (event.streamDone == null) return undefined;
  if (event.streamDone) return t("Erfolgreich beendet");
  return t(event.errorCode || event.state === "aborted" ? "Fehlgeschlagen" : "Fehlt");
}

function ApiLogEntry({ event, open }: { event: ApiEvent; open: boolean }) {
  const [copy, setCopy] = useState<"idle" | "copied" | "failed">("idle");
  const path = route(event);
  const elapsed = duration(event);
  const request = [method(event), path].filter(Boolean).join(" ");
  const error = event.errorCode && errorNames[event.errorCode];
  const name = operation(event);
  const metadata = [name ? t(name) : undefined, modelDetails(event)].filter(Boolean).join(" · ");
  const stateError = event.state === "aborted" || !!event.errorCode || (event.status ?? 0) >= 400;
  const groups = [
    ["Anfrage", [
      ["Korrelations-ID", event.correlationId], ["Start (UTC)", event.startedAt],
      [event.state === "started" ? "Zeit (UTC)" : "Ende (UTC)", event.time],
      ["Angefordertes Reasoning", event.requestedReasoning], ["Antwortformat", event.responseFormat],
    ]],
    ["Verarbeitung", [
      ["Dauer", event.state === "started" ? undefined : formatMs(event.durationMs)],
      ["Wartezeit auf GPU-Platz", formatMs(event.workerWaitMs)], ["Modellladezeit", formatMs(event.modelLoadMs)],
      ["Zeit bis Backend-Header", formatMs(event.upstreamHeadersAtMs)], ["Zeit bis erstes SSE-Ereignis", formatMs(event.firstSseAtMs)],
      ["Wiederverwendete Eingabe-Token", event.cachedInputTokens],
      ["Promptverarbeitung", event.promptTokensPerSecond == null ? undefined : t("{0} Tok/s", [formatNumber(event.promptTokensPerSecond)])],
      ["Ausgabe", event.tokensPerSecond == null ? undefined : t("{0} Tok/s", [formatNumber(event.tokensPerSecond)])],
      ["llama.cpp-Build", event.backendBuild],
    ]],
    ["Antwort und Fehler", [
      ["HTTP-Status", event.status], ["HTTP-Status des Backends", event.upstreamStatus],
      ["Stream-Ausgang", streamOutcome(event)], ["Abschlussgrund", event.finishReason],
      ["Fehlerquelle", event.errorOrigin === "upstream" ? t("Modellbackend") : event.errorOrigin === "gateway" ? "NMS Gateway" : undefined],
      ["Fehlercode", event.errorCode],
    ]],
    ["Nachrichten und Werkzeuge", [
      ["Nachrichtenanzahl", event.messageCount], ["Nachrichtenrollen", event.roles?.join(" → ")],
      ["Tool-Aufrufe", event.toolCalls], ["Tool-Ergebnisse", event.toolResults],
      ["Tool-Ergebnisse ohne Zuordnung", event.unmatchedToolResults],
    ]],
  ] as const;
  return <article className="api-log-entry">
    <div className="api-log-summary">
      <time dateTime={event.time}>{localTime(event)}</time>
      <code>{path ? request : [method(event), t("Sonstige Anfrage")].filter(Boolean).join(" · ")}</code>
      <span>{event.protocol}</span>
      <span className="api-log-result" data-error={stateError || undefined}>{outcome(event)}</span>
      {elapsed && <span>{elapsed}</span>}
    </div>
    {(metadata || error) && <div className="api-log-meta">{[metadata, error ? t(error) : undefined].filter(Boolean).join(" · ")}</div>}
    {event.requestId && (event.state !== "started" || open) && <details open={open || undefined}>
      <summary>{t("Anfragedetails")}</summary>
      <div className="api-log-details">
        <div className="activity-request-id">
          <strong>{t("Request-ID")}</strong><code>{event.requestId}</code>
          <button type="button" className="text-button" onClick={() => void invoke("copy_request_id", { requestId: event.requestId }).then(
            () => setCopy("copied"), () => setCopy("failed"),
          )}>{t("Anfrage-ID kopieren")}</button>
          {copy !== "idle" && <span role="status">{t(copy === "copied" ? "Kopiert" : "Kopieren fehlgeschlagen.")}</span>}
        </div>
        {groups.map(([heading, fields]) => {
          const visible = fields.filter(([, value]) => value != null && value !== "");
          return visible.length > 0 && <section key={heading}>
            <h4>{t(heading)}</h4><dl>{visible.map(([label, value]) =>
              <Fragment key={label}><dt>{t(label)}</dt><dd>{value}</dd></Fragment>,
            )}</dl>
          </section>;
        })}
      </div>
    </details>}
  </article>;
}

const fullRequestId = /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i;

export function ApiRequestLog({ events, serverRoot, initialQuery = "" }: { events: ApiEvent[]; serverRoot: string; initialQuery?: string }) {
  const [query, setQuery] = useState(initialQuery);
  const inputRef = useRef<HTMLInputElement>(null);
  const inputId = useId();
  const requestId = query.trim().toLowerCase();
  const exact = fullRequestId.test(requestId);
  const recent = requestId ? events.filter(event => event.requestId?.toLowerCase().includes(requestId)) : events;
  const finished = exact ? recent.find(event => event.state !== "started") : undefined;
  const searchArchive = exact && !finished && !!serverRoot;
  const [lookup, setLookup] = useState<{ id: string; root: string; entries: ApiEvent[]; error?: boolean }>();
  useEffect(() => {
    if (!searchArchive) return;
    let active = true;
    void invoke<ApiEvent[]>("api_activity", { serverRoot, requestId }).then(
      entries => { if (active) setLookup({ id: requestId, root: serverRoot, entries }); },
      () => { if (active) setLookup({ id: requestId, root: serverRoot, entries: [], error: true }); },
    );
    return () => { active = false; };
  }, [requestId, searchArchive, serverRoot]);
  const result = searchArchive && lookup?.id === requestId && lookup.root === serverRoot ? lookup : undefined;
  const rows = finished ? [finished] : result?.entries.length ? result.entries : recent;
  const empty = requestId ? result?.error ? t("Anfragesuche fehlgeschlagen.")
    : searchArchive && !result ? t("Anfrage wird gesucht …") : t("Keine Anfrage mit dieser ID gefunden.")
    : t("Keine API-Anfragen aufgezeichnet.");
  return <>
    <h2>{t("API-Anfragen")}</h2>
    <div className="activity-filter activity-request-search">
      <label htmlFor={inputId}>{t("Anfrage-ID suchen")}</label>
      <div className="activity-request-input">
        <Search size={16} aria-hidden="true" />
        <input ref={inputRef} id={inputId} type="search" value={query} onChange={event => setQuery(event.target.value)}
          maxLength={36} spellCheck={false} autoComplete="off" />
        {query && <button type="button" className="icon-button" aria-label={t("Suche leeren")} title={t("Suche leeren")}
          onClick={() => { setQuery(""); inputRef.current?.focus(); }}><X size={15} aria-hidden="true" /></button>}
      </div>
    </div>
    <div className="log api-request-log">{rows.length ? rows.map((event, index) =>
      <ApiLogEntry key={event.requestId ? `${event.requestId}-${event.state}` : index} event={event} open={exact} />,
    ) : <div role={result?.error ? "alert" : "status"}>{empty}</div>}</div>
  </>;
}
