import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { reportedLimits } from "@keepdeck/plugin-api";
import { serializeUsageCache } from "../domain/usage";
import { createUsageManager, type UsageManager } from "./usageManager";
import {
  initUsagePersistence,
  USAGE_SAVE_DEBOUNCE_MS,
} from "./usagePersistence";

const ipc = vi.hoisted(() => ({
  loadUsageCache: vi.fn(),
  saveUsageCache: vi.fn<(json: string) => Promise<void>>(),
}));
vi.mock("../ipc/usage", () => ({
  loadUsageCache: ipc.loadUsageCache,
  saveUsageCache: ipc.saveUsageCache,
}));

const SNAPSHOT = serializeUsageCache(
  new Map([
    [
      "claude",
      {
        account: {
          kind: "reported" as const,
          windows: [{ usedPct: 42, resetsAt: null, windowMinutes: 300 }],
          reportedAt: 1_000,
          sourcePaneId: "",
        },
        statedAt: 1_000,
      },
    ],
  ]),
);

/** Let queued promise callbacks run. */
const settle = () => new Promise<void>((r) => setTimeout(r, 0));

describe("initUsagePersistence", () => {
  let dispose: (() => void) | null = null;
  let usage: UsageManager;

  beforeEach(() => {
    usage = createUsageManager();
    ipc.loadUsageCache.mockReset().mockResolvedValue(null);
    ipc.saveUsageCache.mockReset().mockResolvedValue(undefined);
  });

  afterEach(() => {
    dispose?.();
    dispose = null;
    vi.useRealTimers();
  });

  it("hydrates the stored snapshot into the store", async () => {
    ipc.loadUsageCache.mockResolvedValue(SNAPSHOT);
    dispose = initUsagePersistence(usage);
    await settle();
    expect(usage.getSnapshot().accounts.get("claude")).toMatchObject({
      kind: "reported",
      reportedAt: 1_000,
    });
  });

  it("never downgrades live data that beat the load, and does not echo-save the boot hydration", async () => {
    let resolveLoad!: (json: string) => void;
    ipc.loadUsageCache.mockImplementation(
      () => new Promise<string>((r) => (resolveLoad = r)),
    );
    dispose = initUsagePersistence(usage);
    // A live report lands FIRST, fresher than the snapshot.
    usage.setAccount("claude", {
      kind: "reported",
      windows: [],
      reportedAt: 9_999,
      sourcePaneId: "pane-1",
    });
    resolveLoad(SNAPSHOT);
    await settle();
    expect(usage.getSnapshot().accounts.get("claude")).toMatchObject({
      reportedAt: 9_999,
    });
  });

  it("does not write the cache back at itself on a quiet boot", async () => {
    vi.useFakeTimers();
    ipc.loadUsageCache.mockResolvedValue(SNAPSHOT);
    dispose = initUsagePersistence(usage);
    await vi.advanceTimersByTimeAsync(0); // let the load land
    await vi.advanceTimersByTimeAsync(USAGE_SAVE_DEBOUNCE_MS * 2);
    expect(ipc.saveUsageCache).not.toHaveBeenCalled();
  });

  it("saves account changes on the debounce", async () => {
    vi.useFakeTimers();
    dispose = initUsagePersistence(usage);
    await vi.advanceTimersByTimeAsync(0);
    usage.setAccount("codex", {
      kind: "reported",
      windows: [],
      reportedAt: 5,
      sourcePaneId: "",
    });
    expect(ipc.saveUsageCache).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(USAGE_SAVE_DEBOUNCE_MS);
    expect(ipc.saveUsageCache).toHaveBeenCalledTimes(1);
    expect(ipc.saveUsageCache.mock.calls[0][0]).toContain("codex");
  });

  it("keeps across a restart when the windows were last stated whole, so a delayed report still lands", async () => {
    vi.useFakeTimers();
    const week = { usedPct: 10, resetsAt: 9_000_000, windowMinutes: 10_080 };
    const five = { usedPct: 3, resetsAt: 8_000_000, windowMinutes: 300 };
    dispose = initUsagePersistence(usage);
    await vi.advanceTimersByTimeAsync(0);
    // A whole poll at 50 names both; one at 100 names the week alone — the
    // 5h window is gone; a session event at 120 names the week again, which
    // says nothing of anything else.
    usage.setAccount("codex", reportedLimits([week, five], 50));
    usage.setAccount("codex", reportedLimits([week], 100));
    usage.setAccount("codex", reportedLimits([{ ...week, usedPct: 11 }], 120, { partial: true }));
    await vi.advanceTimersByTimeAsync(USAGE_SAVE_DEBOUNCE_MS);
    const saved = ipc.saveUsageCache.mock.lastCall?.[0];
    expect(saved).toBeDefined();
    dispose();

    // The restart, then the 5h window from an event stamped at 110 — after
    // the last whole statement, so it joins, as it would have before.
    const restarted = createUsageManager();
    ipc.loadUsageCache.mockResolvedValue(saved);
    dispose = initUsagePersistence(restarted);
    await vi.advanceTimersByTimeAsync(0);
    const lengths = () => {
      const account = restarted.getSnapshot().accounts.get("codex");
      return account?.kind === "reported" ? account.windows.map((window) => window.windowMinutes) : null;
    };
    // Restored as the account it was — not as the report that restored it.
    expect(restarted.getSnapshot().accounts.get("codex")).not.toHaveProperty("partial");
    // An event from before the poll that removed the 5h window cannot bring
    // it back, after the restart as before it.
    restarted.setAccount("codex", reportedLimits([five], 80, { partial: true }));
    expect(lengths()).toEqual([10_080]);
    restarted.setAccount("codex", reportedLimits([five], 110, { partial: true }));
    expect(lengths()).toEqual([10_080, 300]);
  });

  it("keeps an account with no limits across a restart, so a replayed cap stays gone", async () => {
    vi.useFakeTimers();
    const five = { usedPct: 72, resetsAt: 8_000_000, windowMinutes: 300 };
    dispose = initUsagePersistence(usage);
    await vi.advanceTimersByTimeAsync(0);
    // A 5h cap, then a whole read at 100 that names no limit at all.
    usage.setAccount("codex", reportedLimits([five], 50));
    usage.setAccount("codex", reportedLimits([], 100));
    await vi.advanceTimersByTimeAsync(USAGE_SAVE_DEBOUNCE_MS);
    const saved = ipc.saveUsageCache.mock.lastCall?.[0];
    dispose();

    const restarted = createUsageManager();
    ipc.loadUsageCache.mockResolvedValue(saved);
    dispose = initUsagePersistence(restarted);
    await vi.advanceTimersByTimeAsync(0);
    // A session event from before that read, swept at startup.
    restarted.setAccount("codex", reportedLimits([five], 80, { partial: true }));
    expect(restarted.getSnapshot().accounts.get("codex")).toMatchObject({ kind: "reported", windows: [] });
  });

  it("saves a late whole report that moves only when the windows were stated whole", async () => {
    vi.useFakeTimers();
    const week = { usedPct: 10, resetsAt: 9_000_000, windowMinutes: 10_080 };
    const five = { usedPct: 3, resetsAt: 8_000_000, windowMinutes: 300 };
    dispose = initUsagePersistence(usage);
    await vi.advanceTimersByTimeAsync(0);
    usage.setAccount("codex", reportedLimits([week], 50));
    usage.setAccount("codex", reportedLimits([{ ...week, usedPct: 11 }], 120, { partial: true }));
    await vi.advanceTimersByTimeAsync(USAGE_SAVE_DEBOUNCE_MS);
    const before = usage.getSnapshot().accounts;
    // A poll stamped 100 lands late: its week is older than the one held, so
    // no account moves — but the account was stated whole later than before.
    usage.setAccount("codex", reportedLimits([week], 100));
    expect(usage.getSnapshot().accounts).toBe(before);
    await vi.advanceTimersByTimeAsync(USAGE_SAVE_DEBOUNCE_MS);
    const saved = ipc.saveUsageCache.mock.lastCall?.[0];
    dispose();

    // After the restart a 5h event stamped 75 — before that statement —
    // cannot bring back a window it left out.
    const restarted = createUsageManager();
    ipc.loadUsageCache.mockResolvedValue(saved);
    dispose = initUsagePersistence(restarted);
    await vi.advanceTimersByTimeAsync(0);
    restarted.setAccount("codex", reportedLimits([five], 75, { partial: true }));
    const account = restarted.getSnapshot().accounts.get("codex");
    expect(account?.kind === "reported" ? account.windows.map((window) => window.windowMinutes) : null).toEqual([10_080]);
  });
});
