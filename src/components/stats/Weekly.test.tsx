// @vitest-environment happy-dom
import { act, createElement, type ReactElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageRow } from "../../domain/usage/history/event";
import { usageEvent } from "../../domain/usage/history/event.testSupport";
import { ledgerOf } from "../../domain/usage/history/ledger.testSupport";
import { BackIcon, ForwardIcon } from "../../ui/icons";
import { Weekly } from "./Weekly";
import { present } from "@keepdeck/plugin-api/testing";
import type { LimitsPeaks } from "../../ipc/generated/limits/LimitsPeaks";
import type { LimitsTold } from "../../ipc/generated/limits/LimitsTold";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { breakdownReply, LAST_WEEK, sumOf, teamGroup, weeklyReply } from "../../presentation/stats/usageReply.testSupport";
import { limitsStanding } from "../../presentation/usage/limits.testSupport";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import { createLimitsFeed } from "../../app/testing";

const limitsPeaks = vi.hoisted(() => vi.fn<(from: string, to: string) => Promise<LimitsPeaks | null>>());
vi.mock("../../ipc/limits", () => ({ limitsPeaks }));

/** The kept awards are the notifier's, through the runtime; these cases are
 * about the ledger's own crossings, so none is kept. */
vi.mock("../../app/useKeptAchievements", () => ({ useKeptAchievements: () => new Set<string>() }));

/** The rows of the ledger, which the badge card alone still reads. */
const history = vi.hoisted(() => ({ reads: 0, ready: true, events: [] as readonly UsageRow[] }));
vi.mock("../../app/useUsageHistorySnapshot", () => ({
  useUsageHistorySnapshot: () => {
    history.reads += 1;
    return { ready: history.ready, ledger: ledgerOf([...history.events]) };
  },
}));

/** The tab maps weeklyView (tested on its own); the cases here read what
 * the reader sees and what the tab emits. */
const NOW = Date.parse("2026-12-22T12:00:00Z");
const DAY = 86_400_000;
const priced = (costUsd: number) => sumOf({ input: 1_000 }, { costs: { input: costUsd } });
const THIS = weeklyReply({ measure: "spend", sum: priced(3) });
const LAST = weeklyReply({ measure: "spend", sum: priced(7), answer: LAST_WEEK });

describe("Weekly", () => {
  let root: Root;
  let host: HTMLElement;

  let hear: (told: LimitsTold) => void;
  let feed: ReturnType<typeof createLimitsFeed>;

  beforeEach(async () => {
    limitsPeaks.mockReset().mockResolvedValue(null);
    Object.assign(history, { reads: 0, ready: true, events: [usageEvent({ costUsd: 3 })] });
    feed = createLimitsFeed(async (onTold) => void (hear = onTold));
    await feed.start();
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
  });
  afterEach(() => act(() => root.unmount()));

  const mount = (tab: ReactElement) => act(async () => root.render(createElement(AppRuntimeProvider, { runtime: { limits: feed } }, tab)));
  /** The tab over an answer; which one it is is the feed's. */
  const render = async (reply: UsageReply = THIS) => {
    const emitted = { onSelectWeek: vi.fn<(week: number | null) => void>(), onOpenGallery: vi.fn() };
    await mount(createElement(Weekly, { reply, deck: [], ...emitted }));
    return emitted;
  };
  const arrow = (label: string) => present(host.querySelector<HTMLButtonElement>(`[aria-label="${label}"]`), label);
  const badges = () => host.querySelector('[aria-label="Closest to the next badge"]');

  it("shows the week of its answer, and asks for the one before or after", async () => {
    const { onSelectWeek } = await render();
    expect(host.querySelector(".stats__weeknav b")?.textContent).toBe("This week · Dec 21 – today");
    expect(host.querySelector(".stats__week-value")?.textContent).toBe("≈$3.00");
    expect(arrow("Later week").disabled).toBe(true);
    // The shared small button, drawn with the icon set's chevrons — back for
    // the earlier week, forward for the later one — and no text glyph.
    for (const [label, icon] of [["Earlier week", BackIcon], ["Later week", ForwardIcon]] as const) {
      expect([...arrow(label).classList]).toEqual(["kd-btn", "kd-btn--secondary", "kd-btn--sm"]);
      expect(arrow(label).innerHTML).toBe(renderToStaticMarkup(createElement(icon)));
    }
    act(() => arrow("Earlier week").click());
    expect(onSelectWeek).toHaveBeenCalledExactlyOnceWith(Date.UTC(2026, 11, 14) / DAY);
    // Until that week is answered, the figures and their words stay together.
    expect(host.querySelector(".stats__week-value")?.textContent).toBe("≈$3.00");

    const later = await render(LAST);
    expect(host.querySelector(".stats__weeknav b")?.textContent).toBe("Dec 14 – Dec 20");
    expect(host.querySelector(".stats__week-value")?.textContent).toBe("≈$7.00");
    act(() => arrow("Later week").click());
    expect(later.onSelectWeek).toHaveBeenCalledExactlyOnceWith(null);
  });

  it("says a week with no usage in words, in place of its bars and list rows", async () => {
    await render(weeklyReply({ sum: sumOf({}, { sessions: 0 }), comparison: { kind: "noUsage" }, answer: { used: false } }));
    const said = (selector: string) => [...host.querySelectorAll(selector)].map((node) => node.textContent);
    expect(said(".stats__bars--empty")).toEqual(["No usage this week", "No usage this week"]);
    expect(host.querySelectorAll(".stats__bars span")).toHaveLength(0);
    for (const title of ["Teams", "Models"]) {
      expect(host.querySelector(`[aria-label="${title}"] .stats__top-empty`)?.textContent).toBe("No usage this week");
    }
  });

  it("shows a team beside its workspace", async () => {
    await render(weeklyReply({ groups: { team: [teamGroup("Core", sumOf({ input: 1 }))] } }));
    expect(host.querySelector('[aria-label="Teams"] .stats__top-name')?.textContent).toMatch(/^CoreA/);
  });

  it("draws nothing over the answer of another tab", async () => {
    await render(breakdownReply());
    expect(host.innerHTML).toBe("");
  });

  it("opens the badge gallery from this week's badge panel, which waits for the rows", async () => {
    history.ready = false;
    await render();
    expect(badges()).toBeNull();
    history.ready = true;
    const { onOpenGallery } = await render(weeklyReply());
    act(() => present(host.querySelector<HTMLButtonElement>(".stats__link"), "the gallery door").click());
    expect(onOpenGallery).toHaveBeenCalledOnce();
  });

  it("reads no row of the ledger for a past week, and shows no badge there", async () => {
    await render(LAST);
    expect([history.reads, badges()]).toEqual([0, null]);
  });

  describe("the highest limit readings", () => {
    const peaksOf = (usedPct: number, laterKnown: LimitsPeaks["laterKnown"] = []): LimitsPeaks => ({
      peaks: [{ agent: "claude", windowMinutes: 300, usedPct, at: NOW, resetsAt: null, coveredSince: NOW - 30 * DAY }],
      knownSince: NOW - 30 * DAY,
      laterKnown,
    });
    const card = () => present(host.querySelector('[aria-label="Limits — highest readings"]'), "the limits' card");
    const values = () => [...card().querySelectorAll(".stats__top-row b")].map((cell) => cell.textContent);

    it("shows a reading that arrives while the tab is open", async () => {
      limitsPeaks.mockResolvedValue(peaksOf(40));
      await render();
      expect(values()).toEqual(["40%"]);
      limitsPeaks.mockResolvedValue(peaksOf(55));
      await act(async () => hear({ kind: "standing", standing: limitsStanding([]) }));
      expect(values()).toEqual(["55%"]);
    });

    it("are asked for of the answer's own days", async () => {
      await render(LAST);
      expect(limitsPeaks).toHaveBeenLastCalledWith("2026-12-14", "2026-12-20");
      await render(THIS);
      expect(limitsPeaks).toHaveBeenLastCalledWith("2026-12-21", "2026-12-22");
    });

    it("says under the rows what was not recorded yet that week", async () => {
      limitsPeaks.mockResolvedValue(peaksOf(40, [{ agent: "kimi", windowMinutes: 10_080, coveredSince: NOW - DAY }]));
      await render(LAST);
      expect(card().lastElementChild?.className).toBe("stats__top-empty");
      expect(card().lastElementChild?.textContent).toMatch(/^Not recorded yet that week: kimi week \(from Nov \d+\)\.$/);
    });
  });
});
