import { describe, expect, it } from "vitest";
import { statusOf } from "./ledgerStatus.testSupport";
import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { localDayNamed } from "./calendar";
import { backLink, daysThereAre, figuresPanelView, limitsPanelView, statsHeaderView, statsRange, type StatsFigures } from "./statsDialogView";
import { achievementsReply, breakdownReply, menuAnswer, overviewReply, replyOf, sumOf, weeklyReply } from "./usageReply.testSupport";

const TODAY = localDayNamed("2026-12-22");

describe("statsHeaderView", () => {
  it("names the period on show, pale on a tab that goes by none", () => {
    expect(statsHeaderView("overview", 30, "spend", TODAY).period).toEqual({ label: "Period: 30 days", value: "30 days", title: "Pick days", idle: false });
    const idle = (["overview", "breakdown", "limits", "weekly", "achievements"] as const).map((tab) => statsHeaderView(tab, 7, "spend", TODAY).period.idle);
    expect(idle).toEqual([false, false, true, true, true]);
  });

  it("offers what the numbers count first, idle only where a tab counts in neither", () => {
    const view = statsHeaderView("overview", 7, "tokens", TODAY);
    expect(view.measure.choices.map((choice) => [choice.label, choice.active, choice.value])).toEqual([
      ["Spend", false, "spend"],
      ["Tokens", true, "tokens"],
    ]);
    expect(view.measure.idle).toBe(false);
    // Badges count by their own rules: the choice stands, idle.
    expect(statsHeaderView("achievements", 7, "tokens", TODAY).measure).toMatchObject({ idle: true });
    // Limits are the provider's percent, and its bars count tokens: idle too.
    expect(statsHeaderView("limits", 7, "spend", TODAY).measure).toMatchObject({ idle: true });
  });

  it("idles all of it while the usage counted twice stands in the tab's place, which stays marked", () => {
    const view = statsHeaderView("overview", 7, "spend", TODAY, true);
    expect([view.measure.idle, view.period.idle]).toEqual([true, true]);
    expect(view.tabs.filter((tab) => tab.active).map((tab) => tab.id)).toEqual(["overview"]);
    expect(statsRange("overview", overviewReply(), TODAY, true)).toBe("All time · all workspaces");
  });

  it("names every tab and marks the selected one", () => {
    expect(statsHeaderView("breakdown", 7, "spend", TODAY).tabs.map((tab) => [tab.label, tab.active])).toEqual([
      ["Overview", false],
      ["Breakdown", true],
      ["Limits", false],
      ["Weekly", false],
      ["Achievements", false],
    ]);
  });
});

describe("what the numbers cover, in the header", () => {
  const range = (said: Parameters<typeof overviewReply>[0], today = TODAY) => statsRange("overview", overviewReply(said), today);
  const sessions = (count: number) => sumOf({ input: 1 }, { sessions: count });

  it("is the answer's own days, on Overview with how many sessions used them", () => {
    expect(range({ sum: sessions(120) })).toBe("16 – 22 Dec · 120 sessions");
    expect(range({ sum: sessions(1) })).toBe("16 – 22 Dec · 1 session");
    expect(range({ sum: sessions(9), period: 1, answer: { first: "2026-12-22" } })).toBe("Today, 22 Dec · 9 sessions");
    expect(range({ sum: sessions(2_360), period: "all", answer: { first: "2026-02-02" } })).toBe("All time · 2,360 sessions");
    expect(statsRange("breakdown", breakdownReply({ sum: sessions(120) }), TODAY)).toBe("16 – 22 Dec");
  });

  it("says of a single day which one it is, by the reader's day now, and the year where it is not this one", () => {
    const day = (date: string, today = TODAY) => {
      const at = localDayNamed(date);
      return range({ sum: sessions(4), period: { kind: "days", first: at, last: at }, answer: { first: date, last: date } }, today);
    };
    expect([day("2026-12-22"), day("2026-12-21"), day("2026-12-16"), day("2025-12-16")]).toEqual([
      "Today, 22 Dec · 4 sessions", "Yesterday, 21 Dec · 4 sessions", "Wed, 16 Dec · 4 sessions", "Tue, 16 Dec 2025 · 4 sessions",
    ]);
    // An answer about today that outlived it.
    expect(range({ sum: sessions(4), period: 1, answer: { first: "2026-12-22" } }, localDayNamed("2026-12-23"))).toBe("Yesterday, 22 Dec · 4 sessions");
  });

  it("is the days alone without usage, and nothing while there is no answer", () => {
    expect(range({ answer: { used: false } })).toBe("16 – 22 Dec");
    expect([statsRange("overview", null, TODAY), statsRange("overview", replyOf([menuAnswer([])]), TODAY)]).toEqual([null, null]);
  });

  it("is a tab's own note where no answer fills it", () => {
    expect(statsRange("limits", null, TODAY)).toBe("Account-wide · each window runs on its provider's clock");
    expect(statsRange("achievements", overviewReply(), TODAY)).toBe("All time · all workspaces");
    expect(statsRange("weekly", weeklyReply(), TODAY)).toBe("Calendar weeks, local time · all workspaces");
  });
});

describe("the days there are to pick from", () => {
  const NOON = new Date(2026, 11, 22, 12).getTime();

  it("go from the first record to today, and are today alone while there is none", () => {
    expect(daysThereAre(overviewReply(), NOON)).toEqual({ first: localDayNamed("2026-02-02"), last: TODAY });
    expect([daysThereAre(null, NOON), daysThereAre(overviewReply({ reply: { ledgerSince: null } }), NOON)]).toEqual([{ first: TODAY, last: TODAY }, { first: TODAY, last: TODAY }]);
    expect(daysThereAre(overviewReply({ reply: { ledgerSince: "2027-01-05" } }), NOON), "a first record of a wrong clock").toEqual({ first: TODAY, last: TODAY });
  });
});

describe("the way back from an opened day", () => {
  const day = localDayNamed("2026-12-16");
  const days = { kind: "days", first: localDayNamed("2026-12-08"), last: localDayNamed("2026-12-14") } as const;

  it("is called by where it leads", () => {
    expect(backLink({ from: "overview", day, period: 7 }, "overview", TODAY)).toBe("← 7 days");
    expect(backLink({ from: "overview", day, period: days }, "breakdown", TODAY)).toBe("← 8 – 14 Dec");
    expect(backLink({ from: "weekly", day, period: 7 }, "overview", TODAY)).toBe("← Weekly");
  });

  it("is none where no day was opened, and where the panel goes by no period", () => {
    const visit = { from: "overview", day, period: 7 } as const;
    expect([backLink(null, "overview", TODAY), backLink(visit, "limits", TODAY), backLink(visit, "overview", TODAY, true)]).toEqual([null, null, null]);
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

describe("Achievements' panel", () => {
  const shown = (reply: UsageReply | null, status = statusOf()) => figuresPanelView("achievements", { reply, current: true, failedAt: null }, status, false);

  it("loads until it is known what was won, then stands, of an empty history too", () => {
    expect(shown(achievementsReply({ awards: null }))).toEqual({ kind: "loading", text: "Loading usage history…" });
    expect(shown(achievementsReply({ reply: { ledgerSince: null } }))).toEqual({ kind: "tab", tab: "achievements", warning: null, fills: false, old: false });
  });

  it("says why it stays empty while the file of what was won cannot be read", () => {
    const status = statusOf({ files: { awards: { code: "unreadable" }, digest: null, activity: null } });
    expect(shown(achievementsReply({ awards: null }), status)).toMatchObject({ kind: "unavailable", text: expect.stringMatching(/^Your achievements could not be read/) });
  });

  it("points to the backups of a history that cannot be read only while some are listed", () => {
    const status = statusOf({ trouble: { code: "refused" } });
    const said = "the file could not be read or written. The log says why.";
    const wayOut = " If it stays like this after a restart, a copy can be brought back: see Backups.";
    const panel = (reply: UsageReply | null, backups: boolean) => figuresPanelView("achievements", { reply, current: true, failedAt: null }, status, backups);
    for (const [backups, words] of [[true, said + wayOut], [false, said]] as const) {
      expect(panel(null, backups)).toEqual({ kind: "unavailable", text: `Usage history is unavailable: ${words}` });
      expect(panel(achievementsReply(), backups)).toMatchObject({ kind: "tab", warning: `New usage is not being saved: ${words}` });
    }
  });
});
