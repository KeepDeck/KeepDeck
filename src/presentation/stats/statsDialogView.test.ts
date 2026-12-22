import { describe, expect, it } from "vitest";
import { TEST_NOW, usageEvent } from "../../domain/usage/history/event.testSupport";
import { statusOf } from "./ledgerStatus.testSupport";
import { inZone } from "../../domain/usage/time.testSupport";
import type { StatsPeriod } from "../../domain/usage/stats/period";
import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { overviewPanelView, statsHeaderView, statsPanelView, statsRange, type StatsFigures, type StatsHistoryState } from "./statsDialogView";
import { menuAnswer, overviewReply, replyOf } from "./usageReply.testSupport";

/** A ledger with one row a moment ago — in this period, in workspace A. */
const ROWS = [usageEvent({ occurredAt: TEST_NOW - 60_000, workspaceName: "A" })];
const SCOPE = { period: 7 as const, now: TEST_NOW, workspace: null, backups: false };
const history = (over: Partial<StatsHistoryState> = {}): StatsHistoryState => ({
  ready: true,
  status: statusOf(),
  rows: ROWS,
  ...over,
});

describe("statsHeaderView", () => {
  it("offers every calendar period in order with the selected one pressed", () => {
    const view = statsHeaderView("overview", 30, "spend");
    expect(view.period.label).toBe("Statistics period");
    expect(view.period.choices.map((period) => [period.label, period.active, period.value])).toEqual([
      ["Today", false, 1],
      ["7 days", false, 7],
      ["30 days", true, 30],
      ["90 days", false, 90],
      ["All", false, "all"],
    ]);
    expect(view.period.idle).toBe(false);
  });

  it("offers what the numbers count first, idle only where a tab counts in neither", () => {
    const view = statsHeaderView("overview", 7, "tokens");
    expect(view.measure.choices.map((choice) => [choice.label, choice.active, choice.value])).toEqual([
      ["Spend", false, "spend"],
      ["Tokens", true, "tokens"],
    ]);
    expect(view.measure.idle).toBe(false);
    // Badges count by their own rules: the choice stands, idle.
    expect(statsHeaderView("achievements", 7, "tokens").measure).toMatchObject({ idle: true });
    // Limits are the provider's percent, and its bars count tokens: idle too.
    expect(statsHeaderView("limits", 7, "spend").measure).toMatchObject({ idle: true });
  });

  it("idles the switcher on a tab that never reads it", () => {
    const view = statsHeaderView("limits", 7, "spend");
    expect(view.period.idle).toBe(true);
    expect(statsHeaderView("achievements", 7, "spend").period.idle).toBe(true);
  });

  it("names every tab and marks the selected one", () => {
    expect(statsHeaderView("breakdown", 7, "spend").tabs.map((tab) => [tab.label, tab.active])).toEqual([
      ["Overview", false],
      ["Breakdown", true],
      ["Limits", false],
      ["Weekly", false],
      ["Achievements", false],
    ]);
  });
});

describe("statsRange", () => {
  const NOW = Date.parse("2026-11-10T21:45:00+02:00");

  it("names the calendar days a tab cuts its rows by", () => {
    inZone("Asia/Nicosia", () => {
      const range = (period: StatsPeriod) => statsRange("breakdown", period, NOW, "of an answer");
      expect([range(7), range(1), range("all")]).toEqual(["Nov 4 – Nov 10", "Today, Nov 10", "All time"]);
    });
  });

  it("is what the answer says where the core tells the figures, else the tab's own note", () => {
    expect([statsRange("overview", 7, NOW, "of an answer"), statsRange("overview", 7, NOW, null)]).toEqual(["of an answer", null]);
    expect(statsRange("limits", 7, NOW, null)).toBe("Account-wide · each window runs on its provider's clock");
    expect(statsRange("achievements", 7, NOW, null)).toBe("All time · all workspaces");
  });
});

describe("Overview's panel", () => {
  const TROUBLE = statusOf({ trouble: { code: "full" } });
  const shown = (reply: UsageReply | null, { status = statusOf(), ...over }: Partial<StatsFigures> & { status?: LedgerStatus | null } = {}) =>
    overviewPanelView({ reply, current: true, failedAt: null, ...over }, status, false);

  it("waits in words while the history loads, and without any for the first answer", () => {
    for (const status of [null, statusOf({ loading: true })]) {
      expect(shown(null, { status })).toEqual({ kind: "loading", text: "Loading usage history…" });
    }
    expect(shown(null)).toEqual({ kind: "pending" });
    expect(shown(replyOf([menuAnswer([])])), "Breakdown's answer is none of it").toEqual({ kind: "pending" });
  });

  it("stays whole over a period without usage", () => {
    expect(shown(overviewReply({ answer: { used: false } }))).toEqual({ kind: "tab", tab: "overview", warning: null, fills: false, old: false });
  });

  it("marks the answer to an earlier pick", () => {
    expect(shown(overviewReply(), { current: false })).toMatchObject({ kind: "tab", old: true });
  });

  it("keeps the figures when later ones cannot be read, and says from when they are", () => {
    const reply = overviewReply({ reply: { now: new Date(2026, 11, 22, 14, 5).getTime() } });
    const failedAt = new Date(2026, 11, 22, 14, 9).getTime();
    const old = "The figures could not be updated and are those of 14:05. KeepDeck tries again by itself.";
    expect(shown(reply, { failedAt })).toMatchObject({ kind: "tab", warning: old });
    expect(shown(reply, { failedAt, status: statusOf({ heldBack: 1 }) })).toMatchObject({ warning: `1 entry could not be counted and is kept aside. ${old}` });
    expect(shown(null, { failedAt })).toEqual({ kind: "unavailable", text: "The usage figures could not be read. KeepDeck tries again by itself." });
  });

  it("says why a history that cannot be used shows nothing, and warns beside one that has rows", () => {
    const dead = { kind: "unavailable", text: "Usage history is unavailable: the disk is full." };
    expect(shown(null, { status: TROUBLE })).toEqual(dead);
    expect(shown(overviewReply({ reply: { ledgerSince: null } }), { status: TROUBLE })).toEqual(dead);
    expect(shown(overviewReply(), { status: TROUBLE })).toMatchObject({ kind: "tab", warning: "New usage is not being saved: the disk is full." });
  });
});

describe("statsPanelView", () => {
  it("waits while the history loads", () => {
    expect(statsPanelView("weekly", history({ ready: false, status: null }), SCOPE)).toEqual({
      kind: "loading",
      text: "Loading usage history…",
    });
  });

  it("blocks a ledger tab on a dead ledger, and leaves Limits to its own snapshot", () => {
    const dead = history({ status: statusOf({ loading: true, trouble: { code: "full" } }), rows: [] });
    expect(statsPanelView("achievements", dead, SCOPE)).toEqual({
      kind: "unavailable",
      text: "Usage history is unavailable: the disk is full.",
    });
    expect(statsPanelView("limits", dead, SCOPE)).toMatchObject({ kind: "tab", tab: "limits", warning: null });
  });

  it("points to the backups of a history that cannot be read only while some are listed", () => {
    const status = statusOf({ trouble: { code: "refused" } });
    const said = "the file could not be read or written. The log says why.";
    const wayOut = " If it stays like this after a restart, a copy can be brought back: see Backups.";
    for (const [backups, words] of [[true, said + wayOut], [false, said]] as const) {
      const scope = { ...SCOPE, backups };
      expect(statsPanelView("weekly", history({ status, rows: [] }), scope)).toEqual({ kind: "unavailable", text: `Usage history is unavailable: ${words}` });
      expect(statsPanelView("weekly", history({ status }), scope)).toMatchObject({ kind: "tab", warning: `New usage is not being saved: ${words}` });
    }
  });

  it("says above the tab what the ledger has to say beside its figures", () => {
    expect(statsPanelView("weekly", history({ status: statusOf({ trouble: { code: "full" } }) }), SCOPE)).toMatchObject({
      kind: "tab",
      warning: "New usage is not being saved: the disk is full.",
    });
  });

  it("lays out a tab that scrolls its own rows under a warning, and leaves the rest to the panel's scroll", () => {
    const partial = history({ status: statusOf({ heldBack: 1 }) });
    expect(statsPanelView("breakdown", partial, SCOPE)).toMatchObject({ kind: "tab", fills: true });
    expect(statsPanelView("breakdown", history(), SCOPE)).toMatchObject({ kind: "tab", fills: true });
    expect(statsPanelView("weekly", partial, SCOPE)).toMatchObject({ kind: "tab", fills: false });
  });

  it("says an empty period only for a tab whose whole body is the period", () => {
    // Nothing in the last 7 days: one row, a year back.
    const empty = history({ rows: [usageEvent({ occurredAt: TEST_NOW - 400 * 86_400_000 })] });
    expect(statsPanelView("breakdown", empty, SCOPE)).toEqual({
      kind: "empty",
      warning: null,
      text: "No usage recorded in this period yet.",
    });
    expect(statsPanelView("achievements", empty, SCOPE)).toMatchObject({ kind: "tab" });
  });
});

describe("an empty period inside a workspace", () => {
  it("is judged where the tab looks — inside the workspace it narrows to", () => {
    const elsewhere = { ...SCOPE, workspace: { kind: "token" as const, id: "B" } };
    expect(statsPanelView("breakdown", history(), elsewhere)).toMatchObject({ kind: "empty" });
    expect(statsPanelView("breakdown", history(), { ...SCOPE, workspace: { kind: "token", id: "A" } })).toMatchObject({ kind: "tab" });
  });
});
