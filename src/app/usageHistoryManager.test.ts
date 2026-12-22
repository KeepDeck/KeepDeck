import { describe, expect, it, vi } from "vitest";
import { usageEvent } from "../domain/usage/history/event.testSupport";
import type { UsageRow } from "../domain/usage/history/event";
import { statusOf } from "../presentation/stats/ledgerStatus.testSupport";
import type { UsageLedgerTold } from "../ipc/usageLedger";

vi.mock("../ipc/log", () => ({ log: { error: vi.fn() } }));
import { createUsageHistoryManager } from "./usageHistoryManager";

const NOW = 1_800_000_000_000;

function harness() {
  // The rows go by what is told, never by the state's number.
  let tell: (told: Omit<UsageLedgerTold, "rev">) => void = () => {};
  const subscribe = vi.fn((onTold: (told: UsageLedgerTold) => void) => {
    tell = (told) => onTold({ ...told, rev: 0 });
    return Promise.resolve();
  });
  const manager = createUsageHistoryManager(subscribe);
  void manager.init();
  const all = (rows: UsageRow[], over: { complete?: boolean; perModelSince?: number | null } = {}) =>
    tell({ status: statusOf(), change: { kind: "all", rows, complete: true, perModelSince: null, ...over } });
  const changed = (...rows: UsageRow[]) => tell({ status: statusOf(), change: { kind: "rows", rows } });
  return { manager, subscribe, all, changed, tell: (told: Omit<UsageLedgerTold, "rev">) => tell(told) };
}

describe("usageHistoryManager", () => {
  it("hears the ledger once, and shows what it was told", () => {
    const { manager, subscribe, all } = harness();
    void manager.init();
    expect(subscribe).toHaveBeenCalledTimes(1);
    const row = usageEvent({ eventId: "bucket-1", count: 4 });
    all([row], { perModelSince: NOW - 60_000 });
    expect(manager.getSnapshot()).toMatchObject({ ready: true, status: statusOf(), complete: true, perModelSince: NOW - 60_000 });
    expect(manager.getSnapshot().ledger.events).toEqual([row]);
  });

  it("is not ready while the ledger loads: no figures are not zero figures", () => {
    const { manager, tell } = harness();
    expect(manager.getSnapshot()).toMatchObject({ ready: false, status: null });
    tell({ status: statusOf({ loading: true }), change: null });
    expect(manager.getSnapshot()).toMatchObject({ ready: false, complete: false });
  });

  it("is ready without rows once it knows why there are none, and complete only with them", () => {
    const { manager, tell, all } = harness();
    tell({ status: statusOf({ loading: true, trouble: { code: "refused" } }), change: null });
    expect(manager.getSnapshot()).toMatchObject({ ready: true, complete: false });
    all([]);
    expect(manager.getSnapshot()).toMatchObject({ ready: true, complete: true, status: { trouble: null } });
    all([], { complete: false });
    expect(manager.getSnapshot().complete).toBe(false);
  });

  it("says that the ledger is not heard when its channel cannot be opened", async () => {
    const manager = createUsageHistoryManager(() => Promise.reject(new Error("no door")));
    await manager.init();
    expect(manager.getSnapshot()).toMatchObject({ ready: true, complete: false, status: { trouble: { code: "stopped" } } });
  });

  it("puts a changed row in the place of its earlier self and a new one at the end, without a copy", () => {
    const { manager, all, changed } = harness();
    const [first, second] = [usageEvent({ eventId: "a", tokens: { input: 1 } }), usageEvent({ eventId: "b" })];
    all([first, second], { perModelSince: NOW });
    const before = manager.getSnapshot().ledger;
    const [grown, fresh] = [usageEvent({ eventId: "a", tokens: { input: 5 } }), usageEvent({ eventId: "c" })];
    changed(grown, fresh);
    const after = manager.getSnapshot();
    expect(after.ledger.events).toEqual([grown, second, fresh]);
    expect(after.ledger.events).toBe(before.events);
    // The view is what tells a reader that it changed.
    expect(after.ledger.version).toBe(before.version + 1);
    expect(after).toMatchObject({ complete: true, perModelSince: NOW });
    const later = usageEvent({ eventId: "c", tokens: { input: 9 } });
    changed(later);
    expect(manager.getSnapshot().ledger.events).toEqual([grown, second, later]);
  });

  it("takes a ledger told anew in the place of everything, in a new array", () => {
    const { manager, all } = harness();
    all([usageEvent({ eventId: "a" }), usageEvent({ eventId: "b" })]);
    const before = manager.getSnapshot().ledger.events;
    const only = usageEvent({ eventId: "b" });
    all([only]);
    expect(manager.getSnapshot().ledger.events).toEqual([only]);
    expect(manager.getSnapshot().ledger.events).not.toBe(before);
  });

  it("keeps the view of the rows when only the status changed", () => {
    const { manager, all, tell } = harness();
    all([usageEvent()]);
    const { ledger } = manager.getSnapshot();
    const heard = vi.fn();
    manager.subscribe(heard);
    tell({ status: statusOf({ delayed: 2 }), change: null });
    expect(heard).toHaveBeenCalledTimes(1);
    expect(manager.getSnapshot().ledger).toBe(ledger);
    expect(manager.getSnapshot().status?.delayed).toBe(2);
  });
});
