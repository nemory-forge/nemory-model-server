import { act, render, screen, within } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { expect, test, vi } from "vitest";
import { SystemStatus } from "./OverviewStatus";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

test("shows real samples, distinguishes unavailable counters from zero and updates the history", async () => {
  localStorage.clear();
  vi.useFakeTimers();
  try {
    const memory = { available: 10*1024**3, total: 32*1024**3 };
    const disk = { drive: "D:", available: 1024**4, total: 2*1024**4 };
    vi.mocked(invoke)
      .mockResolvedValueOnce({ cpuPercent: null, disk: { ...disk, readBytesPerSecond: null }, memory })
      .mockResolvedValueOnce({ cpuPercent: 0, disk: { ...disk, readBytesPerSecond: 0 }, memory })
      .mockResolvedValueOnce({ cpuPercent: 25, disk: { ...disk, readBytesPerSecond: 3_000_000 }, memory });
    const view = render(<SystemStatus modelRoot="D:\Models"/>);
    await act(async () => {});
    const status = within(screen.getByRole("region", { name: "Systemstatus" }));
    expect(status.getByText("Nicht verfügbar")).toBeTruthy();
    expect(status.getByText("Leseaktivität nicht verfügbar")).toBeTruthy();
    expect(status.getByText("22,0 / 32,0 GiB")).toBeTruthy();
    expect(status.getByText("1 TiB frei")).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith("system_activity", { modelRoot: "D:\\Models" });
    await act(async () => { await vi.advanceTimersByTimeAsync(2500); });
    expect(status.getByText("0 %")).toBeTruthy();
    expect(status.getByText("Lesen 0 MB/s")).toBeTruthy();
    await act(async () => { await vi.advanceTimersByTimeAsync(2500); });
    expect(status.getByText("25 %")).toBeTruthy();
    expect(status.getByText("Lesen 3 MB/s")).toBeTruthy();
    expect(view.container.querySelectorAll(".overview-sparkline path")).toHaveLength(2);
    view.unmount();
    await vi.advanceTimersByTimeAsync(5000);
    expect(invoke).toHaveBeenCalledTimes(3);
  } finally {
    vi.useRealTimers();
  }
});
