// @vitest-environment happy-dom
import { act, createElement, useState, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vitest";
import type { UsageRow } from "../../domain/usage/history/event";
import { statusOf } from "../../presentation/stats/ledgerStatus.testSupport";
import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { UsageBackup } from "../../ipc/generated/usage/UsageBackup";

const history = vi.hoisted(() => ({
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
  useUsageHistorySnapshot: () => history.snapshot,
}));

const usage = vi.hoisted(() => ({
  snapshot: { accounts: new Map(), panes: new Map() },
}));
vi.mock("../../app/useUsage", () => ({
  useUsage: () => usage.snapshot,
}));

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

const windowReports = vi.hoisted(() => ({
  snapshot: { ready: true, byKey: new Map() } as {
    ready: boolean;
    byKey: Map<string, unknown>;
  },
}));
vi.mock("../../app/useWindowReports", () => ({
  useWindowReports: () => windowReports.snapshot,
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

import type { AccountUsage } from "../../domain/usage";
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

/** The selected tab, as the app-layer owner keeps it. */
function useTab(initialTab: StatsTab) {
  const [tab, onSelectTab] = useState(initialTab);
  return { tab, onSelectTab };
}

function Host({ initialTab = "overview" }: { initialTab?: StatsTab }) {
  return createElement(UsageStats, { ...useTab(initialTab), view: useStatsView(), teams: NO_TEAM_HISTORY, sessions: NO_SESSIONS });
}

function DialogHost({ onClose = () => {} }: { onClose?: () => void }) {
  return createElement(StatsDialog, { ...useTab("overview"), view: useStatsView(), teams: NO_TEAM_HISTORY, sessions: NO_SESSIONS, onClose });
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
    usage.snapshot = { accounts: new Map(), panes: new Map() };
    windowReports.snapshot = { ready: true, byKey: new Map() };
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
    kept.backups = [{ name: "usage.sqlite.v4.bak", bytes: 1_000_000, command: ["/KeepDeck", "--restore-usage", "usage.sqlite.v4.bak"] }];
    history.snapshot = { ...ledger([]), status: statusOf({ trouble: { code: "gone", copies: "usage.sqlite.v4.bak" } }) };
    act(() => root.render(createElement(Host)));
    const backups = present(host.querySelector("details"), "the backups");
    expect(backups.textContent).toContain("usage.sqlite.v4.bak1.0 MB");
    act(() => present(backups.querySelector("button"), "the copy button").click());
    expect(clipboard.writeText).toHaveBeenCalledWith("/KeepDeck --restore-usage usage.sqlite.v4.bak");
  });

  it("renders as its own global dialog, not a settings section", () => {
    const close = vi.fn();
    act(() => root.render(createElement(DialogHost, { onClose: close })));

    const dialog = present(document.body.querySelector('[role="dialog"]'), "the [role=\"dialog\"] element");
    expect(dialog.getAttribute("aria-label")).toBe("Statistics");
    // The header names the calendar days the default 7 days cover.
    expect(dialog.textContent).toContain("Jul 16 – Jul 22");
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

  it("hands Overview and Breakdown the period and the whole ledger", () => {
    act(() => root.render(createElement(Host)));

    expect(overview().period).toBe(7);
    expect(overview().ledger).toBe(history.snapshot.ledger);

    clickTab("Breakdown");
    expect(breakdown()).toMatchObject({ period: 7, dimension: "workspace", order: "amount" });
    expect(breakdown().ledger).toBe(history.snapshot.ledger);
  });

  it("opens Breakdown on the dimension an Overview list names, and keeps the pick", () => {
    act(() => root.render(createElement(Host)));
    act(() => overview().onOpenBreakdown("model"));
    expect(breakdown()).toMatchObject({ dimension: "model" });
    act(() => breakdown().onSelectOrder("change"));
    expect(breakdown()).toMatchObject({ dimension: "model", order: "change" });
  });

  it("counts a just-appended event immediately, not after the next clock tick", () => {
    act(() => root.render(createElement(Host)));
    expect(overview().now).toBe(NOW);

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
    expect(overview().now).toBe(NOW + 5_000);
  });

  it("routes a new time range to Overview, which keeps the whole ledger", () => {
    history.snapshot = ledger([usageEvent({ occurredAt: NOW - 2 * 24 * 60 * 60 * 1_000 })]);
    act(() => root.render(createElement(Host)));
    expect(overview().period).toBe(7);

    clickPeriod("Today");
    // The period went empty, but Overview STAYS, handed the whole ledger:
    // its comparison and its limits glance read past the period.
    expect(overview().period).toBe(1);
    expect(overview().ledger).toBe(history.snapshot.ledger);
  });

  it("keeps Limits alive when the ledger failed to load", () => {
    history.snapshot = {
      ready: true,
      ledger: { events: [], version: 0 },
      status: statusOf({ trouble: { code: "refused" } }),
      complete: false,
      perModelSince: null as number | null,
    };
    const account: AccountUsage = {
      kind: "reported",
      reportedAt: NOW - 60_000,
      sourcePaneId: "pane-1",
      windows: [{ usedPct: 34, resetsAt: NOW + 2 * 3_600_000, windowMinutes: 300 }],
    };
    usage.snapshot = { accounts: new Map([["codex", account]]), panes: new Map() };
    act(() => root.render(createElement(Host)));

    // Ledger-backed tabs surface the failure…
    expect(host.textContent).toContain("Usage history is unavailable");
    clickTab("Limits");
    // …but Providers reads the independent account snapshot and renders.
    expect(providers().accounts).toBe(usage.snapshot.accounts);
    expect(providers().reportsByKey).toBe(windowReports.snapshot.byKey);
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
    expect(overview().period).toBe(7);
  });

  it("hands Overview the measure the reader picks, and idles the switch where a tab counts in neither", () => {
    act(() => root.render(createElement(Host)));
    const measure = (label: string) =>
      present(
        [...host.querySelectorAll<HTMLButtonElement>('[aria-label="What the statistics count"] button')].find((b) => b.textContent === label),
        label,
      );
    // Tokens until the reader picks money.
    expect(overview().measure).toBe("tokens");
    expect(measure("Tokens").getAttribute("aria-pressed")).toBe("true");
    act(() => measure("Spend").click());
    expect(overview().measure).toBe("spend");
    expect(measure("Spend").getAttribute("aria-pressed")).toBe("true");

    clickTab("Achievements");
    expect(measure("Spend").disabled).toBe(true);
    clickTab("Limits");
    expect(measure("Spend").disabled).toBe(true);
    clickTab("Overview");
    // The pick outlives the idle tab.
    expect(overview().measure).toBe("spend");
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

  it("ticks one shared clock past a reset while the dialog stays open", () => {
    // beforeEach mocked only the date; this test needs ticking timers too.
    vi.useRealTimers();
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
    const account: AccountUsage = {
      kind: "reported",
      reportedAt: NOW - 60_000,
      sourcePaneId: "pane-1",
      windows: [{ usedPct: 90, resetsAt: NOW + 10_000, windowMinutes: 300 }],
    };
    usage.snapshot = { accounts: new Map([["codex", account]]), panes: new Map() };
    act(() => root.render(createElement(Host, { initialTab: "limits" })));
    expect(providers().now).toBe(NOW);

    // The reset passes with no new report: the wall clock ticks, and the
    // card is handed a now past it — the demotion it draws from that is
    // Providers' own suite's. Every tab reads the same clock.
    act(() => {
      vi.advanceTimersByTime(31_000);
    });
    expect(providers().now).toBeGreaterThan(NOW + 10_000);
    clickTab("Overview");
    expect(overview().now).toBe(providers().now);
  });

  it("reaches arbitrarily old events through the All period", () => {
    history.snapshot = ledger([
      usageEvent({ occurredAt: NOW - 400 * 24 * 60 * 60 * 1_000 }),
    ]);
    act(() => root.render(createElement(Host)));
    // The default 7 days are empty: Overview keeps rendering, handed the
    // whole ledger, while the period-LEDGER tabs still gate.
    expect(overview().ledger).toBe(history.snapshot.ledger);
    clickTab("Breakdown");
    expect(host.textContent).toContain("No usage recorded");
    clickTab("Overview");

    clickPeriod("All");
    expect(overview().period).toBe("all");
  });

  it("narrows Overview and Breakdown to a workspace picked from the menu, idles it on Limits, and clears it", () => {
    history.snapshot = ledger([usageEvent({ workspaceName: "KeepDeck" }), usageEvent({ workspaceName: "Docs" })]);
    act(() => root.render(createElement(Host)));
    const menu = () => present(host.querySelector<HTMLButtonElement>('button[aria-label="Workspaces"]'), "the workspace menu");
    expect(menu().textContent).toBe("All workspaces");
    expect(overview().workspace).toBeNull();

    act(() => menu().click());
    const docs = present(
      [...document.body.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((option) => option.textContent?.startsWith("Docs")),
      "the Docs option",
    );
    act(() => docs.click());
    expect(overview().workspace).toBe("Docs");
    expect(menu().textContent).toBe("Docs");
    clickTab("Breakdown");
    expect(breakdown().workspace).toBe("Docs");

    // Limits never narrows: the menu keeps the pick on show and opens nothing.
    clickTab("Limits");
    expect(menu().disabled).toBe(true);
    expect(menu().textContent).toBe("Docs");
    expect(host.querySelector('button[aria-label="Show every workspace"]')).toBeNull();

    clickTab("Overview");
    act(() => present(host.querySelector<HTMLButtonElement>('button[aria-label="Show every workspace"]'), "the way back").click());
    expect(overview().workspace).toBeNull();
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
