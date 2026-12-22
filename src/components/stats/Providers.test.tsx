// @vitest-environment happy-dom
import { act, createElement } from "react";
import { ledgerOf } from "../../domain/usage/history/ledger.testSupport";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { formatMoment } from "../../presentation/format";
import type { UsageRow } from "../../domain/usage/history/event";
import { usageEvent as baseEvent, type UsageRowOverrides } from "../../domain/usage/history/event.testSupport";
import type { AgentLimits } from "../../ipc/generated/limits/AgentLimits";
import { agentLimits, DAY, HOUR, LIMITS_NOW as NOW, limitsStanding, MINUTE } from "../../presentation/usage/limits.testSupport";
import { Providers } from "./Providers";
import { present } from "@keepdeck/plugin-api/testing";

/** The provider section over limits stated in full: the instant they were
 * judged at is the only clock here. */

/** A mark for codex alone: the others have none and fall back to a prompt. */
const ICONS = new Map([["codex", { viewBox: "0 0 10 10", paths: [{ d: "M0 0h10v10H0z" }] }]]);
const REPORTED = { reportedAt: NOW - MINUTE };
const WEEK = { resetsAt: NOW + 3 * DAY, windowMinutes: 10_080 };

const usageEvent = (over: UsageRowOverrides = {}): UsageRow =>
  baseEvent({
    occurredAt: NOW - HOUR,
    capturedAt: NOW,
    paneName: "auth-refactor",
    sessionId: "session-123456789",
    rootSessionId: "session-123456789",
    tokens: { input: 1_000, output: 100, cacheRead: 500 },
    costUsd: 0.25,
    ...over,
  });

describe("Providers", () => {
  let root: Root;
  let host: HTMLElement;

  beforeEach(() => {
    vi.setSystemTime(NOW);
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
  });

  const render = (agents: AgentLimits[], events: UsageRow[] = [usageEvent()]) =>
    act(() =>
      root.render(
        createElement(Providers, { limits: limitsStanding(agents), ledger: ledgerOf(events), colors: new Map(), agentIcons: ICONS }),
      ),
    );

  it("draws one card per provider, and in it each live window beside its own chart", () => {
    render([agentLimits("codex", [{ usedPct: 34 }, { ...WEEK, usedPct: 51 }], REPORTED)]);
    const cards = host.querySelectorAll(".stats__provider");
    expect(cards).toHaveLength(1);
    const card = present(cards[0], "the codex card");
    // The name and the report age once, in the head — named by the agent's
    // own mark, as the deck names it, not by a dot of its line's colour.
    expect(card.querySelector(".stats__provider-head")?.textContent).toBe("codexUpdated 1m ago");
    expect(card.querySelector(".stats__provider-head svg path")?.getAttribute("d")).toBe("M0 0h10v10H0z");
    expect(card.querySelector(".stats__provider-head i")).toBeNull();
    // The fuller week first, then the 5h window — each a tile and a chart.
    const rows = [...card.querySelectorAll(".stats__provider-row")];
    expect(rows.map((row) => row.querySelector(".stats__window-label")?.textContent)).toEqual(["week", "5h"]);
    expect(rows.every((row) => row.querySelector(".stats__limits-chart") !== null)).toBe(true);
    expect(rows[1]?.textContent).toContain(`resets in 2h 0m · ${formatMoment(NOW + 2 * HOUR, NOW)}`);
    // The 5h chart runs on its own hours.
    expect(rows[1]?.querySelector(".stats__limits-ticks")?.textContent).toMatch(/\d\d:00/);
    // Each tile draws the shared fill bar, and nothing on it but the fill.
    expect(card.querySelectorAll(".usage-bar")).toHaveLength(2);
    expect(card.querySelectorAll(".stats__window-bar > i")).toHaveLength(0);
    const chart = present(rows[0]?.querySelector(".stats__limits-chart"), "the week's chart");
    expect(chart.querySelector(".stats__limits-edges")?.textContent).toMatch(/^started .+resets .+$/);
    expect(chart.querySelector(".stats__limits-now-label")?.textContent).toMatch(/^now · /);
  });

  it("says the race on the lead tile's own line, and marks the run-out on the chart's ceiling", () => {
    const outAt = NOW + 131 * MINUTE;
    render([
      agentLimits("claude", [
        {
          usedPct: 62,
          resetsAt: NOW + 155 * MINUTE,
          observed: [{ at: NOW - 40 * MINUTE, usedPct: 50 }, { at: NOW, usedPct: 62 }],
          forecast: { kind: "out", outAt, urgency: "warn" },
          paceEnds: { at: outAt, usedPct: 100 },
        },
      ]),
    ]);
    expect(host.querySelector(".stats__window--lead")?.textContent).toContain("Will hit the limit in ~2h 11m");
    expect(host.querySelector(".stats__limits-end.usage-level--warn")).not.toBeNull();
    expect(host.querySelector(".stats__limits-end-label")?.textContent).toMatch(/^limit ~/);
    expect(host.querySelector(".stats__limits-projection")).not.toBeNull();
  });

  it("says when there is no pace to read yet, and draws no projection", () => {
    render([agentLimits("claude", [{ usedPct: 62 }])]);
    expect(host.textContent).toContain("No forecast yet — too few recent reports");
    expect(host.textContent).not.toContain("the limit");
    expect(host.querySelector(".stats__limits-projection")).toBeNull();
  });

  it("dims a reset window on its own small tile, and says a stale report's age once", () => {
    render([
      agentLimits(
        "claude",
        [{ usedPct: 10, resetsAt: NOW - HOUR, over: true }, { ...WEEK, usedPct: 81 }],
        { reportedAt: NOW - 2 * HOUR, old: true },
      ),
    ]);
    const card = present(host.querySelector(".stats__provider"), "the claude card");
    expect(card.querySelector(".stats__provider-head small")?.className).toBe("usage-level--warn");
    expect(card.querySelector(".stats__provider-head")?.textContent).toContain("Updated 2h ago");
    expect(card.textContent?.match(/Updated/g)).toHaveLength(1);
    const reset = present(card.querySelector(".stats__window--expired"), "the reset tile");
    expect(reset.textContent).toContain("reset — waiting for its next report");
    // The live week is charted; the reset 5h window is a small tile.
    expect(card.querySelector(".stats__provider-row .stats__window-label")?.textContent).toBe("week");
    expect(card.querySelector(".stats__provider-others .stats__window--expired")).not.toBeNull();
  });

  it("says a window's own age on its tile when a fresh report left it as it was", () => {
    render([agentLimits("claude", [{ usedPct: 34 }, { ...WEEK, usedPct: 51, readAt: NOW - 2 * HOUR, old: true }], REPORTED)]);
    const aged = [...host.querySelectorAll(".stats__window")].filter((tile) => tile.textContent?.includes("Updated 2h ago"));
    expect(aged.map((tile) => tile.querySelector(".stats__window-label")?.textContent)).toEqual(["week"]);
  });

  it("demotes a window on the card already drawn as soon as it is told to be over", () => {
    render([agentLimits("codex", [{ usedPct: 90 }])]);
    expect(host.querySelector(".stats__window--expired")).toBeNull();
    expect(host.querySelector(".stats__limits-chart")).not.toBeNull();

    render([agentLimits("codex", [{ usedPct: 90, resetsAt: NOW - 1, over: true }])]);
    expect(host.querySelector(".stats__window--expired")).not.toBeNull();
    expect(host.textContent).toContain("reset — waiting for its next report");
    expect(host.querySelector(".stats__limits-chart")).toBeNull();
  });

  it("draws no usage bars — the user wants none on Limits — and so no note about them", () => {
    const drawnOver = (events: UsageRow[]) => {
      render([agentLimits("codex", [{ ...WEEK, usedPct: 20 }], REPORTED)], events);
      return host.innerHTML;
    };
    // Whatever a bar were called, and wherever on the tab it stood, the tab
    // is the same without any usage; and its chart holds lines alone.
    const unused = drawnOver([]);
    expect(drawnOver([usageEvent({ occurredAt: NOW - DAY }), usageEvent()])).toBe(unused);
    const chart = present(host.querySelector(".stats__limits-chart"), "the chart");
    expect(new Set([...present(chart.querySelector("svg"), "the drawing").children].map((mark) => mark.tagName.toLowerCase()))).toEqual(
      new Set(["line", "polyline"]),
    );
    expect(host.querySelector(".stats__coverage")).toBeNull();
  });

  it("opens a dated card where the pointer is: reported or projected, and this machine's day", () => {
    render([agentLimits("codex", [{ ...WEEK, usedPct: 20 }], REPORTED)]);
    const area = present(host.querySelector<HTMLElement>(".stats__limits-plot"), "the plot");
    area.getBoundingClientRect = () => ({ top: 0, left: 0, right: 1000, bottom: 120, width: 1000, height: 120, x: 0, y: 0, toJSON: () => ({}) });
    // The lone reading stands four days into the week: at 4/7 of the plot.
    act(() => area.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: 571, clientY: 100 })));
    const card = present(document.querySelector<HTMLElement>("[role='tooltip']"), "the hover card");
    expect(card.textContent).toContain("Observed");
    expect(card.textContent).toContain("20% used");
    expect(card.textContent).toMatch(/This machine that day: .+ tokens/);
    expect(area.querySelector(".stats__limits-cursor")).not.toBeNull();
    act(() => area.dispatchEvent(new MouseEvent("mouseout", { bubbles: true })));
    expect(document.querySelector("[role='tooltip']")).toBeNull();
    // From the keyboard, the point is read aloud as it moves.
    act(() => area.focus());
    act(() => area.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true })));
    expect(host.querySelector("[role='status']")?.textContent).toMatch(/: Observed, 20% used/);
  });

  it("says of a lone reading that it is one", () => {
    render([agentLimits("codex", [{ ...WEEK, usedPct: 20 }], REPORTED)], [usageEvent({ agent: "claude" })]);
    expect(host.querySelector(".stats__limits-lone")?.textContent).toBe("1 report so far");
  });

  it("says how the tab fills before any CLI reports its limits", () => {
    render([]);
    expect(host.textContent).toBe("No provider reports yet. Windows appear once a CLI reports its account limits.");
  });
});
