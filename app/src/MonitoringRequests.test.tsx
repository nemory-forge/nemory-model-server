import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { ApiEvent } from "./ApiRequestLog";
import { MonitoringCache, MonitoringModelStatus } from "./Monitoring";
import { MonitoringRequests } from "./MonitoringRequests";

afterEach(cleanup);

const start = "2026-12-12T13:00:00.000Z";
const record = (requestId: string, time: string, details: Partial<ApiEvent> = {}): ApiEvent => ({
  requestId, startedAt: time, time, endpoint: "/v1/chat/completions",
  state: "started", durationMs: 0, protocol: "HTTP", status: null, ...details,
});

test("keeps the active row still and displays model lifetime usage outside the capped table", () => {
  localStorage.clear();
  const events = Array.from({length: 12}, (_, index) => record(
    `done-${index}`, new Date(Date.parse(start) + 60_000 * (index + 1)).toISOString(),
    {state: "finished", status: 200, model: `model-${index}`, inputTokens: index < 2 ? 99_999 : 100,
      outputTokens: 50, cachedInputTokens: index === 11 ? null : 20},
  ));
  events.push(record("done-11", "2026-12-12T13:12:30.000Z", {inputTokens: 99_999, outputTokens: 99_999}));
  events.push(record("active", "2026-12-12T13:13:00.000Z", {model: "running", inputTokens: 99_999}));
  render(<>
    <MonitoringModelStatus profiles={[]} status="Generiert"/>
    <MonitoringRequests gatewayStartedAt={start} onOpen={vi.fn()} events={events}/>
    <MonitoringCache profiles={[{id:"qwen4", state:"loaded", runtime:"strata", loadedContext:16384,
      modelUsage:{requests:120,inputTokens:12500,outputTokens:3700,cachedInputTokens:6200,lastCachedInputTokens:0}}]}
      events={events} cache={null}/>
  </>);
  const status = within(screen.getByRole("region", {name: "Modellstatus"}));
  expect(status.getByText("Generiert")).toBeTruthy();
  const cache = within(screen.getByRole("region", {name: "Prompt-Cache"}));
  expect(cache.getByText("16.200")).toBeTruthy();
  expect(cache.getByText("6.200")).toBeTruthy();
  expect(cache.getByText("0")).toBeTruthy();
  const completed = within(screen.getByRole("table", {name: "Abgeschlossene Vorgänge"}));
  expect(completed.getAllByRole("row")).toHaveLength(11);
  expect(completed.queryByText("model-1")).toBeNull();
  expect(completed.getByText("model-11")).toBeTruthy();
  const active = within(screen.getByRole("table", {name: "Laufende Vorgänge"}));
  expect(active.getByText("running")).toBeTruthy();
  expect(active.getByText("Läuft")).toBeTruthy();
  expect(active.queryByText(/\d+ s$/)).toBeNull();
});

test("groups recent request events and shows separate unfinished operations from the current gateway", () => {
  const onOpen = vi.fn();
  render(<MonitoringRequests gatewayStartedAt={start} onOpen={onOpen} events={[
    record("stale", "2026-12-12T12:50:00.000Z", {model: "stale-model"}),
    record("done", "2026-12-12T13:02:00.000Z"),
    record("first", "2026-12-12T13:03:00.000Z", {model: "qwen"}),
    record("second", "2026-12-12T13:04:00.000Z", {endpoint: "/models/load", model: "llama"}),
    record("done", "2026-12-12T13:05:00.000Z", {startedAt: "2026-12-12T13:02:00.000Z",
      state: "finished", status: 200, model: "completed-model", durationMs: 800, streamOutcome: "incomplete",
      inputTokens: 128, cachedInputTokens: 0, outputTokens: 32, tokensPerSecond: 50}),
  ]}/>);

  const active = within(screen.getByRole("table", {name: "Laufende Vorgänge"}));
  expect(active.getAllByRole("row")).toHaveLength(3);
  expect(active.getByText("Modell laden")).toBeTruthy();
  expect(active.getByText("qwen")).toBeTruthy();
  expect(active.queryByText("stale-model")).toBeNull();
  const finished = within(screen.getByRole("table", {name: "Abgeschlossene Vorgänge"}));
  expect(finished.getAllByRole("row")).toHaveLength(2);
  expect(finished.getByText("Unvollständig")).toBeTruthy();
  expect(finished.getByText("HTTP 200")).toBeTruthy();
  expect(finished.getByText("0")).toBeTruthy();
  expect(finished.getByText("128")).toBeTruthy();
  expect(finished.getByText("800 ms")).toBeTruthy();
  fireEvent.click(finished.getByRole("button", {name: "Anfragedetails"}));
  expect(onOpen).toHaveBeenCalledWith("done");
});
