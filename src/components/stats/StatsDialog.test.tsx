// @vitest-environment happy-dom
import { act, createElement, useEffect, useState, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vitest";
import { statusOf } from "../../presentation/stats/ledgerStatus.testSupport";
import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { UsageBackup } from "../../ipc/generated/usage/UsageBackup";
import type { UsageQuestion } from "../../ipc/generated/usage/UsageQuestion";
import type { UsedWorkspace } from "../../ipc/generated/usage/UsedWorkspace";
import type { UsageFeedSnapshot } from "../../app/usageFeed";
import type { UsageRepairSnapshot } from "../../app/usageRepairFeed";
import { repairRow, repairsOf } from "../../presentation/stats/repairView.testSupport";
import { awardsTold } from "../../presentation/stats/awards.testSupport";
import { achievementsReply, breakdownReply, overviewReply, sumOf, weeklyReply, workspaceGroup, workspaceOf } from "../../presentation/stats/usageReply.testSupport";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import { agentLimits, HOUR, LIMITS_NOW, limitsStanding } from "../../presentation/usage/limits.testSupport";

const ledger = vi.hoisted(() => ({ status: null as LedgerStatus | null }));
vi.mock("../../app/useLedgerStatus", () => ({ useLedgerStatus: () => ledger.status }));

/** What the core answered last, and what the shell asks for. */
const figures = vi.hoisted(() => ({
  snapshot: { reply: null, current: true, failedAt: null } as UsageFeedSnapshot,
  asked: [] as readonly UsageQuestion[],
  tab: null as string | null,
}));
/** The chip asks for one number of its own; this suite is about WHERE the
 * dialog seats it. */
const streak = vi.hoisted(() => ({ days: 0 }));
vi.mock("../../app/useUsageFigures", () => ({
  useStreak: () => streak.days,
  useUsageFigures: (tab: string, questions: readonly UsageQuestion[]) => {
    [figures.tab, figures.asked] = [tab, questions];
    return figures.snapshot;
  },
}));

const limits = vi.hoisted(() => ({ standing: null as LimitsStanding | null }));
vi.mock("../../app/useLimits", () => ({ useLimits: () => limits.standing }));

/** The catalog the series colours read — this suite is not about colours,
 * so no agent is installed (every series is the overflow gray). */
const catalog = vi.hoisted(() => ({ agents: [], loading: false }));
vi.mock("../../app/useAgents", () => ({
  useAgents: () => catalog,
}));

const kept = vi.hoisted(() => ({ backups: [] as UsageBackup[] }));
vi.mock("../../app/useUsageBackups", () => ({ useUsageBackups: () => kept.backups }));
const repair = vi.hoisted(() => ({
  snapshot: { repairs: null, busy: false, last: null, copy: null } as UsageRepairSnapshot,
  feed: { apply: vi.fn(), keep: vi.fn(), undo: vi.fn(), forget: vi.fn() },
}));
vi.mock("../../app/useUsageRepair", () => ({ useUsageRepair: () => repair }));
const clipboard = vi.hoisted(() => ({ writeText: vi.fn<(text: string) => Promise<void>>(() => Promise.resolve()) }));
vi.mock("../../app/runtimeContext", () => ({ useRuntimePart: () => clipboard }));

/** The panels, each a stand-in that records what the shell handed it: what
 * a panel renders is its own suite's, so the shell's cases read props, not
 * markup — and nothing here loads the chart. */
const panels = vi.hoisted(() => ({
  overview: vi.fn<(props: ComponentProps<typeof Overview>) => void>(),
  providers: vi.fn<(props: ComponentProps<typeof Providers>) => void>(),
  breakdown: vi.fn<(props: ComponentProps<typeof Breakdown>) => void>(),
  weekly: vi.fn<(props: ComponentProps<typeof Weekly>) => void>(),
  achievements: vi.fn<(props: ComponentProps<typeof Achievements>) => void>(),
}));
vi.mock("./Overview", () => ({
  Overview: (props: ComponentProps<typeof Overview>) => {
    panels.overview(props);
    return null;
  },
}));
vi.mock("./Providers", () => ({
  Providers: (props: ComponentProps<typeof Providers>) => {
    panels.providers(props);
    return null;
  },
}));
vi.mock("./Breakdown", () => ({
  Breakdown: (props: ComponentProps<typeof Breakdown>) => {
    panels.breakdown(props);
    return null;
  },
}));
vi.mock("./Weekly", () => ({
  Weekly: (props: ComponentProps<typeof Weekly>) => {
    panels.weekly(props);
    return null;
  },
}));
vi.mock("./Achievements", () => ({
  Achievements: (props: ComponentProps<typeof Achievements>) => {
    panels.achievements(props);
    return null;
  },
}));

import type { Achievements } from "./Achievements";
import type { Overview } from "./Overview";
import type { Providers } from "./Providers";
import type { Breakdown } from "./Breakdown";
import type { Weekly } from "./Weekly";
import { StatsDialog, UsageStats } from "./StatsDialog";
import { useStatsView } from "../../app/useStatsView";
import type { StatsTab } from "../../domain/usage/statsTabs";
import { present } from "@keepdeck/plugin-api/testing";

/** What the shell last handed a panel. */
const handed = <P,>(panel: Mock<(props: P) => void>, name: string): P =>
  present(panel.mock.lastCall, `${name}'s last render`)[0];
const overview = () => handed(panels.overview, "Overview");
const providers = () => handed(panels.providers, "Providers");
const breakdown = () => handed(panels.breakdown, "Breakdown");
const weekly = () => handed(panels.weekly, "Weekly");
const achievements = () => handed(panels.achievements, "Achievements");

/** The dialog's tab and view are controlled by app-layer owners; tests
 * host that ownership in a tiny stateful wrapper — the view through the
 * real owner hook. */
/** No pane holds any session in these cases. */
const NO_SESSIONS = { held: () => false, reveal: () => {} };

/** The deck has KeepDeck still, and Docs no more. */
const KEEPDECK = workspaceOf("KeepDeck");
const DOCS = workspaceOf("Docs");
const DECK = [{ id: "KeepDeck", name: "KeepDeck", folders: [{ path: KEEPDECK.folder }] }];

/** A link that opens a tab of the dialog, wherever it was clicked. */
const link = { follow: (_tab: StatsTab): void => {} };

/** The selected tab, as the app-layer owner keeps it. */
function useTab(initialTab: StatsTab) {
  const [tab, onSelectTab] = useState(initialTab);
  useEffect(() => {
    link.follow = onSelectTab;
  }, []);
  return { tab, onSelectTab };
}

function Host({ initialTab = "overview", workspaces = DECK, sessions = NO_SESSIONS }: { initialTab?: StatsTab; workspaces?: typeof DECK; sessions?: typeof NO_SESSIONS }) {
  return createElement(UsageStats, { ...useTab(initialTab), view: useStatsView(), workspaces, sessions });
}

function DialogHost({ onClose = () => {} }: { onClose?: () => void }) {
  return createElement(StatsDialog, { ...useTab("overview"), view: useStatsView(), workspaces: DECK, sessions: NO_SESSIONS, onClose });
}

const NOW = Date.parse("2026-07-22T12:00:00.000Z");
/** The shell: the stats dialog routes a tab or period choice to the panel
 * that answers it, and keeps the shared clock and the ledger's failure
 * honest across that boundary.
 *
 * What a panel then renders belongs to the panel's own suite, and every one
 * of them now has one — Overview, Breakdown, Providers, Achievements,
 * Weeks, StreakBadge — each mounted directly, with no tab to click first.
 * A case that reads a number out of a panel's markup is in the wrong file:
 * the boundary only holds while nothing crosses it — so here every panel is
 * a stand-in, and the shell's cases read what it handed them. */
describe("UsageStats", () => {
  let root: Root;
  let host: HTMLElement;

  beforeEach(() => {
    vi.setSystemTime(NOW);
    ledger.status = statusOf();
    figures.snapshot = { reply: overviewReply(), current: true, failedAt: null };
    limits.standing = null;
    kept.backups = [];
    repair.snapshot = { repairs: null, busy: false, last: null, copy: null };
    vi.clearAllMocks();
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
  });

  const clickTab = (label: string) => {
    // The dialog's overlay renders outside the host; the strip is found
    // wherever it is mounted.
    const tab = present([...document.body.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(
      (button) => button.textContent === label,
    ), "the matching element");
    act(() => tab.click());
  };

  const periodButton = () => present(host.querySelector<HTMLButtonElement>(".stats__period button"), "the period menu");
  const clickIn = (selector: string, label: string) => {
    const found = [...document.body.querySelectorAll<HTMLButtonElement>(selector)].find((button) => [button.textContent, button.getAttribute("aria-label")].includes(label));
    act(() => present(found, label).click());
  };
  const clickPeriod = (label: string) => {
    act(() => periodButton().click());
    clickIn("[data-periods] button", label);
  };

  it("shows the backups while something is wrong, and copies the command that restores one", () => {
    act(() => root.render(createElement(Host)));
    expect(host.querySelector("details")).toBeNull();
    kept.backups = [{ name: "usage.sqlite.v4.bak", bytes: 1_000_000, at: new Date(2026, 6, 20, 9, 30).getTime(), kind: "beforeUpdate", command: ["/KeepDeck", "--restore-usage", "usage.sqlite.v4.bak"] }];
    act(() => root.render(createElement(Host)));
    expect(host.querySelector("details")).toBeNull();
    ledger.status = statusOf({ trouble: { code: "gone", copies: "usage.sqlite.v4.bak" } });
    act(() => root.render(createElement(Host)));
    const backups = present(host.querySelector("details"), "the backups");
    expect(backups.textContent).toContain("usage.sqlite.v4.bakbefore an updateJul 20, 2026, 09:301.0 MB");
    act(() => present(backups.querySelector("button"), "the copy button").click());
    expect(clipboard.writeText).toHaveBeenCalledWith("/KeepDeck --restore-usage usage.sqlite.v4.bak");
  });

  it("leads from Overview to what was counted twice, and back by any tab or its own button", () => {
    const buttonOf = (label: string) => [...host.querySelectorAll("button")].find(({ textContent }) => textContent === label);
    const open = (label: string) => act(() => present(buttonOf(label), label).click());
    const isOpen = () => host.querySelector("#stats-tabpanel")?.textContent?.startsWith("Usage counted twice") ?? false;
    act(() => root.render(createElement(Host)));
    expect([buttonOf("Review"), buttonOf("Usage counted twice (1)")]).toEqual([undefined, undefined]);

    repair.snapshot = { ...repair.snapshot, repairs: repairsOf({ offered: [repairRow()] }) };
    act(() => root.render(createElement(Host)));
    open("Review");
    expect(isOpen()).toBe(true);
    clickTab("Breakdown");
    expect([isOpen(), buttonOf("Review")]).toEqual([false, undefined]);

    repair.snapshot = { ...repair.snapshot, repairs: repairsOf({ decided: [{ id: 1, decision: "applied", row: repairRow() }] }) };
    act(() => root.render(createElement(Host)));
    open("Usage counted twice (1)");
    expect(isOpen()).toBe(true);
    expect(document.activeElement?.id).toBe("stats-repair-title");
    open("Close");
    expect(isOpen()).toBe(false);
    expect(document.activeElement?.id).toBe("stats-tab-breakdown");

    // A link to another tab leaves it, and it does not come back with the tab.
    open("Usage counted twice (1)");
    figures.snapshot = { ...figures.snapshot, reply: achievementsReply() };
    act(() => link.follow("achievements"));
    expect([isOpen(), panels.achievements.mock.calls.length > 0]).toEqual([false, true]);
    act(() => link.follow("breakdown"));
    expect(isOpen()).toBe(false);
  });

  it("narrows and counts in nothing while it shows what was counted twice", () => {
    repair.snapshot = { ...repair.snapshot, repairs: repairsOf({ offered: [repairRow()] }) };
    act(() => root.render(createElement(Host)));
    const range = () => host.querySelector(".stats__range")?.textContent;
    const idle = () => [host.querySelector(".stats__lens")?.getAttribute("aria-disabled"), periodButton().disabled];
    expect([range(), idle()]).toEqual(["16 – 22 Dec · 1 session", ["false", false]]);
    act(() => present([...host.querySelectorAll("button")].find(({ textContent }) => textContent === "Review"), "Review").click());
    expect([range(), idle()]).toEqual(["All time · all workspaces", ["true", true]]);
  });

  it("renders as its own global dialog, not a settings section", () => {
    const close = vi.fn();
    act(() => root.render(createElement(DialogHost, { onClose: close })));

    const dialog = present(document.body.querySelector('[role="dialog"]'), "the [role=\"dialog\"] element");
    expect(dialog.getAttribute("aria-label")).toBe("Statistics");
    // The header names what the figures cover, in their own answer's words.
    expect(dialog.textContent).toContain("16 – 22 Dec · 1 session");
    expect(dialog.closest(".modal-overlay")).not.toBeNull();
    expect(dialog.closest(".settings")).toBeNull();

    act(() => present(dialog.querySelector<HTMLButtonElement>(".ui-close"), "the .ui-close element").click());
    expect(close).toHaveBeenCalledOnce();
  });

  it("closes on Escape from any tab, the badge gallery included", () => {
    const close = vi.fn();
    const awards = awardsTold();
    figures.snapshot = { ...figures.snapshot, reply: achievementsReply({ awards }) };
    act(() => root.render(createElement(DialogHost, { onClose: close })));
    clickTab("Achievements");
    expect(achievements().awards).toBe(awards);

    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(close).toHaveBeenCalledOnce();
  });

  it("hands every tab the answer the core gave", () => {
    act(() => root.render(createElement(Host)));
    expect(overview().reply).toBe(figures.snapshot.reply);
    expect(overview().deck).toBe(DECK);

    figures.snapshot = { ...figures.snapshot, reply: breakdownReply() };
    clickTab("Breakdown");
    expect(breakdown().reply).toBe(figures.snapshot.reply);
    expect(breakdown().view).toMatchObject({ dimension: "workspace", order: "amount" });

    figures.snapshot = { ...figures.snapshot, reply: weeklyReply() };
    clickTab("Weekly");
    expect(weekly()).toMatchObject({ reply: figures.snapshot.reply, deck: DECK });

    const awards = awardsTold({ sessions: 1 });
    figures.snapshot = { ...figures.snapshot, reply: achievementsReply({ awards }) };
    clickTab("Achievements");
    expect(achievements().awards).toBe(awards);
  });

  it("asks for the week that is picked, keeps it over another tab, and the earlier figures until it is answered", () => {
    const span = () => figures.asked[0]?.kind === "totals" && figures.asked[0].span;
    figures.snapshot = { ...figures.snapshot, reply: weeklyReply() };
    act(() => root.render(createElement(Host, { initialTab: "weekly" })));
    expect(span()).toEqual({ kind: "week", of: null });
    const before = figures.snapshot.reply;
    figures.snapshot = { ...figures.snapshot, current: false };
    act(() => weekly().onSelectWeek(Date.UTC(2026, 11, 14) / 86_400_000));
    expect(span()).toEqual({ kind: "week", of: "2026-12-14" });
    expect(weekly().reply).toBe(before);
    expect(host.querySelector('[role="tabpanel"]')?.getAttribute("aria-busy")).toBe("true");
    clickTab("Limits");
    clickTab("Weekly");
    expect(span()).toEqual({ kind: "week", of: "2026-12-14" });
    act(() => weekly().onOpenGallery());
    expect(panels.achievements).toHaveBeenCalled();
  });

  it("keeps the figures of the earlier pick, marked, until the new one is answered", () => {
    act(() => root.render(createElement(Host)));
    const panel = () => present(host.querySelector('[role="tabpanel"]'), "the tab panel");
    expect(panel().getAttribute("aria-busy")).toBe("false");
    const before = figures.snapshot.reply;
    figures.snapshot = { ...figures.snapshot, current: false };
    clickPeriod("Today");
    expect(overview().reply).toBe(before);
    expect([panel().getAttribute("aria-busy"), panel().classList.contains("stats__tabpanel--old")]).toEqual(["true", true]);
    // The days in the header are still those of the figures on screen.
    expect(host.querySelector(".stats__range")?.textContent).toBe("16 – 22 Dec · 1 session");

    figures.snapshot = { reply: overviewReply({ period: 1, answer: { first: "2026-07-22", last: "2026-07-22" } }), current: true, failedAt: null };
    act(() => root.render(createElement(Host)));
    expect(host.querySelector(".stats__range")?.textContent).toBe("Today, 22 Jul · 1 session");
    expect(panel().getAttribute("aria-busy")).toBe("false");

    figures.snapshot = { reply: null, current: true, failedAt: null };
    act(() => root.render(createElement(Host)));
    expect(panel().getAttribute("aria-busy"), "nothing to show yet").toBe("true");
  });

  it("draws nothing before a tab's first answer", () => {
    figures.snapshot = { reply: null, current: false, failedAt: null };
    act(() => root.render(createElement(Host)));
    expect(present(host.querySelector('[role="tabpanel"]'), "the tab panel").textContent).toBe("");
    expect(panels.overview).not.toHaveBeenCalled();
  });

  it("asks for the figures of the tab on show", () => {
    act(() => root.render(createElement(Host)));
    const tabs = ["Overview", "Breakdown", "Limits", "Weekly", "Achievements"].map((label) => {
      clickTab(label);
      return figures.tab;
    });
    expect(tabs).toEqual(["overview", "breakdown", "limits", "weekly", "achievements"]);
  });

  const askedGroups = () => figures.asked.flatMap((question) => (question.kind === "groups" ? [[question.by, question.within]] : []));

  it("opens Breakdown on the grouping an Overview list names, and keeps the pick", () => {
    act(() => root.render(createElement(Host)));
    figures.snapshot = { ...figures.snapshot, reply: breakdownReply({ dimension: "model" }) };
    act(() => overview().onOpenBreakdown("model"));
    expect(askedGroups()).toEqual([["model", null]]);
    const asked = figures.asked;
    act(() => breakdown().view.selectOrder("change"));
    expect(breakdown().view).toMatchObject({ dimension: "model", order: "change" });
    expect(figures.asked, "the order is the page's own").toBe(asked);
  });

  it("asks for the opened group's sessions, keeps it open over another tab, and shut under another grouping", () => {
    figures.snapshot = { ...figures.snapshot, reply: breakdownReply() };
    act(() => root.render(createElement(Host, { initialTab: "breakdown" })));
    const opened = { kind: "workspace", identity: KEEPDECK.identity } as const;
    act(() => breakdown().view.selectOpened(opened));
    const withIt = [["workspace", null], ["session", opened]];
    expect(askedGroups()).toEqual(withIt);
    clickTab("Limits");
    clickTab("Breakdown");
    expect(askedGroups()).toEqual(withIt);
    act(() => breakdown().view.selectDimension("agent"));
    expect(askedGroups()).toEqual([["agent", null]]);
    act(() => breakdown().view.selectDimension("workspace"));
    expect(askedGroups()).toEqual(withIt);
  });

  it("asks nothing anew when the deck changes, and hands the table what it is now", () => {
    figures.snapshot = { ...figures.snapshot, reply: breakdownReply() };
    act(() => root.render(createElement(Host, { initialTab: "breakdown" })));
    const asked = figures.asked;
    const workspaces = DECK.map((workspace) => ({ ...workspace, name: "Renamed" }));
    const sessions = { ...NO_SESSIONS, held: () => true };
    act(() => root.render(createElement(Host, { initialTab: "breakdown", workspaces, sessions })));
    expect(breakdown()).toMatchObject({ deck: workspaces, sessions });
    // The feed looks again only for another array.
    expect(figures.asked).toBe(asked);
  });

  it("asks for a new time range, and keeps Overview whole when it holds no usage", () => {
    act(() => root.render(createElement(Host)));
    expect(figures.asked[0]).toMatchObject({ kind: "totals", span: { kind: "last", days: 7 } });

    figures.snapshot = { reply: overviewReply({ period: 1, answer: { used: false } }), current: true, failedAt: null };
    clickPeriod("Today");
    // The period is empty, but Overview STAYS: its limits glance reads past it.
    expect(figures.asked[0]).toMatchObject({ kind: "totals", span: { kind: "today" } });
    expect(overview().reply).toBe(figures.snapshot.reply);
  });

  it("asks on Limits what was used in the windows, not again while a reset moves by seconds, and hands on what it knows", () => {
    const resets = (ms: number) => limitsStanding([agentLimits("codex", [{ usedPct: 34, resetsAt: LIMITS_NOW + 2 * HOUR + ms }])]);
    limits.standing = resets(0);
    act(() => root.render(createElement(Host, { initialTab: "limits" })));
    const asked = figures.asked;
    expect(asked).toEqual([{ kind: "window", agent: "codex", from: LIMITS_NOW - 3 * HOUR, to: LIMITS_NOW + 2 * HOUR }]);
    limits.standing = resets(3_000);
    act(() => root.render(createElement(Host, { initialTab: "limits" })));
    expect(figures.asked).toBe(asked);
    expect(providers()).toMatchObject({ limits: limits.standing, reply: figures.snapshot.reply });
    clickTab("Overview");
    expect(figures.asked.map((question) => question.kind)).not.toContain("window");
  });

  it("keeps Limits alive when the ledger failed to load, between what is wrong and the backups", () => {
    ledger.status = statusOf({ trouble: { code: "refused" } });
    figures.snapshot = { reply: null, current: true, failedAt: null };
    limits.standing = limitsStanding([agentLimits("codex", [{ usedPct: 34 }])]);
    kept.backups = [{ name: "usage.sqlite.v4.bak", bytes: 1_000_000, at: NOW, kind: "beforeUpdate", command: ["/KeepDeck", "--restore-usage", "usage.sqlite.v4.bak"] }];
    act(() => root.render(createElement(Host)));

    // Ledger-backed tabs surface the failure…
    expect(host.textContent).toContain("Usage history is unavailable");
    clickTab("Limits");
    // …but Providers reads the limits, which stand apart from it, and renders.
    expect(providers().limits).toBe(limits.standing);
    expect(host.textContent).not.toContain("Usage history is unavailable");
    expect(host.querySelector(".stats__warning")?.textContent).toContain("New usage is not being saved");
    expect(host.querySelector("details")?.textContent).toContain("usage.sqlite.v4.bak");
  });

  it("lays Breakdown out under what the ledger has to say, and scrolls the other tabs", () => {
    ledger.status = statusOf({ heldBack: 2 });
    figures.snapshot = { ...figures.snapshot, reply: breakdownReply() };
    act(() => root.render(createElement(Host, { initialTab: "breakdown" })));
    const panel = () => present(host.querySelector('[role="tabpanel"]'), "the tab panel");
    expect(panel().textContent).toContain("2 entries could not be counted");
    expect(panel().classList.contains("stats__tabpanel--fill")).toBe(true);
    clickTab("Overview");
    expect(panel().classList.contains("stats__tabpanel--fill")).toBe(false);
  });

  it("seats the streak chip in the footer, outside the tab body", () => {
    // WHERE it sits is the dialog's decision — the chip takes no props
    // precisely so it can live outside the tabs. What it then says is its own
    // suite's business (StreakBadge.test.tsx).
    streak.days = 4;
    act(() => root.render(createElement(DialogHost, { onClose: vi.fn() })));

    const footer = present(document.body.querySelector(".stats-dialog__actions"), "the .stats-dialog__actions element");
    expect(footer.querySelector(".stats__streak")).not.toBeNull();
    expect(
      document.body.querySelector(".stats-dialog__body .stats__streak"),
    ).toBeNull();
  });

  it("opens directly on a deep-linked badge gallery, selected on the strip", () => {
    const awards = awardsTold();
    figures.snapshot = { ...figures.snapshot, reply: achievementsReply({ awards }) };
    act(() =>
      root.render(createElement(Host, { initialTab: "achievements" })),
    );
    expect(achievements().awards).toBe(awards);
    expect([...host.querySelectorAll('[role="tab"]')].map((tab) => tab.textContent)).toEqual([
      "Overview", "Breakdown", "Limits", "Weekly", "Achievements",
    ]);
    const selected = present(host.querySelector('[role="tab"][aria-selected="true"]'), "the selected tab");
    expect(selected.textContent).toBe("Achievements");
    expect(host.querySelector('[role="tabpanel"]')?.getAttribute("aria-labelledby")).toBe(selected.id);
  });

  it("selects and focuses the next tab on an arrow, wrapping past the last", () => {
    act(() => root.render(createElement(Host, { initialTab: "achievements" })));
    const strip = present(host.querySelector<HTMLElement>('[role="tablist"]'), "the tab strip");
    act(() => {
      strip.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    });
    const selected = present(host.querySelector('[role="tab"][aria-selected="true"]'), "the selected tab");
    expect(selected.textContent).toBe("Overview");
    expect(document.activeElement).toBe(selected);
  });

  it("asks in the measure the reader picks, and idles the switch where a tab counts in neither", () => {
    act(() => root.render(createElement(Host)));
    const measure = (label: string) =>
      present(
        [...host.querySelectorAll<HTMLButtonElement>('[aria-label="What the statistics count"] button')].find((b) => b.textContent === label),
        label,
      );
    // Tokens until the reader picks money.
    expect(figures.asked[0]).toMatchObject({ measure: "tokens" });
    expect(measure("Tokens").getAttribute("aria-pressed")).toBe("true");
    act(() => measure("Spend").click());
    expect(figures.asked[0]).toMatchObject({ measure: "spend" });
    expect(measure("Spend").getAttribute("aria-pressed")).toBe("true");

    clickTab("Achievements");
    expect(measure("Spend").disabled).toBe(true);
    clickTab("Limits");
    expect(measure("Spend").disabled).toBe(true);
    clickTab("Overview");
    // The pick outlives the idle tab.
    expect(figures.asked[0]).toMatchObject({ measure: "spend" });
  });

  it("idles the period menu on the period-independent tabs, and drops what it had open", () => {
    act(() => root.render(createElement(Host)));
    const panel = () => document.body.querySelector('[role="dialog"][aria-label="Pick days"]');
    act(() => periodButton().click());
    expect([periodButton().disabled, panel() !== null]).toEqual([false, true]);
    act(() => link.follow("limits"));
    expect([periodButton().disabled, panel()]).toEqual([true, null]);
    expect(periodButton().textContent).toBe("7 days");
    clickTab("Achievements");
    expect(periodButton().disabled).toBe(true);
    clickTab("Overview");
    expect([periodButton().disabled, panel()]).toEqual([false, null]);
  });

  describe("a day opened by a press on it", () => {
    const back = () => host.querySelector<HTMLButtonElement>(".stats__back");
    const spans = () => figures.asked.flatMap((question) => ("span" in question ? [question.span] : []))[0];
    const day = (date: string) => ({ kind: "days", first: date, last: date });

    it("shows that day under a way back, which has the focus and leads to the period before", () => {
      act(() => root.render(createElement(Host)));
      act(() => overview().onOpenDay("2026-07-16", true));
      expect([spans(), periodButton().textContent, back()?.textContent]).toEqual([day("2026-07-16"), "16 Jul", "← 7 days"]);
      expect(document.activeElement).toBe(back());
      // The press that opened it, still held, does not lead back again.
      const held = new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true });
      back()?.dispatchEvent(held);
      expect(held.defaultPrevented).toBe(true);
      clickTab("Breakdown");
      expect([spans(), back()?.textContent]).toEqual([day("2026-07-16"), "← 7 days"]);
      act(() => back()?.click());
      expect([spans(), back()]).toEqual([{ kind: "last", days: 7 }, null]);
      expect(document.activeElement).toBe(periodButton());
    });

    it("is today's own period where it is today", () => {
      act(() => root.render(createElement(Host)));
      act(() => overview().onOpenDay("2026-07-22", false));
      expect([spans(), periodButton().textContent]).toEqual([{ kind: "today" }, "Today"]);
    });

    it("opens from Weekly in Overview, and leads back to its square", () => {
      figures.snapshot = { ...figures.snapshot, reply: weeklyReply() };
      act(() => root.render(createElement(Host, { initialTab: "weekly" })));
      act(() => weekly().onOpenDay("2026-07-16", false));
      expect([figures.tab, spans(), back()?.textContent]).toEqual(["overview", day("2026-07-16"), "← Weekly"]);
      act(() => back()?.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 })));
      expect([figures.tab, weekly().landing]).toEqual(["weekly", { date: "2026-07-16", withKey: false }]);
      act(() => weekly().onLanded());
      expect(weekly().landing).toBeNull();
      expect(periodButton().textContent).toBe("7 days");
    });

    it("leads back to the period the reader picked, also from a second day opened past the link", () => {
      figures.snapshot = { ...figures.snapshot, reply: weeklyReply() };
      act(() => root.render(createElement(Host, { initialTab: "weekly" })));
      act(() => weekly().onOpenDay("2026-07-16", false));
      clickTab("Weekly");
      act(() => weekly().onOpenDay("2026-07-17", false));
      expect(spans()).toEqual(day("2026-07-17"));
      act(() => back()?.click());
      expect([figures.tab, weekly().landing?.date, periodButton().textContent]).toEqual(["weekly", "2026-07-17", "7 days"]);
    });

    it("has no way back once a period is picked in the menu", () => {
      act(() => root.render(createElement(Host)));
      act(() => overview().onOpenDay("2026-07-16", false));
      clickPeriod("30 days");
      expect([spans(), back()]).toEqual([{ kind: "last", days: 30 }, null]);
    });

    it("hands the chart one function for good", () => {
      act(() => root.render(createElement(Host)));
      const { onOpenDay } = overview();
      act(() => overview().onOpenDay("2026-07-16", false));
      expect(overview().onOpenDay).toBe(onOpenDay);
    });
  });

  it("hands Limits and the glance one standing", () => {
    limits.standing = limitsStanding([agentLimits("codex", [{ usedPct: 90 }])]);
    act(() => root.render(createElement(Host)));
    expect(overview().limits).toBe(limits.standing);
    clickTab("Limits");
    expect(providers().limits).toBe(limits.standing);
  });

  it("narrows Overview and Breakdown to a workspace picked from the menu, idles it on Limits, and clears it", () => {
    const menuReply = (docs: UsedWorkspace) => overviewReply({ groups: { workspace: [workspaceGroup(KEEPDECK, sumOf({ input: 9 })), workspaceGroup(docs, sumOf({ input: 1 }))] } });
    figures.snapshot = { reply: menuReply(DOCS), current: true, failedAt: null };
    act(() => root.render(createElement(Host)));
    const menu = () => present(pickerNamed("Scope", host), "the workspace menu");
    expect(menu().textContent).toBe("All workspaces");
    expect(figures.asked[0]).toMatchObject({ scope: null });

    act(() => menu().click());
    const docs = present(
      [...document.body.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((option) => option.textContent?.startsWith("Docs")),
      "the Docs option",
    );
    act(() => docs.click());
    expect(figures.asked[0]).toMatchObject({ scope: DOCS.identity });
    expect(menu().textContent).toBe("Docs · closed");
    clickTab("Breakdown");
    expect(figures.asked[0]).toMatchObject({ kind: "totals", scope: DOCS.identity });
    expect(askedGroups(), "its sessions, not itself").toEqual([["session", null]]);

    // Limits never narrows: the menu keeps the pick on show, by the name the
    // last answer had for it, asks for nothing and opens nothing.
    figures.snapshot = { ...figures.snapshot, reply: menuReply({ ...DOCS, name: "Manual" }) };
    act(() => root.render(createElement(Host)));
    figures.snapshot = { ...figures.snapshot, reply: null };
    clickTab("Limits");
    expect(menu().disabled).toBe(true);
    expect(menu().textContent).toBe("Manual · closed");
    expect(figures.asked).toEqual([]);
    expect(host.querySelector('button[aria-label="Show every workspace"]')).toBeNull();

    clickTab("Overview");
    act(() => present(host.querySelector<HTMLButtonElement>('button[aria-label="Show every workspace"]'), "the way back").click());
    expect(figures.asked[0]).toMatchObject({ scope: null });
    expect(menu().textContent).toBe("All workspaces");
  });
});
