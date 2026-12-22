// @vitest-environment happy-dom
import { act, createElement, useState, type ReactElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { usageEvent } from "../../domain/usage/history/event.testSupport";
import { ledgerOf } from "../../domain/usage/history/ledger.testSupport";
import { BackIcon, ForwardIcon } from "../../ui/icons";
import { Weekly } from "./Weekly";
import { present } from "@keepdeck/plugin-api/testing";
import { NO_TEAM_HISTORY } from "../../domain/usage/stats/teams";
import type { LimitsPeaks } from "../../ipc/generated/limits/LimitsPeaks";
import type { LimitsTold } from "../../ipc/generated/limits/LimitsTold";
import { limitsStanding } from "../../presentation/usage/limits.testSupport";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import { createLimitsFeed } from "../../app/testing";

const limitsPeaks = vi.hoisted(() => vi.fn<(from: string, to: string) => Promise<LimitsPeaks | null>>());
vi.mock("../../ipc/limits", () => ({ limitsPeaks }));

/** The kept awards are the notifier's, through the runtime; these cases are
 * about the ledger's own crossings, so none is kept. */
vi.mock("../../app/useKeptAchievements", () => ({ useKeptAchievements: () => new Set<string>() }));

/** The tab maps weeklyView (tested on its own); the cases here read what
 * the reader sees and what the tab emits. */
const NOW = Date.parse("2026-11-11T19:00:00Z");
const DAY = 86_400_000;

describe("Weekly", () => {
  let root: Root;
  let host: HTMLElement;

  let hear: (told: LimitsTold) => void;
  let feed: ReturnType<typeof createLimitsFeed>;

  beforeEach(async () => {
    limitsPeaks.mockReset().mockResolvedValue(null);
    feed = createLimitsFeed(async (onTold) => void (hear = onTold));
    await feed.start();
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
  });
  afterEach(() => act(() => root.unmount()));

  /** The week is the app-level view's; the host keeps it as the owner does. */
  function Host({ onOpenGallery }: { onOpenGallery(): void }) {
    const [week, setWeek] = useState<number | null>(null);
    const rows = [usageEvent({ occurredAt: NOW - 60_000, costUsd: 3 }), usageEvent({ occurredAt: NOW - 9 * DAY, costUsd: 7 })];
    return createElement(Weekly, {
      ledger: ledgerOf(rows), now: NOW, week, onSelectWeek: setWeek, teams: NO_TEAM_HISTORY, measure: "spend", onOpenGallery,
    });
  }
  const mount = (tab: ReactElement) => act(async () => root.render(createElement(AppRuntimeProvider, { runtime: { limits: feed } }, tab)));
  const render = async (onOpenGallery = vi.fn()) => {
    await mount(createElement(Host, { onOpenGallery }));
    return onOpenGallery;
  };
  const page = (label: string) => act(async () => arrow(label).click());
  const arrow = (label: string) => present(host.querySelector<HTMLButtonElement>(`[aria-label="${label}"]`), label);

  it("opens on this week and pages back to an earlier one and forward again", async () => {
    await render();
    expect(host.querySelector(".stats__weeknav b")?.textContent).toMatch(/^This week/);
    expect(host.querySelector(".stats__week-value")?.textContent).toBe("≈$3.00");
    expect(arrow("Later week").disabled).toBe(true);
    // The shared small button, drawn with the icon set's chevrons — back for
    // the earlier week, forward for the later one — and no text glyph.
    for (const [label, icon] of [["Earlier week", BackIcon], ["Later week", ForwardIcon]] as const) {
      expect([...arrow(label).classList]).toEqual(["kd-btn", "kd-btn--secondary", "kd-btn--sm"]);
      expect(arrow(label).innerHTML).toBe(renderToStaticMarkup(createElement(icon)));
    }
    await page("Earlier week");
    expect(host.querySelector(".stats__weeknav b")?.textContent).not.toMatch(/^This week/);
    expect(host.querySelector(".stats__week-value")?.textContent).toBe("≈$7.00");
    await page("Later week");
    expect(host.querySelector(".stats__weeknav b")?.textContent).toMatch(/^This week/);
  });

  it("says a week with no usage in words, in place of its bars and list rows", async () => {
    await mount(
        createElement(Weekly, {
          ledger: ledgerOf([]), now: NOW, week: null, onSelectWeek: vi.fn(), teams: NO_TEAM_HISTORY, measure: "tokens", onOpenGallery: vi.fn(),
        }),
    );
    const said = (selector: string) => [...host.querySelectorAll(selector)].map((node) => node.textContent);
    expect(said(".stats__bars--empty")).toEqual(["No usage this week", "No usage this week"]);
    expect(host.querySelectorAll(".stats__bars span")).toHaveLength(0);
    for (const title of ["Teams", "Models"]) {
      expect(host.querySelector(`[aria-label="${title}"] .stats__top-empty`)?.textContent).toBe("No usage this week");
    }
  });

  it("opens the badge gallery from this week's badge panel", async () => {
    const open = await render();
    act(() => present(host.querySelector<HTMLButtonElement>(".stats__link"), "the gallery door").click());
    expect(open).toHaveBeenCalledOnce();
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

    it("says under the rows what was not recorded yet that week", async () => {
      limitsPeaks.mockResolvedValue(peaksOf(40, [{ agent: "kimi", windowMinutes: 10_080, coveredSince: NOW - 2 * DAY }]));
      await render();
      await page("Earlier week");
      expect(card().lastElementChild?.className).toBe("stats__top-empty");
      expect(card().lastElementChild?.textContent).toMatch(/^Not recorded yet that week: kimi week \(from Nov \d+\)\.$/);
    });
  });
});
