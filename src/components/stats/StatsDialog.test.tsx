// @vitest-environment happy-dom
import { act, createElement, useState, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vitest";
import type { UsageRow } from "../../domain/usage/history/event";
import { statusOf } from "../../presentation/stats/ledgerStatus.testSupport";
import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { UsageBackup } from "../../ipc/generated/usage/UsageBackup";
import type { UsageQuestion } from "../../ipc/generated/usage/UsageQuestion";
import type { UsedWorkspace } from "../../ipc/generated/usage/UsedWorkspace";
import type { UsageFeedSnapshot } from "../../app/usageFeed";
import { menuAnswer, overviewReply, replyOf, sumOf, workspaceGroup, workspaceOf } from "../../presentation/stats/usageReply.testSupport";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import { agentLimits, limitsStanding } from "../../presentation/usage/limits.testSupport";

const history = vi.hoisted(() => ({
  /** How often the ledger's rows were read. */
  reads: 0,
  snapshot: {
    ready: true,
    ledger: { events: [] as readonly UsageRow[], version: 0 },
    status: null as LedgerStatus | null,
    complete: true,
    perModelSince: null as number | null,
  },
}));

/** A ready snapshot of the whole ledger — the healthy case these cases mean
 * whenever they do not say otherwise. */
const ledger = (events: UsageRow[]) => ({
  ready: true,
  ledger: { events, version: 1 },
  status: statusOf() as LedgerStatus | null,
  complete: true,
  perModelSince: null as number | null,
});
vi.mock("../../app/useUsageHistorySnapshot", () => ({
  useUsageHistorySnapshot: () => {
    history.reads += 1;
    return history.snapshot;
  },
}));
vi.mock("../../app/useLedgerStatus", () => ({ useLedgerStatus: () => history.snapshot.status }));

/** What the core answered last, and what the shell asks for. */
const figures = vi.hoisted(() => ({
  snapshot: { reply: null, current: true, failedAt: null } as UsageFeedSnapshot,
  asked: [] as readonly UsageQuestion[],
}));
vi.mock("../../app/useUsageFigures", () => ({
  useUsageFigures: (questions: readonly UsageQuestion[]) => {
    figures.asked = questions;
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

/** The chip asks the runtime for one number; this suite is about WHERE the
 * dialog seats it, so the number is a constant here and the witness behind
 * it is tested in `activityWitness.test.ts`. */
const streak = vi.hoisted(() => ({ days: 0 }));
vi.mock("../../app/useStreakDays", () => ({
  useStreakDays: () => streak.days,
}));

const kept = vi.hoisted(() => ({ backups: [] as UsageBackup[] }));
vi.mock("../../app/useUsageBackups", () => ({ useUsageBackups: () => kept.backups }));
const clipboard = vi.hoisted(() => ({ writeText: vi.fn<(text: string) => Promise<void>>(() => Promise.resolve()) }));
vi.mock("../../app/runtimeContext", () => ({ useRuntimePart: () => clipboard }));

/** The panels, each a stand-in that records what the shell handed it: what
 * a panel renders is its own suite's, so the shell's cases read props, not
 * markup — and nothing here loads the chart. */
const panels = vi.hoisted(() => ({
  overview: vi.fn<(props: ComponentProps<typeof Overview>) => void>(),
  providers: vi.fn<(props: ComponentProps<typeof Providers>) => void>(),
  breakdown: vi.fn<(props: ComponentProps<typeof Breakdown>) => void>(),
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
vi.mock("./Achievements", () => ({
  Achievements: (props: ComponentProps<typeof Achievements>) => {
    panels.achievements(props);
    return null;
  },
}));

import {
  TEST_NOW,
  usageEvent as baseEvent,
  type UsageRowOverrides,
} from "../../domain/usage/history/event.testSupport";
import type { Achievements } from "./Achievements";
import type { Overview } from "./Overview";
import type { Providers } from "./Providers";
import type { Breakdown } from "./Breakdown";
import { StatsDialog, UsageStats } from "./StatsDialog";
import { useStatsView } from "../../app/useStatsView";
import type { StatsTab } from "../../domain/usage/statsTabs";
import { present } from "@keepdeck/plugin-api/testing";
import { NO_TEAM_HISTORY } from "../../domain/usage/stats/teams";

/** What the shell last handed a panel. */
const handed = <P,>(panel: Mock<(props: P) => void>, name: string): P =>
  present(panel.mock.lastCall, `${name}'s last render`)[0];
const overview = () => handed(panels.overview, "Overview");
const providers = () => handed(panels.providers, "Providers");
const breakdown = () => handed(panels.breakdown, "Breakdown");
const achievements = () => handed(panels.achievements, "Achievements");

/** The dialog's tab and view are controlled by app-layer owners; tests
 * host that ownership in a tiny stateful wrapper — the view through the
 * real owner hook. */
/** No pane holds any session in these cases. */
const NO_SESSIONS = { held: () => false, reveal: () => {} };

/** The deck has KeepDeck still, and Docs no more. */
const KEEPDECK = workspaceOf("KeepDeck");
const DOCS = workspaceOf("Docs");
const DECK = [{ id: "KeepDeck", name: "KeepDeck", cwd: KEEPDECK.folder }];

/** The selected tab, as the app-layer owner keeps it. */
function useTab(initialTab: StatsTab) {
  const [tab, onSelectTab] = useState(initialTab);
  return { tab, onSelectTab };
}

function Host({ initialTab = "overview" }: { initialTab?: StatsTab }) {
  return createElement(UsageStats, { ...useTab(initialTab), view: useStatsView(), workspaces: DECK, teams: NO_TEAM_HISTORY, sessions: NO_SESSIONS });
}

function DialogHost({ onClose = () => {} }: { onClose?: () => void }) {
  return createElement(StatsDialog, { ...useTab("overview"), view: useStatsView(), workspaces: DECK, teams: NO_TEAM_HISTORY, sessions: NO_SESSIONS, onClose });
}

const NOW = TEST_NOW;
/** This file's personality over the shared builder: a costed codex session
 * with a human pane name — the totals and rows the shell routes assert on
 * these, so the divergence is EXPLICIT here, not baked into a private copy
 * of the whole shape. */
const usageEvent = (over: UsageRowOverrides = {}): UsageRow =>
  baseEvent({
    capturedAt: NOW,
    paneName: "auth-refactor",
    sessionId: "session-123456789",
    rootSessionId: "session-123456789",
    tokens: { input: 1_000, output: 100, cacheRead: 500 },
    costUsd: 0.25,
    ...over,
  });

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
    history.snapshot = ledger([usageEvent()]);
    history.reads = 0;
    figures.snapshot = { reply: overviewReply(), current: true, failedAt: null };
    limits.standing = null;
    kept.backups = [];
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

  const clickPeriod = (label: string) => {
    const period = present([...host.querySelectorAll<HTMLButtonElement>('[aria-label="Statistics period"] button')].find(
      (button) => button.textContent === label,
    ), "the matching element");
    act(() => period.click());
  };

  it("shows the backups on every tab while there are any, and copies the command that restores one", () => {
    act(() => root.render(createElement(Host)));
    expect(host.querySelector("details")).toBeNull();
    kept.backups = [{ name: "usage.sqlite.v4.bak", bytes: 1_000_000, at: new Date(2026, 6, 20, 9, 30).getTime(), kind: "beforeUpdate", command: ["/KeepDeck", "--restore-usage", "usage.sqlite.v4.bak"] }];
    history.snapshot = { ...ledger([]), status: statusOf({ trouble: { code: "gone", copies: "usage.sqlite.v4.bak" } }) };
    act(() => root.render(createElement(Host)));
    const backups = present(host.querySelector("details"), "the backups");
    expect(backups.textContent).toContain("usage.sqlite.v4.bakbefore an updateJul 20, 2026, 09:301.0 MB");
    act(() => present(backups.querySelector("button"), "the copy button").click());
    expect(clipboard.writeText).toHaveBeenCalledWith("/KeepDeck --restore-usage usage.sqlite.v4.bak");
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
    act(() => root.render(createElement(DialogHost, { onClose: close })));
    clickTab("Achievements");
    expect(achievements().ledger).toBe(history.snapshot.ledger);

    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(close).toHaveBeenCalledOnce();
  });

  it("hands Overview the answer and no row of the ledger, and Breakdown the period and the whole ledger", () => {
    act(() => root.render(createElement(Host)));
    expect(overview().reply).toBe(figures.snapshot.reply);
    expect(overview().deck).toBe(DECK);
    expect(history.reads, "Overview follows no booking").toBe(0);

    clickTab("Breakdown");
    expect(breakdown()).toMatchObject({ period: 7, dimension: "workspace", order: "amount" });
    expect(breakdown().ledger).toBe(history.snapshot.ledger);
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

    figures.snapshot = { reply: overviewReply({ period: 1, answer: { first: "2026-12-22" } }), current: true, failedAt: null };
    act(() => root.render(createElement(Host)));
    expect(host.querySelector(".stats__range")?.textContent).toBe("Today, 22 Dec · 1 session");
    expect(panel().getAttribute("aria-busy")).toBe("false");

    figures.snapshot = { reply: null, current: true, failedAt: null };
    act(() => root.render(createElement(Host)));
    expect(panel().getAttribute("aria-busy"), "nothing to show yet").toBe("true");
  });

  it("draws nothing before Overview's first answer, and not over the answer of another tab", () => {
    figures.snapshot = { reply: null, current: false, failedAt: null };
    act(() => root.render(createElement(Host)));
    const panel = () => present(host.querySelector('[role="tabpanel"]'), "the tab panel");
    expect(panel().textContent).toBe("");
    figures.snapshot = { reply: replyOf([menuAnswer([])]), current: false, failedAt: null };
    act(() => root.render(createElement(Host)));
    expect(panel().textContent).toBe("");
    expect(panels.overview).not.toHaveBeenCalled();
  });

  it("opens Breakdown on the dimension an Overview list names, and keeps the pick", () => {
    act(() => root.render(createElement(Host)));
    act(() => overview().onOpenBreakdown("model"));
    expect(breakdown()).toMatchObject({ dimension: "model" });
    act(() => breakdown().onSelectOrder("change"));
    expect(breakdown()).toMatchObject({ dimension: "model", order: "change" });
  });

  it("counts a just-appended event immediately, not after the next clock tick", () => {
    act(() => root.render(createElement(Host, { initialTab: "breakdown" })));
    expect(breakdown().now).toBe(NOW);

    // An agent finishes a turn seconds AFTER the dialog's slow clock last
    // ticked: the appended event's instant is ahead of that clock, and the
    // `occurredAt <= now` filter must not hide it for up to 30s.
    history.snapshot = ledger([
      usageEvent(),
      usageEvent({
        occurredAt: NOW + 5_000,
        capturedAt: NOW + 5_000,
        tokens: { input: 100_000 },
      }),
    ]);
    act(() => root.render(createElement(Host)));
    expect(breakdown().now).toBe(NOW + 5_000);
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

  it("keeps Limits alive when the ledger failed to load", () => {
    history.snapshot = {
      ready: true,
      ledger: { events: [], version: 0 },
      status: statusOf({ trouble: { code: "refused" } }),
      complete: false,
      perModelSince: null as number | null,
    };
    figures.snapshot = { reply: null, current: true, failedAt: null };
    limits.standing = limitsStanding([agentLimits("codex", [{ usedPct: 34 }])]);
    act(() => root.render(createElement(Host)));

    // Ledger-backed tabs surface the failure…
    expect(host.textContent).toContain("Usage history is unavailable");
    clickTab("Limits");
    // …but Providers reads the limits, which stand apart from it, and renders.
    expect(providers().limits).toBe(limits.standing);
    expect(host.textContent).not.toContain("Usage history is unavailable");
  });

  it("lays Breakdown out under what the ledger has to say, and scrolls the other tabs", () => {
    history.snapshot = { ...ledger([usageEvent({ occurredAt: NOW - 60_000 })]), status: statusOf({ heldBack: 2 }) };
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
    act(() =>
      root.render(createElement(Host, { initialTab: "achievements" })),
    );
    expect(achievements().ledger).toBe(history.snapshot.ledger);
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

  it("disables the period switcher on the period-independent tabs", () => {
    act(() => root.render(createElement(Host)));
    const periodButton = () =>
      [...host.querySelectorAll<HTMLButtonElement>('[aria-label="Statistics period"] button')][0];
    expect(periodButton().disabled).toBe(false);

    clickTab("Limits");
    expect(periodButton().disabled).toBe(true);
    expect(host.querySelector('[aria-label="Statistics period"].stats__lens--idle')).not.toBeNull();

    clickTab("Achievements");
    expect(periodButton().disabled).toBe(true);

    clickTab("Overview");
    expect(periodButton().disabled).toBe(false);
  });

  it("ticks one shared clock while the dialog stays open, and hands Limits and the glance one standing", () => {
    // beforeEach mocked only the date; this test needs ticking timers too.
    vi.useRealTimers();
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
    limits.standing = limitsStanding([agentLimits("codex", [{ usedPct: 90 }])]);
    act(() => root.render(createElement(Host, { initialTab: "breakdown" })));
    expect(breakdown().now).toBe(NOW);
    act(() => {
      vi.advanceTimersByTime(31_000);
    });
    expect(breakdown().now).toBeGreaterThan(NOW);
    // The limits' clock is their own: the instant they were judged at.
    clickTab("Overview");
    expect(overview().limits).toBe(limits.standing);
    clickTab("Limits");
    expect(providers().limits).toBe(limits.standing);
  });

  it("reaches arbitrarily old events through the All period", () => {
    history.snapshot = ledger([
      usageEvent({ occurredAt: NOW - 400 * 24 * 60 * 60 * 1_000 }),
    ]);
    act(() => root.render(createElement(Host)));
    // The default 7 days are empty: a tab whose whole body is the period
    // says so.
    clickTab("Breakdown");
    expect(host.textContent).toContain("No usage recorded");
    clickPeriod("All");
    expect(breakdown().period).toBe("all");
    clickTab("Overview");
    expect(figures.asked[0]).toMatchObject({ span: { kind: "all" } });
  });

  it("narrows Overview and Breakdown to a workspace picked from the menu, idles it on Limits, and clears it", () => {
    const menuReply = (docs: UsedWorkspace) => overviewReply({ groups: { workspace: [workspaceGroup(KEEPDECK, sumOf({ input: 9 })), workspaceGroup(docs, sumOf({ input: 1 }))] } });
    figures.snapshot = { reply: menuReply(DOCS), current: true, failedAt: null };
    act(() => root.render(createElement(Host)));
    const menu = () => present(host.querySelector<HTMLButtonElement>('button[aria-label="Workspaces"]'), "the workspace menu");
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
    expect(breakdown().workspace).toEqual(DOCS.identity);
    expect(figures.asked.map((question) => question.kind)).toEqual(["menu"]);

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

  it("hands Breakdown the ledger's switch to per-model booking", () => {
    history.snapshot = { ...ledger([usageEvent()]), perModelSince: NOW - 60_000 };
    act(() => root.render(createElement(Host)));
    clickTab("Breakdown");
    expect(breakdown().perModelSince).toBe(NOW - 60_000);
  });

  it("hands each tab the same period the switcher is showing", () => {
    // The one thing only the shell can get wrong: routing the selection to
    // the panel. What a panel does with a period is its own suite's.
    history.snapshot = ledger([
      usageEvent({ occurredAt: NOW - 400 * 24 * 60 * 60 * 1_000 }),
    ]);
    act(() => root.render(createElement(Host)));
    clickTab("Breakdown");
    expect(host.textContent).toContain("No usage recorded");

    clickPeriod("All");
    expect(host.textContent).not.toContain("No usage recorded");
    expect(breakdown().period).toBe("all");
  });
});
