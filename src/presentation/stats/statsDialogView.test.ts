import { describe, expect, it } from "vitest";
import { usageEvent } from "../../domain/usage/history/event.testSupport";
import { statusOf } from "./ledgerStatus.testSupport";
import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { figuresPanelView, limitsPanelView, statsHeaderView, statsPanelView, statsRange, type StatsFigures, type StatsHistoryState } from "./statsDialogView";
import { breakdownReply, menuAnswer, overviewReply, replyOf, sumOf, weeklyReply } from "./usageReply.testSupport";

/** A ledger with one row. */
const ROWS = [usageEvent()];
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

  it("idles all of it while the usage counted twice stands in the tab's place, which stays marked", () => {
    const view = statsHeaderView("overview", 7, "spend", true);
    expect([view.measure.idle, view.period.idle]).toEqual([true, true]);
    expect(view.tabs.filter((tab) => tab.active).map((tab) => tab.id)).toEqual(["overview"]);
    expect(statsRange("overview", overviewReply(), true)).toBe("All time · all workspaces");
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

describe("what the numbers cover, in the header", () => {
  const range = (said: Parameters<typeof overviewReply>[0]) => statsRange("overview", overviewReply(said));
  const sessions = (count: number) => sumOf({ input: 1 }, { sessions: count });

  it("is the answer's own days, on Overview with how many sessions used them", () => {
    expect(range({ sum: sessions(120) })).toBe("16 – 22 Dec · 120 sessions");
    expect(range({ sum: sessions(1) })).toBe("16 – 22 Dec · 1 session");
    expect(range({ sum: sessions(9), period: 1, answer: { first: "2026-12-22" } })).toBe("Today, 22 Dec · 9 sessions");
    expect(range({ sum: sessions(2_360), period: "all", answer: { first: "2026-02-02" } })).toBe("All time · 2,360 sessions");
    expect(statsRange("breakdown", breakdownReply({ sum: sessions(120) }))).toBe("16 – 22 Dec");
  });

  it("is the days alone without usage, and nothing while there is no answer", () => {
    expect(range({ answer: { used: false } })).toBe("16 – 22 Dec");
    expect([statsRange("overview", null), statsRange("overview", replyOf([menuAnswer([])]))]).toEqual([null, null]);
  });

  it("is a tab's own note where no answer fills it", () => {
    expect(statsRange("limits", null)).toBe("Account-wide · each window runs on its provider's clock");
    expect(statsRange("achievements", overviewReply())).toBe("All time · all workspaces");
    expect(statsRange("weekly", weeklyReply())).toBe("Calendar weeks, local time · all workspaces");
  });
});

describe("the panel of a tab the answers fill", () => {
  const TROUBLE = statusOf({ trouble: { code: "full" } });
  const shown = (reply: UsageReply | null, { status = statusOf(), ...over }: Partial<StatsFigures> & { status?: LedgerStatus | null } = {}) =>
    figuresPanelView("overview", { reply, current: true, failedAt: null, ...over }, status, false);

  it("waits in words while the history loads, and without any for the first answer", () => {
    for (const status of [null, statusOf({ loading: true })]) {
      expect(shown(null, { status })).toEqual({ kind: "loading", text: "Loading usage history…" });
    }
    expect(shown(null)).toEqual({ kind: "pending" });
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

describe("Breakdown's panel", () => {
  const shown = (reply: UsageReply, status = statusOf()) => figuresPanelView("breakdown", { reply, current: true, failedAt: null }, status, false);

  it("is laid out under a warning, for it scrolls its own rows, and stays over a period without usage", () => {
    const warning = "1 entry could not be counted and is kept aside.";
    expect(shown(breakdownReply(), statusOf({ heldBack: 1 }))).toEqual({ kind: "tab", tab: "breakdown", warning, fills: true, old: false });
    expect(shown(breakdownReply({ answer: { used: false } }))).toMatchObject({ kind: "tab", fills: true });
  });
});

describe("Limits' panel", () => {
  it("waits for no usage: neither before the ledger said how it stands, nor while it loads", () => {
    for (const status of [null, statusOf({ loading: true }), statusOf()]) {
      expect(limitsPanelView(status, false)).toEqual({ kind: "tab", tab: "limits", warning: null, fills: false, old: false });
    }
  });

  it("stands under what the ledger has to say, also when that cannot be used at all", () => {
    const gone = statusOf({ trouble: { code: "gone", copies: "usage.sqlite.v4.bak" } });
    expect(limitsPanelView(gone, true)).toMatchObject({ kind: "tab", warning: expect.stringMatching(/^New usage is not being saved: the file usage\.sqlite is missing.*Backups/) });
  });
});

describe("statsPanelView", () => {
  it("waits while the history loads", () => {
    expect(statsPanelView("achievements", history({ ready: false, status: null }), false)).toEqual({
      kind: "loading",
      text: "Loading usage history…",
    });
  });

  it("shows nothing over a dead ledger, and says why", () => {
    const dead = history({ status: statusOf({ loading: true, trouble: { code: "full" } }), rows: [] });
    expect(statsPanelView("achievements", dead, false)).toEqual({
      kind: "unavailable",
      text: "Usage history is unavailable: the disk is full.",
    });
  });

  it("points to the backups of a history that cannot be read only while some are listed", () => {
    const status = statusOf({ trouble: { code: "refused" } });
    const said = "the file could not be read or written. The log says why.";
    const wayOut = " If it stays like this after a restart, a copy can be brought back: see Backups.";
    for (const [backups, words] of [[true, said + wayOut], [false, said]] as const) {
      expect(statsPanelView("achievements", history({ status, rows: [] }), backups)).toEqual({ kind: "unavailable", text: `Usage history is unavailable: ${words}` });
      expect(statsPanelView("achievements", history({ status }), backups)).toMatchObject({ kind: "tab", warning: `New usage is not being saved: ${words}` });
    }
  });

  it("says above the tab what the ledger has to say beside its figures", () => {
    expect(statsPanelView("achievements", history({ status: statusOf({ trouble: { code: "full" } }) }), false)).toMatchObject({
      kind: "tab",
      warning: "New usage is not being saved: the disk is full.",
    });
  });
});
