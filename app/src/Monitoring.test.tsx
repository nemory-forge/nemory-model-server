import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { Monitoring } from "./Monitoring";
import type { ActiveGpu } from "./GpuSettings";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));
afterEach(cleanup);

const empty = {
  modelRoot: "D:\\Models", profiles: [], rates: [], gpus: [], adapters: [], apiEvents: [],
  cache: null, onRequest: vi.fn(),
};

test("shows the current phase and independent prompt and output charts", async () => {
  localStorage.clear();
  vi.useFakeTimers();
  const visibility = vi.spyOn(document, "hidden", "get").mockReturnValue(false);
  try {
    const view = render(<Monitoring {...empty} status="Bereit"/>);
    const speed = within(screen.getByRole("region", {name: "Geschwindigkeit"}));
    const prompt = within(speed.getByRole("heading", {name: "Promptverarbeitung"}).parentElement!);
    const output = within(speed.getByRole("heading", {name: "Ausgabe"}).parentElement!);
    expect(speed.getAllByText("Wartet auf Anfrage")).toHaveLength(2);
    expect(speed.queryByText("Nicht verfügbar")).toBeNull();

    view.rerender(<Monitoring {...empty} status="Prompt wird verarbeitet"
      rates={[{gpuSlot: 1, phase: "prefill", promptTokensPerSecond: 3200, sampledAt: 1}]}/>);
    expect(prompt.getByText("3.200 Tok/s")).toBeTruthy();
    expect(output.getByText("Wartet auf Prompt")).toBeTruthy();
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });

    view.rerender(<Monitoring {...empty} status="Generiert"
      rates={[{gpuSlot: 1, phase: "decode", tokensPerSecond: 0, sampledAt: 2}]}/>);
    expect(output.getByText("0 Tok/s")).toBeTruthy();
    expect(prompt.getByText("Letzter Prompt")).toBeTruthy();
    expect(within(screen.getByRole("region", {name: "Modellstatus"})).queryByText(/Tok\/s/)).toBeNull();
    await act(async () => { await vi.advanceTimersByTimeAsync(2000); });
    expect(view.container.querySelectorAll(".rate-card[data-rate='prefill'] .rate-chart-bar")).toHaveLength(1);
    expect(view.container.querySelectorAll(".rate-card[data-rate='decode'] .rate-chart-bar")).toHaveLength(1);
    view.rerender(<Monitoring {...empty} status="Generiert"/>);
    expect(output.getByText("Generiert")).toBeTruthy();
    view.unmount();
  } finally {
    visibility.mockRestore();
    vi.useRealTimers();
  }
});

test("shows five hardware tiles and accounts for one shared model only once", () => {
  const gpus: ActiveGpu[] = [1, 2, 3, 4, 5].map(slot => ({
    slot, backend: "cuda", device: `CUDA${slot - 1}`, build: "test", name: `GeForce Test ${slot}`,
  }));
  const adapters = gpus.map((gpu, index) => ({
    name: gpu.name!, vendor: 0x10de, percent: index + 10, dedicatedTotalBytes: 16 * 1024 ** 3,
    dedicatedUsedBytes: 4 * 1024 ** 3, sharedUsedBytes: null,
  }));
  const model = {
    id: "shared", state: "loaded", loadedContext: 32768, runtime: "llama" as const,
    loadedMemory: {
      gpus: gpus.map(({slot}) => ({gpuSlot: slot, weightsMiB: 3072, contextMiB: 512, computeMiB: 512})),
      host: {weightsMiB: 1024, contextMiB: 0, computeMiB: 0}, mapped: true, partial: false,
    },
  };
  const view = render(<Monitoring {...empty} profiles={[model]} gpus={gpus} adapters={adapters} status="Bereit"/>);
  const hardware = within(screen.getByRole("region", {name: "Systemstatus"}));
  expect(hardware.getByRole("heading", {name: "GeForce Test 5"})).toBeTruthy();
  expect(hardware.getByText("GPU 5")).toBeTruthy();
  expect(hardware.getByText("14 %")).toBeTruthy();
  const memory = within(screen.getByRole("region", {name: "Modellspeicher"}));
  expect(memory.getByText("21,0 GiB zugewiesen")).toBeTruthy();
  expect(memory.getAllByText("Speicherdetails")).toHaveLength(1);
  expect(view.container.querySelectorAll(".overview-memory-bar span")).toHaveLength(6);
});

test("labels configured and unassigned GPUs by hardware name with their own VRAM", () => {
  const view = render(<Monitoring {...empty} status="Bereit"
    gpus={[{slot: 1, backend: "cuda", device: "CUDA0", build: "test"}]}
    adapters={[
      {name: "AMD Radeon(TM) Graphics", vendor: 0x1002, percent: 0, dedicatedTotalBytes: 512 * 1024 ** 2,
        dedicatedUsedBytes: 12 * 1024 ** 2, sharedUsedBytes: null},
      {name: "NVIDIA GeForce RTX 4070 Ti SUPER", vendor: 0x10de, percent: 30, dedicatedTotalBytes: 16 * 1024 ** 3,
        dedicatedUsedBytes: 12 * 1024 ** 3, sharedUsedBytes: null},
    ]}/>);
  const hardware = within(screen.getByRole("region", {name: "Systemstatus"}));
  const tiles = hardware.getAllByRole("article");
  expect(tiles).toHaveLength(2);
  expect(within(tiles[0]).getByRole("heading", {name: "NVIDIA GeForce RTX 4070 Ti SUPER"})).toBeTruthy();
  expect(within(tiles[0]).getByText("12,0 / 16,0 GiB")).toBeTruthy();
  expect(within(tiles[1]).getByRole("heading", {name: "AMD Radeon(TM) Graphics"})).toBeTruthy();
  expect(within(tiles[1]).getByText("12 / 512 MiB")).toBeTruthy();
  expect(view.container.querySelector(".overview-system-grid")?.children).toHaveLength(5);
  expect(view.container.querySelectorAll(".overview-system-grid > .overview-stat > .overview-stat-plot")).toHaveLength(5);
  expect(Array.from(view.container.querySelectorAll<HTMLElement>(".monitoring-gpu-grid .overview-meter span"),
    fill => Number.parseFloat(fill.style.width))).toEqual([30, 75, 0, 2.34375]);
});

test("shows measured Strata VRAM and RAM with disk reads outside the memory bar", () => {
  const profile = {
    id: "study", state: "loaded", loadedContext: 262144, runtime: "strata" as const, strataControlPid: 712,
    strataPlacement: {fileReadMb: 0, gpuExpertSlots: 250, totalExperts: 512, expertCacheMiB: 5723, conversationCacheMiB: 512,
      conversationCacheDiskEnabled: true, conversationCacheDiskMiB: 256, conversationCacheDiskLimitMiB: 768},
  };
  const view = render(<Monitoring {...empty} profiles={[profile]} status="Bereit"
    strataProcess={{controlPid: 712, dedicatedBytes: 12 * 1024 ** 3, residentBytes: 10 * 1024 ** 3}}/>);
  const cache = within(screen.getByRole("region", {name: "Prompt-Cache"}));
  expect(cache.getByText("Noch keine Anfrage")).toBeTruthy();
  const memory = within(screen.getByRole("region", {name: "Modellspeicher"}));
  expect(memory.getByText("VRAM · 12,0 GiB")).toBeTruthy();
  expect(memory.getByText("PC-RAM · 10,0 GiB")).toBeTruthy();
  expect(memory.getByText("Dateizugriff · 0 MB")).toBeTruthy();
  expect(memory.getByText("Strata-Expert-Cache · 5,6 GiB")).toBeTruthy();
  fireEvent.click(memory.getByText("Speicherdetails"));
  expect(memory.getByText("Speicherdetails").closest("details")?.open).toBe(true);
  expect(memory.getByText("GPU-Expertenslots")).toBeTruthy();
  expect(memory.getByText("Experten im Modell")).toBeTruthy();
  expect(memory.queryByText("RAM-Experten")).toBeNull();
  expect(cache.getByText("512 MiB")).toBeTruthy();
  expect(cache.getByText("256 / 768 MiB")).toBeTruthy();
  expect(view.container.querySelectorAll(".overview-memory-bar span")).toHaveLength(2);
  view.rerender(<Monitoring {...empty} profiles={[{...profile, strataPlacement: {conversationCacheEnabled: false}}]} status="Bereit"
    apiEvents={[{time: "2026-12-12T14:00:00.000Z", endpoint: "/v1/chat/completions", model: profile.id,
      state: "finished", protocol: "HTTP", status: 200, durationMs: 1800, inputTokens: 1000,
      outputTokens: 155, cachedInputTokens: 0}]}/>);
  expect(memory.queryByText("Aus")).toBeNull();
  expect(cache.getByText("0")).toBeTruthy();
  expect(cache.getByText("Aus")).toBeTruthy();
});
