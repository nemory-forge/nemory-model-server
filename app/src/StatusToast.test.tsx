import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { StatusToast } from "./StatusToast";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("keeps an active message on screen and fades it out after the operation", () => {
  vi.useFakeTimers();
  const dismissed = vi.fn();
  const { rerender } = render(<StatusToast tone="success" message="Gespeichert." hold onDismiss={dismissed} />);

  act(() => vi.advanceTimersByTime(8000));
  expect(screen.getByRole("status").textContent).toContain("Gespeichert.");
  rerender(<StatusToast tone="success" message="Gespeichert." onDismiss={dismissed} />);
  act(() => vi.advanceTimersByTime(6000));
  expect(screen.getByText("Gespeichert.").closest(".status-toast")?.classList.contains("is-closing")).toBe(true);
  act(() => vi.advanceTimersByTime(180));
  expect(screen.queryByRole("status")).toBeNull();
  expect(dismissed).toHaveBeenCalledTimes(1);
});

it("closes a warning independently of other messages", () => {
  vi.useFakeTimers();
  render(<>
    <StatusToast tone="warning" message="Port belegt." />
    <StatusToast tone="error" message="Verbindung fehlgeschlagen." />
  </>);

  fireEvent.click(screen.getByRole("button", { name: "Hinweis schließen" }));
  act(() => vi.advanceTimersByTime(180));
  expect(screen.queryByText("Port belegt.")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("Verbindung fehlgeschlagen.");
  act(() => vi.advanceTimersByTime(12000));
  act(() => vi.advanceTimersByTime(180));
  expect(screen.queryByRole("alert")).toBeNull();
});
