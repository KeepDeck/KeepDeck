// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { DiscussionStorage } from "../../domain/settings/discussionStorage";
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
const reviews = vi.hoisted(() => ({
  cleaned: vi.fn<(refresh: () => void) => Promise<() => void>>(),
  off: vi.fn<() => void>(),
  read: vi.fn<() => Promise<DiscussionStorage>>(),
  set: vi.fn<(version: number, limits: DiscussionStorage["limits"]) => Promise<DiscussionStorage>>(),
}));
vi.mock("../../ipc/discussionStorage", () => ({ discussionStorage: reviews }));
const deck = vi.hoisted(() => {
  type Workspace = { id: string; name: string };
  let snapshot: { workspaces: Workspace[] } = { workspaces: [] };
  const listeners = new Set<() => void>();
  return {
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => snapshot,
    show(workspaces: Workspace[]) {
      snapshot = { workspaces };
      listeners.forEach(listener => listener());
    },
  };
});
vi.mock("../../app/runtimeContext", () => ({ useRuntimePart: () => deck }));

const report: DiscussionStorage = {
  version: 3, limits: { workspaceMib: 128, profileMib: 512 },
  warningPercent: 80, reservePercent: 10,
  profile: { used: 120 * 1024 * 1024, level: "normal" },
  workspaces: [{ workspace: "ws-1", budget: { used: 120 * 1024 * 1024, level: "reserved" } }],
  databaseBytes: 140 * 1024 * 1024, freePages: 12, pageBytes: 4096,
};

async function editLimit(index: number, text: string) {
  const input = present(document.querySelectorAll<HTMLInputElement>('input[type="number"]')[index], "a limit");
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
vi.mock("../../ipc/log", () => ({
  log: { info: vi.fn(), warn: vi.fn(), error: vi.fn() },
}));
// Who owns a session is the deck's and the plugins' to say; none is listed.
vi.mock("../../app/useSessionOwners", () => ({ useSessionOwners: () => () => null }));

/** `files` files that take `mb` megabytes in all, none of them to go. */
const filesOf = (files: number, mb: number) => {
  const bytes = mb * 1024 * 1024;
  return { files, bytes, pending: 0, held: 0, stuck: 0, allocated: bytes };
};
/** What the history of open sessions 1, 2, … takes, a file of `mbs` megabytes
 * each, and their sum. */
const usageOf = (...mbs: number[]) => ({
  pauses: [],
  cleaning: false,
  sessions: mbs.map((mb, index) => ({
    session: index + 1,
    generation: 1,
    leaving: false,
    retained: false,
    usage: filesOf(1, mb),
  })),
  total: filesOf(mbs.length, mbs.reduce((sum, mb) => sum + mb, 0)),
});
const CLEARED = {
  kind: "done",
  report: {
    answers: [1, 2].map((session) => ({
      session,
      answer: { kind: "cleared", cleared: { kind: "applied", kept: false } },
    })),
    kept: false,
    usage: usageOf(1, 1),
  },
} satisfies HistoryCleanup;

const findButton = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === label);
const button = (label: string) => present(findButton(label), `the "${label}" button`);
const press = (label: string) => act(async () => button(label).click());
const dialog = () => document.querySelector('[role="dialog"]');
const size = () => document.querySelector('[aria-label="Terminal history size"]')?.textContent;
const hints = () => [...document.querySelectorAll(".settings__hint")].map((hint) => hint.textContent);

const CLEAR = "Clear old history…";
const CONFIRM = "Clear history";

describe("clearing the history in Storage", () => {
  let host: HTMLElement;
  let root: Root;
  /** Answers the clear sent. */
  let answer: (cleanup: HistoryCleanup) => void;

  beforeEach(async () => {
    deck.show([{ id: "ws-1", name: "Website" }]);
    reviews.cleaned.mockResolvedValue(reviews.off);
    reviews.read.mockResolvedValue(report);
    terminal.terminalHistoryUsage.mockResolvedValue({ kind: "ready", usage: usageOf(7, 2) });
    terminal.cleanTerminalHistory.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve;
      }),
    );
    // Loaded anew for each test: the cleanup's state is one for the app and
    // outlives the section.
    const { StorageSection } = await import("./StorageSection");
    // Control the Storage poll without changing the timers React uses.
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

  it("keeps discussion limits separate from terminal cleanup and shows reserved space", async () => {
    expect(host.textContent).toContain("Website has reached the reserve");
    expect(host.textContent).toContain("12 free pages");
    expect(host.textContent).toContain("do not expire");
    expect(host.textContent).toContain("80%");
    expect(host.textContent).toContain("10%");
    await editLimit(0, "0");
    expect(button("Save limits").disabled).toBe(true);
    await editLimit(0, "256");
    await editLimit(1, "600");
    const updated = { ...report, version: 4, limits: { workspaceMib: 256, profileMib: 600 }, workspaces: [] };
    reviews.set.mockResolvedValue(updated);
    expect(reviews.read).toHaveBeenCalledTimes(1);
    await press("Save limits");
    expect(reviews.set).toHaveBeenCalledWith(3, updated.limits);
    expect(reviews.read).toHaveBeenCalledTimes(1);
    expect(host.textContent).toContain("Limits saved");
    expect(host.textContent).not.toContain("Website has reached the reserve");
    expect(terminal.cleanTerminalHistory).not.toHaveBeenCalled();
  });

  it("drops removed rows, then uses the cleanup result even if the earlier read arrives last", async () => {
    await act(async () => deck.show([{ id: "ws-1", name: "Site" }]));
    expect(host.textContent).toContain("Site has reached the reserve");
    expect(reviews.read).toHaveBeenCalledTimes(1);
    let finish!: (value: DiscussionStorage) => void;
    reviews.read.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    await act(async () => deck.show([]));
    expect(reviews.read).toHaveBeenCalledTimes(2);
    expect(host.textContent).not.toContain("Other workspace");
    expect(host.textContent).not.toContain("120 of");
    reviews.read.mockResolvedValue({ ...report, profile: { used: 0, level: "normal" }, workspaces: [] });
    const [cleaned] = present(reviews.cleaned.mock.calls[0], "the cleanup listener");
    await act(async () => cleaned());
    expect(host.textContent).toContain("Profile usage · 0 of 512 MiB");
    await act(async () => finish(report));
    expect(host.textContent).not.toContain("Other workspace");
    expect(host.textContent).toContain("Profile usage · 0 of 512 MiB");
    expect(reviews.cleaned).toHaveBeenCalledTimes(1);
  });

  it("waits for a pending save before refreshing after cleanup", async () => {
    const [cleaned] = present(reviews.cleaned.mock.calls[0], "the cleanup listener");
    let finish!: (value: DiscussionStorage) => void;
    reviews.set.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    await editLimit(0, "256");
    await press("Save limits");
    await act(async () => cleaned());
    expect(reviews.read).toHaveBeenCalledTimes(1);
    const saved = { ...report, version: 4, limits: { workspaceMib: 256, profileMib: 512 } };
    reviews.read.mockResolvedValue({ ...saved, profile: { used: 0, level: "normal" }, workspaces: [] });
    await act(async () => finish(saved));
    expect(reviews.read).toHaveBeenCalledTimes(2);
    expect(host.textContent).toContain("Profile usage · 0 of 512 MiB");
    expect(host.textContent).not.toContain("Website has reached the reserve");
  });

  it("releases the cleanup listener on leaving and ignores late notifications", async () => {
    const { StorageSection } = await import("./StorageSection");
    const [cleaned] = present(reviews.cleaned.mock.calls[0], "the cleanup listener");
    await act(async () => root.render(createElement(StorageSection, { active: false })));
    expect(reviews.off).toHaveBeenCalledTimes(1);
    await act(async () => root.render(createElement(StorageSection, { active: true })));
    await act(async () => cleaned());
    expect(reviews.read).toHaveBeenCalledTimes(2);
  });

  it("unsubscribes even when registration finishes after unmount", async () => {
    const { StorageSection } = await import("./StorageSection");
    await act(async () => root.render(createElement(StorageSection, { active: false })));
    let registered!: (off: () => void) => void;
    reviews.cleaned.mockReturnValueOnce(new Promise(resolve => { registered = resolve; }));
    await act(async () => root.render(createElement(StorageSection, { active: true })));
    await act(async () => root.render(null));
    const off = vi.fn();
    await act(async () => registered(off));
    expect(off).toHaveBeenCalledTimes(1);
    expect(reviews.read).toHaveBeenCalledTimes(1);
  });

  it("replaces a saved confirmation and limits with the current report on return", async () => {
    const { StorageSection } = await import("./StorageSection");
    await editLimit(0, "256");
    reviews.set.mockResolvedValue({ ...report, version: 4, limits: { workspaceMib: 256, profileMib: 512 } });
    await press("Save limits");
    expect(host.textContent).toContain("Limits saved");
    await act(async () => root.render(createElement(StorageSection, { active: false })));
    let finish!: (value: DiscussionStorage) => void;
    reviews.read.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    await act(async () => root.render(createElement(StorageSection, { active: true })));
    expect(host.textContent).not.toContain("Limits saved");
    expect(host.textContent).not.toContain("Profile usage");
    await act(async () => finish({ ...report, version: 5, limits: { workspaceMib: 444, profileMib: 900 } }));
    expect(host.textContent).not.toContain("Limits saved");
    expect([...host.querySelectorAll<HTMLInputElement>('input[type="number"]')].map(input => input.value))
      .toEqual(["444", "900"]);
  });

  it("locks a draft after a failed read until the current report is available", async () => {
    const { StorageSection } = await import("./StorageSection");
    await editLimit(0, "256");
    await act(async () => root.render(createElement(StorageSection, { active: false })));
    reviews.read.mockRejectedValueOnce("unavailable");
    await act(async () => root.render(createElement(StorageSection, { active: true })));
    expect(host.textContent).toContain("Could not read discussion storage");
    expect(host.textContent).not.toContain("Profile usage");
    expect(host.querySelector<HTMLInputElement>('input[type="number"]')?.disabled).toBe(true);
    expect(findButton("Save limits")).toBeUndefined();
    await press("Discard edits and reload");
    expect(host.querySelector<HTMLInputElement>('input[type="number"]')?.disabled).toBe(false);
    expect(reviews.set).not.toHaveBeenCalled();
  });

  it("does not rebase edits on a new settings version across a tab switch", async () => {
    const { StorageSection } = await import("./StorageSection");
    await editLimit(0, "256");
    reviews.read.mockResolvedValue({ ...report, version: 4 });
    await act(async () => root.render(createElement(StorageSection, { active: false })));
    await act(async () => root.render(createElement(StorageSection, { active: true })));
    reviews.set.mockRejectedValueOnce("conflict");
    await press("Save limits");
    expect(reviews.set).toHaveBeenCalledWith(3, { workspaceMib: 256, profileMib: 512 });
    expect(host.textContent).toContain("Limits changed elsewhere");
    expect(button("Save limits").disabled).toBe(true);
    await press("Discard edits and reload");
    await editLimit(1, "900");
    reviews.set.mockRejectedValueOnce("unavailable");
    await press("Save limits");
    expect(reviews.set).toHaveBeenLastCalledWith(4, { workspaceMib: 128, profileMib: 900 });
    expect(host.textContent).toContain("Could not confirm");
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

    // Both presses come before a redraw: the second finds the dialog still
    // shown, and the manager alone is left to refuse it. A person's double
    // click, with a redraw in between, is not modelled.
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

  it("waits for removal and a live record before offering another clear", async () => {
    await press(CLEAR);
    await press(CONFIRM);
    const usage = usageOf(2);
    terminal.terminalHistoryUsage.mockResolvedValue({ kind: "ready", usage: { ...usage, cleaning: true } });
    await act(async () => answer({ kind: "done", report: { ...CLEARED.report, usage: null } }));
    expect(button(CLEAR).disabled).toBe(true);

    const stuck = { ...usage.total, pending: usage.total.bytes, stuck: usage.total.bytes };
    const pending = { ...usage, total: stuck, sessions: usage.sessions.map((row) => ({ ...row, usage: stuck })) };
    const refresh = async (current: typeof usage) => {
      terminal.terminalHistoryUsage.mockResolvedValue({ kind: "ready", usage: current });
      await act(async () => {
        await vi.advanceTimersToNextTimerAsync();
      });
    };
    await refresh(pending);
    expect(button(CLEAR).disabled).toBe(true);
    expect(findButton("Retry failed removals")).toBeDefined();
    await refresh(usage);
    expect(button(CLEAR).disabled).toBe(false);
    await press(CLEAR);
    await refresh(pending);
    expect(button(CONFIRM).disabled).toBe(true);
  });

  it("shows the size asked once a partial clear is over, and what each terminal answered", async () => {
    expect(size()).toBe("9.0 MB");
    await press(CLEAR);
    // The size asked as the clear starts comes while it runs still.
    terminal.terminalHistoryUsage.mockResolvedValue({ kind: "ready", usage: usageOf(5, 2) });
    await press(CONFIRM);
    expect(hints()).toContain("Clearing old history…");
    expect(size()).toBe("7.0 MB");

    // From here on only an ask made after the clear can bring 3 MB: the timer
    // of the next one never fires, the clear's own report says 5, and no two
    // of the sizes before differ by 3.
    terminal.terminalHistoryUsage.mockResolvedValue({ kind: "ready", usage: usageOf(1, 2) });
    await act(async () =>
      answer({
        kind: "done",
        report: {
          answers: [
            { session: 1, answer: { kind: "cleared", cleared: { kind: "applied", kept: false } } },
            { session: 2, answer: { kind: "cleared", cleared: { kind: "notApplied" } } },
          ],
          kept: false,
          usage: usageOf(3, 2),
        },
      }),
    );

    expect(hints()).toContain("Old history cleared from 1 terminal.");
    expect(hints()).toContain("1 terminal was busy and kept its history. Try clearing again.");
    expect(size()).toBe("3.0 MB");
  });
});
