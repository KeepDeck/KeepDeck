// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Cleanup } from "../../ipc/generated/terminal/Cleanup";
import type { HistoryCleanup } from "../../ipc/generated/terminal/HistoryCleanup";
import type { HistoryStorage } from "../../ipc/generated/terminal/HistoryStorage";

// The core's doors: what the history takes, and the cleanup itself. The
// section, its hooks and the cleanup's manager are the real ones.
const terminal = vi.hoisted(() => ({
  terminalHistoryUsage: vi.fn<() => Promise<HistoryStorage>>(),
  cleanTerminalHistory: vi.fn<(cleanup: Cleanup) => Promise<HistoryCleanup>>(),
}));
vi.mock("../../ipc/terminal", () => terminal);
vi.mock("../../ipc/log", () => ({
  log: { info: vi.fn(), warn: vi.fn(), error: vi.fn() },
}));
// Who owns a session is the deck's and the plugins' to say; none is listed.
vi.mock("../../app/useSessionOwners", () => ({ useSessionOwners: () => () => () => null }));

const USAGE = {
  sessions: [],
  total: { files: 0, bytes: 0, pending: 0, held: 0, stuck: 0, allocated: 0 },
};
const CLEARED: HistoryCleanup = {
  kind: "done",
  report: {
    answers: [{ session: 1, answer: { kind: "cleared", cleared: { kind: "applied", kept: false } } }],
    kept: false,
    usage: USAGE,
  },
};

const findButton = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === label);
const button = (label: string) => present(findButton(label), `the "${label}" button`);
const press = (label: string) => act(async () => button(label).click());
const dialog = () => document.querySelector('[role="dialog"]');

const CLEAR = "Clear old history…";
const CONFIRM = "Clear history";

describe("clearing the history in Storage", () => {
  let host: HTMLElement;
  let root: Root;
  /** Answers the clear sent. */
  let answer: (cleanup: HistoryCleanup) => void;

  beforeEach(async () => {
    terminal.terminalHistoryUsage.mockResolvedValue({ kind: "ready", usage: USAGE });
    terminal.cleanTerminalHistory.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve;
      }),
    );
    // Loaded anew for each test: the cleanup's state is one for the app and
    // outlives the section.
    const { StorageSection } = await import("./StorageSection");
    // The next ask of the size waits on a timer no test lets fire. Only these
    // are faked: React's act() waits on others.
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    await act(async () => root.render(createElement(StorageSection, { active: true })));
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    vi.useRealTimers();
    vi.resetAllMocks();
    vi.resetModules();
  });

  it("sends nothing when the confirmation is cancelled", async () => {
    await press(CLEAR);
    expect(dialog()).not.toBeNull();

    await press("Cancel");

    expect(dialog()).toBeNull();
    expect(terminal.cleanTerminalHistory).not.toHaveBeenCalled();
    expect(button(CLEAR).disabled).toBe(false);
  });

  it("sends one clear however often it is pressed before the answer", async () => {
    await press(CLEAR);
    expect(terminal.cleanTerminalHistory).not.toHaveBeenCalled();

    // The second press of a double click finds the dialog still shown.
    const confirm = button(CONFIRM);
    await act(async () => {
      confirm.click();
      expect(confirm.isConnected).toBe(true);
      confirm.click();
    });
    expect(terminal.cleanTerminalHistory.mock.calls).toEqual([["clear"]]);
    expect(dialog()).toBeNull();
    expect(host.textContent).toContain("Clearing old history…");

    // Nor does the section ask again while the clear runs.
    expect(button(CLEAR).disabled).toBe(true);
    await press(CLEAR);
    expect(dialog()).toBeNull();

    await act(async () => answer(CLEARED));
    expect(host.textContent).not.toContain("Clearing old history…");
    expect(button(CLEAR).disabled).toBe(false);
    expect(terminal.cleanTerminalHistory).toHaveBeenCalledTimes(1);
  });
});
