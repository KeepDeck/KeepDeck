import { describe, expect, it, vi } from "vitest";
import type { AccountUsage, UsageWindow } from "../domain/usage";
import {
  decodeWindowReport,
  encodeWindowReport,
  storedReportKey,
  type WindowReport,
} from "../domain/usage/reportJournal";
import { accountWindowForecasts } from "../domain/usage/windowForecast";
import { reportedLimits } from "@keepdeck/plugin-api";
import { createUsageManager } from "./usageManager";
import { gatedLimitsNormalizer, gatedLimitsReport } from "./gatedLimits.testSupport";
import { createWindowReportJournal } from "./windowReportJournal";

import {
  TEST_NOW,
  windowReport,
} from "../domain/usage/reportJournal.testSupport";
import { present } from "@keepdeck/plugin-api/testing";

const NOW = TEST_NOW;
const MIN = 60_000;

const account = (
  windows: UsageWindow[],
  reportedAt = NOW,
): AccountUsage => ({
  kind: "reported",
  windows,
  reportedAt,
  sourcePaneId: "pane-1",
});

function fakeUsage() {
  let accounts = new Map<string, AccountUsage>();
  const listeners = new Set<() => void>();
  return {
    getSnapshot: () => ({ accounts }),
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    set(next: Map<string, AccountUsage>) {
      accounts = next;
      for (const listener of [...listeners]) listener();
    },
  };
}

function build(loaded: string[] = []) {
  const usage = fakeUsage();
  const ipc = {
    loadUsageReports: vi.fn(async () => loaded),
    appendUsageReports: vi.fn(async (_lines: string[]) => {}),
    compactUsageReports: vi.fn(async (_lines: string[]) => {}),
  };
  const journal = createWindowReportJournal({ ipc, usage, now: () => NOW });
  return { journal, ipc, usage };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/** This file's records default fresher and fuller than the shared builder
 * — stated as overrides so the divergence is visible, not a fork. */
const stored = (over: Partial<WindowReport> = {}): WindowReport =>
  windowReport({ usedPct: 40, reportedAt: NOW - 20 * MIN, ...over });

describe("windowReportJournal", () => {
  it("captures accepted reports per window, applying the write policy", async () => {
    const { journal, ipc, usage } = build();
    journal.start();
    await settle();

    usage.set(
      new Map([
        [
          "claude",
          account([
            { usedPct: 41, resetsAt: NOW + 155 * MIN, windowMinutes: 300 },
            { usedPct: 12, resetsAt: NOW + 4 * 24 * 60 * MIN, windowMinutes: 10_080 },
          ]),
        ],
      ]),
    );
    await settle();
    expect(ipc.appendUsageReports).toHaveBeenCalledTimes(1);
    expect(ipc.appendUsageReports.mock.calls[0][0]).toHaveLength(2);

    // The same snapshot again — chatter, nothing recorded.
    usage.set(usage.getSnapshot().accounts);
    await settle();
    expect(ipc.appendUsageReports).toHaveBeenCalledTimes(1);

    const snapshot = journal.getSnapshot();
    expect(snapshot.ready).toBe(true);
    expect([...snapshot.byKey.keys()]).toHaveLength(2);
  });

  it("journals a window a partial report left alone as of its reading, not as a new one", async () => {
    const { journal, ipc, usage } = build();
    journal.start();
    await settle();
    const week = { usedPct: 41, resetsAt: NOW + 4 * 24 * 60 * MIN, windowMinutes: 10_080 };
    const month = { usedPct: 32, resetsAt: NOW + 20 * 24 * 60 * MIN, windowMinutes: 43_200 };
    usage.set(new Map([["codex", account([week, month], NOW - 30 * MIN)]]));
    await settle();
    // Half an hour later the week moves; the month is the same reading —
    // re-stamped, it would be a heartbeat saying nothing was spent.
    usage.set(new Map([["codex", account([{ ...week, usedPct: 44 }, { ...month, readAt: NOW - 30 * MIN }])]]));
    await settle();
    const lines = ipc.appendUsageReports.mock.calls.flatMap((call) => call[0]).map((line) => decodeWindowReport(line));
    expect(lines.map((line) => [line?.windowMinutes, line?.usedPct])).toEqual([[10_080, 41], [43_200, 32], [10_080, 44]]);
  });

  it("records which pane's claim each point came from, and survives without it", async () => {
    const { ipc, journal, usage } = build();
    journal.start();
    await settle();
    const week = { usedPct: 12, resetsAt: NOW + 4 * 24 * 60 * MIN, windowMinutes: 10_080 };
    usage.set(new Map([["claude", account([week])]]));
    // A claim no pane made (a poll, the restored cache) names none.
    usage.set(
      new Map([["codex", { ...account([week]), sourcePaneId: "" }]]),
    );
    await settle();
    const [claude, codex] = ipc.appendUsageReports.mock.calls
      .flatMap(([lines]) => lines)
      .map((line) => present(decodeWindowReport(line), "a decoded window report"));
    expect(claude).toMatchObject({ agent: "claude", sourcePaneId: "pane-1" });
    expect(codex).not.toHaveProperty("sourcePaneId");

    // Older records carry no source and still decode; a malformed source is
    // dropped without dropping the record. The source is never identity.
    const legacy = JSON.stringify({ ...stored(), sourcePaneId: undefined });
    expect(decodeWindowReport(legacy)).toEqual(stored());
    expect(
      decodeWindowReport(JSON.stringify({ ...stored(), sourcePaneId: 7 })),
    ).toEqual(stored());
  });

  it("never journals an idle pane's frozen limits — the sawtooth, end to end", async () => {
    // The real chain: a gated normalizer → usage manager's activity gate →
    // this journal. The active pane is witnessed at 69%; the idle pane
    // re-sends its frozen 67% on every refresh, newer-dated each time.
    const usage = createUsageManager();
    usage.registerNormalizer("claude", gatedLimitsNormalizer);
    const ipc = {
      loadUsageReports: vi.fn(async () => [] as string[]),
      appendUsageReports: vi.fn(async (_lines: string[]) => {}),
      compactUsageReports: vi.fn(async (_lines: string[]) => {}),
    };
    const journal = createWindowReportJournal({ ipc, usage, now: () => NOW });
    journal.start();
    await settle();
    const line = (session: string, pct: number, cost: number, apiMs: number) =>
      gatedLimitsReport("claude", session, pct, cost, apiMs, NOW + 3 * 24 * 60 * MIN);
    usage.report("active", line("a", 68, 1, 1_000), NOW - 20 * MIN);
    usage.report("active", line("a", 69, 2, 2_000), NOW - 15 * MIN);
    for (let index = 0; index < 4; index += 1) {
      usage.report(
        "idle",
        { ...line("b", 67, 0.5, 500), sourceMtimeMs: NOW - (9 - index) * MIN },
        NOW - (10 - index) * MIN,
      );
    }
    await settle();
    const points = ipc.appendUsageReports.mock.calls
      .flatMap(([lines]) => lines)
      .map((line) => present(decodeWindowReport(line), "a decoded window report"));
    expect(points.map((point) => [point.usedPct, point.sourcePaneId])).toEqual([
      [69, "active"],
    ]);
  });

  it("keeps array identity fresh on append — memo consumers see changes", async () => {
    const { journal, usage } = build();
    journal.start();
    await settle();
    const windows = [{ usedPct: 10, resetsAt: NOW + 155 * MIN, windowMinutes: 300 }];
    usage.set(new Map([["claude", account(windows, NOW - MIN)]]));
    const key = [...journal.getSnapshot().byKey.keys()][0];
    const before = journal.getSnapshot().byKey.get(key);
    usage.set(
      new Map([
        ["claude", account([{ ...windows[0], usedPct: 11 }], NOW)],
      ]),
    );
    const after = journal.getSnapshot().byKey.get(key);
    expect(after).not.toBe(before);
    expect(after).toHaveLength(2);
  });

  it("journals BOTH duration-less windows of one report under distinct keys", async () => {
    const { journal, ipc, usage } = build();
    journal.start();
    await settle();
    // codex's duration-less pair — the identity tuple alone collides.
    usage.set(
      new Map([
        [
          "codex",
          account([
            { usedPct: 30, resetsAt: NOW + 100 * MIN, windowMinutes: null },
            { usedPct: 88, resetsAt: NOW + 900 * MIN, windowMinutes: null },
          ]),
        ],
      ]),
    );
    await settle();
    expect(ipc.appendUsageReports.mock.calls[0][0]).toHaveLength(2);
    const snapshot = journal.getSnapshot();
    expect([...snapshot.byKey.keys()]).toHaveLength(2);
    const series = [...snapshot.byKey.values()];
    expect(series[0][0].usedPct).toBe(30);
    expect(series[1][0].usedPct).toBe(88);
    expect(series[1][0].ordinal).toBe(1); // travels into the stored record
  });

  it("keeps each named limit's history its own when a whole report drops another", async () => {
    // The finding, end to end: codex's duration-less pair through the
    // usage manager, this journal and the forecast. A whole report without
    // the primary once handed its history to the secondary, by order.
    const usage = createUsageManager();
    const ipc = {
      loadUsageReports: vi.fn(async () => [] as string[]),
      appendUsageReports: vi.fn(async (_lines: string[]) => {}),
      compactUsageReports: vi.fn(async (_lines: string[]) => {}),
    };
    const journal = createWindowReportJournal({ ipc, usage, now: () => NOW });
    journal.start();
    await settle();
    const limit = (meter: string, usedPct: number, resetsAt: number): UsageWindow => ({ usedPct, resetsAt, windowMinutes: null, meter });
    usage.setAccount("codex", reportedLimits([limit("codex/primary", 30, NOW + 100 * MIN), limit("codex/secondary", 88, NOW + 900 * MIN)], NOW - 20 * MIN));
    usage.setAccount("codex", reportedLimits([limit("codex/secondary", 89, NOW + 900 * MIN)], NOW - 10 * MIN));
    await settle();
    const account = present(usage.getSnapshot().accounts.get("codex"), "codex's account");
    const [row] = [...accountWindowForecasts("codex", account, journal.getSnapshot().byKey, NOW).values()];
    expect(row?.reports.map((report) => [report.meter, report.usedPct])).toEqual([
      ["codex/secondary", 88],
      ["codex/secondary", 89],
    ]);
    // Written with its meter, each record files back under its own key.
    const written = ipc.appendUsageReports.mock.calls.flatMap(([lines]) => lines).map((line) => present(decodeWindowReport(line), "a record"));
    expect(written.filter((record) => storedReportKey(record) === row?.key).map((record) => record.usedPct)).toEqual([88, 89]);
  });

  it("journals how late each reading can have been taken — live or restored alike", async () => {
    const usage = createUsageManager();
    const ipc = {
      loadUsageReports: vi.fn(async () => [] as string[]),
      appendUsageReports: vi.fn(async (_lines: string[]) => {}),
      compactUsageReports: vi.fn(async (_lines: string[]) => {}),
    };
    const journal = createWindowReportJournal({ ipc, usage, now: () => NOW });
    journal.start();
    await settle();
    const fiveHours = (usedPct: number, over: Partial<UsageWindow> = {}): UsageWindow => ({ usedPct, resetsAt: NOW + 100 * MIN, windowMinutes: 300, ...over });
    // A poll sent twenty minutes ago and answered three seconds later.
    usage.setAccount("kimi", reportedLimits([fiveHours(30)], NOW - 20 * MIN), NOW - 20 * MIN + 3_000);
    // A session's reading, read when it says.
    usage.setAccount("claude", reportedLimits([fiveHours(40)], NOW - 10 * MIN));
    // Restored from the cache: a poll's reading as it was kept, and one kept
    // before its timing was — unknown, as an old record's.
    usage.restoreAccount("codex", { account: reportedLimits([fiveHours(50, { readBy: NOW - 15 * MIN + 2_000 })], NOW - 15 * MIN), statedAt: NOW - 15 * MIN });
    usage.restoreAccount("gemini", { account: reportedLimits([fiveHours(60)], NOW - 15 * MIN), statedAt: NOW - 15 * MIN });
    await settle();
    const written = ipc.appendUsageReports.mock.calls.flatMap(([lines]) => lines).map((line) => present(decodeWindowReport(line), "a record"));
    expect(written.map((record) => [record.agent, record.flightMs])).toEqual([
      ["kimi", 3_000],
      ["claude", 0],
      ["codex", 2_000],
      ["gemini", undefined],
    ]);
  });

  it("journals a reading stamped past the clock as read now — never a key the replay guard then locks", async () => {
    const { journal, ipc, usage } = build();
    journal.start();
    await settle();
    // A cache written before the clock moved back half a minute.
    const ahead = { usedPct: 41, resetsAt: NOW + 155 * MIN, windowMinutes: 300, readBy: NOW + 30_000 };
    usage.set(new Map([["claude", account([ahead], NOW + 30_000)]]));
    await settle();
    const [record] = ipc.appendUsageReports.mock.calls.flatMap(([lines]) => lines).map((line) => decodeWindowReport(line));
    expect(record).toMatchObject({ reportedAt: NOW, flightMs: 0 });
  });

  it("refuses dead-on-arrival records at the door — no write loop", async () => {
    const { journal, ipc, usage } = build();
    journal.start();
    await settle();
    // A cached account restored 100h later: its 5h window is far beyond
    // retention. Pre-fix this line re-appended on EVERY store emit.
    const aged = new Map([
      [
        "claude",
        account(
          [{ usedPct: 41, resetsAt: NOW - 99 * 60 * MIN, windowMinutes: 300 }],
          NOW - 100 * 60 * MIN,
        ),
      ],
    ]);
    usage.set(aged);
    usage.set(aged);
    usage.set(aged);
    await settle();
    expect(ipc.appendUsageReports).not.toHaveBeenCalled();
    expect(journal.getSnapshot().byKey.size).toBe(0);
  });

  it("revives after dispose instead of playing dead", async () => {
    const { journal, ipc, usage } = build();
    journal.start();
    await settle();
    journal.dispose();
    journal.start();
    await settle();
    usage.set(
      new Map([
        [
          "claude",
          account([{ usedPct: 5, resetsAt: NOW + 155 * MIN, windowMinutes: 300 }]),
        ],
      ]),
    );
    await settle();
    expect(ipc.appendUsageReports).toHaveBeenCalledTimes(1);
  });

  it("loads, sorts, prunes and compacts a damaged journal once", async () => {
    const aged = stored({ reportedAt: NOW - 100 * 60 * MIN }); // beyond 7.5h keep
    const fresh = stored();
    const { journal, ipc } = build([
      encodeWindowReport(fresh),
      "torn{",
      encodeWindowReport(aged),
    ]);
    journal.start();
    await settle();

    const key = [...journal.getSnapshot().byKey.keys()][0];
    expect(journal.getSnapshot().byKey.get(key)).toEqual([fresh]);
    expect(ipc.compactUsageReports).toHaveBeenCalledTimes(1);
    expect(ipc.compactUsageReports.mock.calls[0][0]).toEqual([
      encodeWindowReport(fresh),
    ]);
  });

  it("does not rewrite a healthy journal", async () => {
    const { journal, ipc } = build([encodeWindowReport(stored())]);
    journal.start();
    await settle();
    expect(ipc.compactUsageReports).not.toHaveBeenCalled();
  });

  it("ignores non-reported accounts and goes quiet after dispose", async () => {
    const { journal, ipc, usage } = build();
    journal.start();
    await settle();
    usage.set(
      new Map([
        ["codex", { kind: "unavailable", reason: "api-key", reportedAt: NOW }],
      ]),
    );
    expect(ipc.appendUsageReports).not.toHaveBeenCalled();

    journal.dispose();
    usage.set(
      new Map([
        [
          "claude",
          account([{ usedPct: 5, resetsAt: NOW + 155 * MIN, windowMinutes: 300 }]),
        ],
      ]),
    );
    expect(ipc.appendUsageReports).not.toHaveBeenCalled();
  });

  it("starts empty when the journal is unreadable, instead of never starting", async () => {
    const usage = fakeUsage();
    const journal = createWindowReportJournal({
      ipc: {
        loadUsageReports: async () => {
          throw new Error("io");
        },
        appendUsageReports: async () => {},
        compactUsageReports: async () => {},
      },
      usage,
      now: () => NOW,
    });
    journal.start();
    await settle();
    expect(journal.getSnapshot().ready).toBe(true);
  });
});
