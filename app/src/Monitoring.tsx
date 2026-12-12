import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ChevronRight, CircuitBoard, Gauge, Layers } from "lucide-react";
import { apiEventText, type ApiEvent } from "./ApiRequestLog";
import { GpuMetrics, matchAdapter, type ActiveGpu, type GpuAdapterActivity, type GpuProfile } from "./GpuSettings";
import { profileDisplayLabel, profileRuntimeName } from "./catalog";
import { getAppLanguage, t } from "./language";
import { formatGiB, formatMemoryCapacity, ModelMemoryOverview, strataConversationCacheLabel, SystemStatus, UsageBar, type LoadedMemory, type StrataPlacement, type StrataProcessActivity } from "./OverviewStatus";

export type LiveRate = {
  gpuSlot: number;
  tokensPerSecond?: number;
  promptTokensPerSecond?: number;
  lastPromptTokensPerSecond?: number;
  phase?: "prefill" | "decode";
  sampledAt?: number;
  inputTokens?: number;
  outputTokens?: number;
};
export type ModelUsage = {
  requests: number;
  inputTokens: number;
  outputTokens: number;
  cachedInputTokens?: number;
  lastCachedInputTokens?: number;
  usageReported?: number;
  cacheReported?: number;
};
type MonitorProfile = GpuProfile & {
  loadedMemory?: LoadedMemory | null;
  modelUsage?: ModelUsage | null;
  strataPlacement?: StrataPlacement | null;
  strataControlPid?: number | null;
  promptCacheOnDisk?: boolean | null;
};
type DiskCache = { totalBytes: number; profiles: { id: string; bytes: number }[] };
type Usage = Omit<GpuAdapterActivity, "name" | "vendor">;

const formatNumber = (value: number) => value.toLocaleString(getAppLanguage(), { maximumFractionDigits: 1 });
type RateField = "tokensPerSecond" | "promptTokensPerSecond" | "lastPromptTokensPerSecond";
const displayRate = (rate: number) => t("{0} Tok/s", [formatNumber(rate)]);
const totalRate = (values: LiveRate[], field: RateField) => {
  const measured: number[] = [];
  for (const sample of values) {
    const value = sample[field];
    if (value != null && Number.isFinite(value) && value >= 0) measured.push(value);
  }
  return measured.length ? measured.reduce((sum, value) => sum + value, 0) : null;
};

type RateHistory = {at: number; value: number | null}[];
const rateHistorySeconds = 60;

function appendRate(history: RateHistory, value: number | null, at: number): RateHistory {
  return [...history.filter(sample => sample.at > at - rateHistorySeconds * 1000 && sample.at < at).slice(-59), {at, value}];
}

function RateChart({ samples }: { samples: RateHistory }) {
  const latest = samples[samples.length - 1]?.at ?? Date.now();
  const largest = Math.max(1, ...samples.map(sample => sample.value ?? 0));
  const step = 10 ** Math.floor(Math.log10(largest));
  const ceiling = ([1, 2, 4, 5, 10].find(factor => factor * step >= largest) ?? 10) * step;
  const measured = samples.some(sample => sample.value != null);
  return <div className="rate-chart" aria-hidden="true">
    <div className="rate-chart-axis">{measured && <><span>{formatNumber(ceiling)}</span><span>{formatNumber(ceiling / 2)}</span><span>0</span></>}</div>
    <div className="rate-chart-plot">
      {samples.map(({at, value}) => value == null ? null : <span className="rate-chart-bar" key={at}
        style={{gridColumn: Math.max(1, rateHistorySeconds - Math.round((latest - at) / 1000)), height: `${100 * value / ceiling}%`}}
        title={displayRate(value)}/>)}
    </div>
    <div className="rate-chart-time"><span>−60 s</span><span>{t("Jetzt")}</span></div>
  </div>;
}

function RateCard({ rates, status, lastRequest }: { rates: LiveRate[]; status: string; lastRequest?: ApiEvent }) {
  const prompt = totalRate(rates.filter(sample=>sample.phase !== "decode"), "promptTokensPerSecond");
  const output = totalRate(rates, "tokensPerSecond");
  const lastPrompt = totalRate(rates, "lastPromptTokensPerSecond")
    ?? lastRequest?.promptTokensPerSecond ?? null;
  const latest = useRef({rates, prompt, output});
  useEffect(() => { latest.current = {rates, prompt, output}; }, [rates, prompt, output]);
  const [history, setHistory] = useState<{prompt: RateHistory; output: RateHistory; lastPrompt: number | null}>(
    {prompt: [], output: [], lastPrompt: null},
  );
  useEffect(() => {
    let seen: LiveRate[] | undefined;
    let lastSample: number | undefined;
    const timer = setInterval(() => {
      if (document.hidden) return;
      const {rates, prompt, output} = latest.current;
      const timestamp = Math.max(0, ...rates.map(sample => sample.sampledAt ?? 0));
      const fresh = timestamp ? timestamp !== lastSample : rates !== seen;
      if (timestamp) lastSample = timestamp;
      seen = rates;
      const at = Date.now();
      setHistory(current => ({
        prompt: appendRate(current.prompt, fresh ? prompt : null, at),
        output: appendRate(current.output, fresh ? output : null, at),
        lastPrompt: prompt ?? current.lastPrompt,
      }));
    }, 1000);
    return () => clearInterval(timer);
  }, []);
  const idleStatus = status === t("Bereit") ? t("Wartet auf Anfrage") : status;
  const decoding = status === t("Generiert");
  const processingPrompt = status === t("Prompt wird verarbeitet");
  const previousPrompt = decoding ? (lastPrompt ?? history.lastPrompt) : null;
  return <section className="monitoring-speed" aria-labelledby="monitor-rates">
    <h2 id="monitor-rates">{t("Geschwindigkeit")}</h2>
    <div className="monitoring-rate-grid">
      {([
        {label:"Promptverarbeitung", icon:Gauge, value:prompt ?? previousPrompt,
          state:prompt != null ? "Live" : previousPrompt != null ? "Letzter Prompt" : null,
          missing:decoding ? t("Prompt verarbeitet") : idleStatus, samples:history.prompt, phase:"prefill"},
        {label:"Ausgabe", icon:Layers, value:output, state:output != null ? "Live" : null,
          missing:processingPrompt ? t("Wartet auf Prompt") : idleStatus, samples:history.output, phase:"decode"},
      ] as const).map(({label, icon:Icon, value, state, missing, samples, phase}) => <article className="access-card monitoring-card rate-card"
        data-rate={phase} key={label}>
        <h3><Icon size={16} aria-hidden="true"/>{t(label)}</h3>
        <div className="rate-card-value">
          {value != null ? <strong>{displayRate(value)}</strong> : <span className="rate-card-state">{missing}</span>}
          {state && <small>{t(state)}</small>}
        </div>
        <RateChart samples={samples}/>
      </article>)}
    </div>
  </section>;
}

export function MonitoringModelStatus({ profiles, status }: {
  profiles: GpuProfile[];
  status: string;
}) {
  const loaded = profiles.filter(profile => profile.state === "loaded");
  return <section className="access-card monitoring-status" aria-label={t("Modellstatus")}>
    {loaded.length ? <ul>{loaded.map(profile => <li key={profile.id}>
      <b>{profileDisplayLabel(profile)}</b><small>{profileRuntimeName(profile.runtime)}</small>
    </li>)}</ul> : <h2>{t("Modellstatus")}</h2>}
    <span className="monitoring-phase"><i className={`dot${status === t("Generiert") || status === t("Prompt wird verarbeitet") ? " on" : ""}`}/>{status}</span>
  </section>;
}

export function MonitoringCache({ profiles, events, cache }: {profiles: MonitorProfile[]; events: ApiEvent[]; cache: DiskCache | null}) {
  const active = profiles.filter(profile => profile.state === "loaded" || profile.state === "sleeping");
  const recent = [...events].reverse();
  return <section className="access-card monitoring-card" aria-labelledby="monitor-cache">
    <h2 id="monitor-cache">{t("Prompt-Cache")}</h2>
    {!active.length && <p>{t("Kein Modell geladen")}</p>}
    {active.map(profile => {
      const usage = profile.modelUsage;
      const last = recent.find(event => event.state === "finished" && !event.errorCode
        && (!event.streamOutcome || event.streamOutcome === "completed") && event.inputTokens != null
        && event.model?.toLowerCase() === profile.id.toLowerCase());
      const lastReuse = usage ? usage.lastCachedInputTokens : last?.cachedInputTokens;
      const lastRequestKnown = usage ? usage.requests > 0 : !!last;
      const total = usage && (usage.requests === 0 || usage.usageReported !== 0)
        ? usage.inputTokens + usage.outputTokens : null;
      const reused = usage && (usage.requests === 0 || usage.cacheReported !== 0) ? usage.cachedInputTokens : null;
      const partial = usage && ((usage.usageReported ?? usage.requests) < usage.requests ||
        (usage.cacheReported ?? usage.requests) < usage.requests);
      const strataCache = profile.strataPlacement;
      const diskBytes = cache?.profiles.find(entry => entry.id === profile.id.toLowerCase())?.bytes;
      return <div className="monitoring-cache-model" key={profile.id}>
        {active.length > 1 && <h3>{profileDisplayLabel(profile)}</h3>}
        <dl className="monitoring-facts">
          <dt>{t("Token gesamt seit Laden")}</dt>
          <dd>{total == null ? t("Nicht gemeldet") : <strong>{formatNumber(total)}</strong>}</dd>
          <dt>{t("Seit Laden wiederverwendet")}</dt>
          <dd>{reused == null ? t("Nicht gemeldet") : formatNumber(reused)}</dd>
          <dt>{t("Letzte Anfrage · aus dem Cache")}</dt>
          <dd>{lastReuse != null ? formatNumber(lastReuse) : lastRequestKnown ? t("Nicht gemeldet") : t("Noch keine Anfrage")}</dd>
          {profile.runtime === "strata" ? <>
            <dt title={t("Strata-Konversationscache · RAM-Limit")}>{t("Konversationscache (RAM)")}</dt>
            <dd>{strataConversationCacheLabel(strataCache)}</dd>
            {strataCache?.conversationCacheSlots != null && <>
              <dt>{t("Konversationscache-Plätze")}</dt>
              <dd>{formatNumber(strataCache.conversationCacheSlots)}</dd>
            </>}
            {strataCache?.conversationCacheDiskEnabled && <>
              <dt>{t("Konversationscache (Laufwerk)")}</dt>
              <dd>{strataCache.conversationCacheDiskMiB == null ? t("Nicht gemeldet")
                : strataCache.conversationCacheDiskLimitMiB ? formatMemoryCapacity(
                  strataCache.conversationCacheDiskMiB * 1024 ** 2, strataCache.conversationCacheDiskLimitMiB * 1024 ** 2)
                  : t("{0} MiB", [formatNumber(strataCache.conversationCacheDiskMiB)])}</dd>
            </>}
          </> : <>
            <dt title={t("Gespeicherter llama.cpp-Cache auf Laufwerk")}>{t("Cache auf Laufwerk")}</dt>
            <dd>{cache == null ? t("Nicht gemeldet") : t("{0} GiB", [formatGiB(diskBytes ?? 0)])}</dd>
          </>}
        </dl>
        {partial && <p className="hint">{t("Summe der gemeldeten Tokenwerte.")}</p>}
      </div>;
    })}
  </section>;
}

export function Monitoring({ modelRoot, status, profiles, rates, gpus, adapters, legacyGpu, apiEvents, cache, strataProcess, onRequest }: {
  modelRoot: string;
  status: string;
  profiles: MonitorProfile[];
  rates: LiveRate[];
  gpus: ActiveGpu[];
  adapters: GpuAdapterActivity[];
  legacyGpu?: Usage;
  apiEvents: ApiEvent[];
  cache: DiskCache | null;
  strataProcess?: StrataProcessActivity | null;
  onRequest: (id?: string) => void;
}) {
  const loaded = profiles.filter(profile => profile.state === "loaded");
  const rateSamples = useMemo(() => rates.map(sample => {
    // Older gateways repeat the last prompt average while Strata is decoding.
    const strata = profiles.some(profile=>profile.state === "loaded" && profile.runtime === "strata"
      && (profile.gpuSlot == null || profile.gpuSlot === sample.gpuSlot));
    if (!strata || sample.phase || ((sample.tokensPerSecond ?? 0) <= 0 && (sample.outputTokens ?? 0) <= 0)) return sample;
    return {...sample,phase:"decode" as const,lastPromptTokensPerSecond:sample.promptTokensPerSecond,promptTokensPerSecond:undefined};
  }), [profiles,rates]);
  const recent = apiEvents.filter(event => event.state !== "started" && event.model).reverse();
  const lastForModel = recent.find(event => loaded.some(profile => profile.id.toLowerCase() === event.model?.toLowerCase()) &&
    event.state === "finished" && !event.errorCode && (!event.streamOutcome || event.streamOutcome === "completed") &&
    event.status != null && event.status < 400 && event.inputTokens != null && event.outputTokens != null);
  const contextModel = loaded.find(profile => profile.id.toLowerCase() === lastForModel?.model?.toLowerCase())
    ?? (loaded.length === 1 ? loaded[0] : undefined);
  const limit = contextModel?.loadedContext;
  const used = lastForModel ? lastForModel.inputTokens! + lastForModel.outputTokens! : null;
  const configuredCards = gpus.map(gpu => ({gpu, adapter: matchAdapter(gpu, adapters)}));
  const gpuRows: { key: string; name: string; slot?: number; activity?: Usage }[] = adapters.length
    ? adapters.map((adapter, index) => {
      const matches = configuredCards.filter(card => card.adapter === adapter);
      return {key: `adapter:${index}`, name: adapter.name, slot: matches.length === 1 ? matches[0].gpu.slot : undefined, activity: adapter};
    }).sort((left, right) => (left.slot ?? Infinity) - (right.slot ?? Infinity))
    : gpus.length ? gpus.map(gpu => ({key: String(gpu.slot), name: gpu.name || gpu.device, slot: gpu.slot}))
      : [{key: "gpu", name: t("GPU"), activity: legacyGpu}];
  const gpuCards: ReactNode = gpuRows.map(({key, name, slot, activity}) => {
    const usedVram = activity?.dedicatedUsedBytes;
    const totalVram = activity?.dedicatedTotalBytes ?? 0;
    const hasVram = usedVram != null && totalVram > 0;
    return <article className="access-card overview-stat monitoring-gpu-tile" key={key}>
      <h3><CircuitBoard size={17} aria-hidden="true"/>{name}</h3>
      <strong>{hasVram ? formatMemoryCapacity(usedVram, totalVram) : t("Nicht verfügbar")}</strong>
      <div className="overview-stat-plot"><UsageBar used={hasVram ? usedVram : null} total={totalVram || 1}/></div>
      <small className="monitoring-gpu-utilization">
        <span>{t("VRAM")}</span>
        <span title={slot == null ? t("Auslastung") : t("GPU {0} · Auslastung", [slot])}>
          {slot != null && <span>{t("GPU {0}", [slot])}</span>}
          {activity?.percent != null && <span>{t("{0} %", [formatNumber(activity.percent)])}</span>}
        </span>
      </small>
    </article>;
  });
  return <div className="monitoring-live">
    <MonitoringModelStatus profiles={loaded} status={status}/>
    <RateCard rates={rateSamples} status={status} lastRequest={lastForModel}/>
    <ModelMemoryOverview profiles={loaded} gpuSlots={gpus.map(gpu=>gpu.slot)} diskCache={cache?.profiles ?? null} strataProcess={strataProcess}/>
    <div className="monitoring-details-grid">
      <section className="access-card monitoring-card" aria-labelledby="monitor-context">
        <h2 id="monitor-context">{t("Kontextfüllstand")}</h2>
        {limit && used != null && lastForModel ? <>
          <strong>{t("{0} / {1} Token", [formatNumber(used), formatNumber(limit)])}</strong>
          <UsageBar used={used} total={limit}/>
          <p className="hint">{t("Letzte Anfrage")} · {contextModel ? profileDisplayLabel(contextModel) : lastForModel.model}</p>
        </> : <p>{limit ? t("Geladener Kontext: {0} Token", [formatNumber(limit)]) : t("Noch keine passenden Nutzungsdaten verfügbar.")}</p>}
      </section>
      <MonitoringCache profiles={profiles} events={apiEvents} cache={cache}/>
    </div>
    <SystemStatus key={modelRoot} modelRoot={modelRoot} live gpuCards={gpuCards}/>
    <section className="monitoring-hardware" aria-labelledby="monitor-gpu-details">
      <h2 id="monitor-gpu-details">{t("Grafikkarten im Detail")}</h2>
      <div className="monitoring-gpu-grid">
        {gpuRows.map(gpu => <article className="access-card monitoring-card" key={gpu.key}>
          <h3>{gpu.name}{gpu.slot != null && ` · ${t("GPU {0}", [gpu.slot])}`}</h3>
          <GpuMetrics activity={gpu.activity} detailed/>
        </article>)}
      </div>
      <p className="hint">{t("Auslastung und Speicherbelegung gelten jeweils für die gesamte Karte.")}</p>
    </section>
      <section className="access-card monitoring-card monitoring-requests" aria-labelledby="monitor-requests">
        <div className="section-title"><h2 id="monitor-requests">{t("Letzte Anfragen")}</h2>
          <button type="button" className="text-button" onClick={()=>onRequest()}>{t("Alle Anfragen")} <ChevronRight size={15}/></button>
        </div>
        {recent.length ? <ul>{recent.slice(0,5).map((event,index) => <li key={event.requestId ?? index}>
          {event.requestId ? <button type="button" className="text-button" onClick={()=>onRequest(event.requestId!)}>{apiEventText(event)} <ChevronRight size={14}/></button>
            : <span>{apiEventText(event)}</span>}
        </li>)}</ul> : <p>{t("Keine API-Anfragen aufgezeichnet.")}</p>}
      </section>
  </div>;
}
