import { useMemo } from "react";
import { ChevronRight } from "lucide-react";
import { apiEventOperation, apiRequestRows, latestCompletedRequests, type ApiEvent, type ApiRequestRow } from "./ApiRequestLog";
import { getAppLanguage, t } from "./language";

function requestStatus(event: ApiEvent) {
  if (event.state === "started") return {label: t("Läuft"), tone: "active"};
  if (event.state === "aborted" || event.streamOutcome === "aborted") return {label: t("Abgebrochen"), tone: "error"};
  if (event.streamOutcome === "incomplete") return {label: t("Unvollständig"), tone: "error"};
  if (event.errorCode || (event.status ?? 0) >= 400 || event.streamOutcome === "failed") {
    return {label: t("Fehlgeschlagen"), tone: "error"};
  }
  return {label: t("Erfolgreich beendet"), tone: "success"};
}

const requestStart = (event: ApiEvent) => Date.parse(event.startedAt ?? event.time);

function RequestTable({ rows, onOpen, title }: {
  rows: ApiRequestRow[];
  onOpen: (requestId: string) => void;
  title: string;
}) {
  const count = new Intl.NumberFormat(getAppLanguage());
  const decimal = new Intl.NumberFormat(getAppLanguage(), { maximumFractionDigits: 1 });
  const clock = new Intl.DateTimeFormat(getAppLanguage(), { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const tokens = (value?: number | null) => value == null ? "—" : count.format(value);
  return <div className="monitor-request-scroll">
    <table className="monitor-request-table" aria-label={title}>
      <thead><tr>
        <th scope="col">{t("Beginn")}</th>
        <th scope="col">{t("Vorgang")}</th>
        <th scope="col">{t("Status")}</th>
        <th scope="col" className="numeric">{t("Eingabe")}</th>
        <th scope="col" className="numeric">{t("Cache-Token")}</th>
        <th scope="col" className="numeric">{t("Ausgabe")}</th>
        <th scope="col" className="numeric">Tok/s</th>
        <th scope="col" className="numeric">{t("Dauer")}</th>
        <th scope="col" aria-label={t("Anfragedetails")}/>
      </tr></thead>
      <tbody>{rows.map(({key, event}) => {
        const start = requestStart(event);
        const elapsed = event.state === "started" ? null : event.durationMs;
        const status = requestStatus(event);
        return <tr key={key}>
          <td>{Number.isFinite(start) ? <time dateTime={event.startedAt ?? event.time}>{clock.format(start)}</time> : "—"}</td>
          <td><b>{apiEventOperation(event)}</b>{event.model && <small>{event.model}</small>}</td>
          <td><span className="monitor-request-state" data-tone={status.tone}>{status.label}</span>
            {event.status != null && <small>HTTP {event.status}</small>}
          </td>
          <td className="numeric">{tokens(event.inputTokens)}</td>
          <td className="numeric">{tokens(event.cachedInputTokens)}</td>
          <td className="numeric">{tokens(event.outputTokens)}</td>
          <td className="numeric">{event.tokensPerSecond == null ? "—" : decimal.format(event.tokensPerSecond)}</td>
          <td className="numeric">{elapsed != null && Number.isFinite(elapsed) ? elapsed < 1000
            ? t("{0} ms", [decimal.format(elapsed)]) : t("{0} s", [decimal.format(elapsed / 1000)]) : "—"}</td>
          <td>{event.requestId && <button type="button" className="icon-button" title={t("Anfragedetails")}
            aria-label={t("Anfragedetails")} onClick={() => onOpen(event.requestId!)}><ChevronRight size={16}/></button>}</td>
        </tr>;
      })}</tbody>
    </table>
  </div>;
}

export function MonitoringRequests({ events, gatewayStartedAt, onOpen }: {
  events: ApiEvent[];
  gatewayStartedAt?: string | null;
  onOpen: (requestId: string) => void;
}) {
  const { active, completed } = useMemo(() => {
    const gatewayStart = Date.parse(gatewayStartedAt ?? "");
    const rows = apiRequestRows(events);
    return {
      active: rows.filter(({event}) => event.state === "started" && requestStart(event) >= gatewayStart).reverse(),
      completed: latestCompletedRequests(rows),
    };
  }, [events, gatewayStartedAt]);
  return <div className="monitor-request-view">
    <section className="access-card monitoring-card" aria-labelledby="monitor-active-requests">
      <h2 id="monitor-active-requests">{t("Laufende Vorgänge")}</h2>
      {active.length ? <RequestTable rows={active} onOpen={onOpen} title={t("Laufende Vorgänge")}/>
        : <p>{t("Keine laufenden Vorgänge erfasst.")}</p>}
    </section>
    <section className="access-card monitoring-card" aria-labelledby="monitor-completed-requests">
      <h2 id="monitor-completed-requests">{t("Abgeschlossene Vorgänge")}</h2>
      {completed.length ? <RequestTable rows={completed} onOpen={onOpen} title={t("Abgeschlossene Vorgänge")}/>
        : <p>{t("Keine abgeschlossenen Vorgänge erfasst.")}</p>}
    </section>
  </div>;
}
