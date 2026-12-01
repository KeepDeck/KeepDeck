// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageRow } from "../../domain/usage/history/event";
import { TEST_NOW, usageEvent } from "../../domain/usage/history/event.testSupport";
import { ledgerOf } from "../../domain/usage/history/ledger.testSupport";
import type { StatsDimension } from "../../domain/usage/stats/dimensions";
import { Breakdown } from "./Breakdown";
import { present } from "@keepdeck/plugin-api/testing";
import { NO_TEAM_HISTORY } from "../../domain/usage/stats/teams";

/** The table maps breakdownView (tested on its own); the cases here read
 * what the reader sees and what the table emits. */
const NOW = TEST_NOW;
const rows: UsageRow[] = ["s1", "s2"].map((sessionId, i) =>
  usageEvent({ occurredAt: NOW - 60_000, sessionId, paneName: `pane ${sessionId}`, costUsd: 2 - i }),
);

describe("Breakdown", () => {
  let root: Root;
  let host: HTMLElement;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
  });

  const reveal = vi.fn();
  const render = (dimension: StatsDimension, onSelectDimension = vi.fn(), events = rows) => {
    act(() =>
      root.render(
        createElement(Breakdown, {
          ledger: ledgerOf(events),
          period: 7,
          workspace: null,
          now: NOW,
          colors: new Map(),
          perModelSince: null,
          teams: NO_TEAM_HISTORY,
          sessions: { held: (session: { sessionId: string }) => session.sessionId === "s1", reveal },
          dimension,
          order: "amount",
          measure: "spend",
          onSelectDimension,
          onSelectOrder: () => {},
        }),
      ),
    );
    return onSelectDimension;
  };
  const bodyRows = () => [...host.querySelectorAll(".stats__bd-row:not(.stats__bd-row--head)")];

  it("lists the groups with their money and emits a new grouping", () => {
    const pick = render("workspace");
    expect(bodyRows().map((row) => row.querySelector(".stats__bd-name")?.textContent)).toEqual(["KeepDeck"]);
    expect(bodyRows()[0]?.textContent).toContain("≈$3.00");
    const agent = present(
      [...host.querySelectorAll<HTMLButtonElement>(".stats__choices button")].find((b) => b.textContent === "Agent"),
      "the Agent choice",
    );
    act(() => agent.click());
    expect(pick).toHaveBeenCalledWith("agent");
  });

  it("opens a group into its sessions and closes it again, the sessions rolling up into it", () => {
    vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame", "performance"] });
    render("workspace");
    const toggle = () => present(host.querySelector<HTMLButtonElement>(".stats__bd-toggle"), "the group toggle");
    // The house's chevron, turned with the group — not a glyph of its own.
    const chevron = () => present(toggle().querySelector(".kd-chevron"), "the group's chevron");
    expect(toggle().getAttribute("aria-expanded")).toBe("false");
    expect(chevron().classList.contains("kd-chevron--open")).toBe(false);
    act(() => toggle().click());
    expect(toggle().getAttribute("aria-expanded")).toBe("true");
    expect(chevron().classList.contains("kd-chevron--open")).toBe(true);
    expect(host.querySelectorAll(".stats__bd-row--child")).toHaveLength(2);
    act(() => toggle().click());
    expect(chevron().classList.contains("kd-chevron--open")).toBe(false);
    // The house's fold (FoldBlock): the sessions roll up, inert, then go.
    const fold = present(host.querySelector<HTMLElement>("[role='rowgroup']"), "the group's fold");
    expect(fold.querySelectorAll(".stats__bd-row--child")).toHaveLength(2);
    expect(fold.inert).toBe(true);
    act(() => vi.advanceTimersByTime(1_000));
    expect(host.querySelectorAll(".stats__bd-row--child")).toHaveLength(0);
  });

  it("draws an opened group's session bars inside their tracks", () => {
    // Lone's one session is the whole of a group smaller than Big: on the
    // groups' scale its bar would run past its track, over the cells beside.
    const events = [
      { workspaceName: "Big", sessionId: "b1", costUsd: 6 },
      { workspaceName: "Lone", sessionId: "l1", costUsd: 4 },
    ].map((row) => usageEvent({ occurredAt: NOW - 60_000, ...row }));
    render("workspace", vi.fn(), events);
    const lone = present(
      [...host.querySelectorAll<HTMLButtonElement>(".stats__bd-toggle")].find((toggle) => toggle.textContent === "Lone"),
      "Lone's toggle",
    );
    act(() => lone.click());
    const bars = [...host.querySelectorAll<HTMLElement>(".stats__bd-row--child .stats__bd-bar")];
    expect(bars.map((bar) => bar.style.width)).toEqual(["100%"]);
  });

  it("names sessions by their pane and offers nothing to open under them", () => {
    render("session");
    expect(bodyRows().map((row) => row.querySelector(".stats__bd-name b")?.textContent)).toEqual(["pane s1", "pane s2"]);
    expect(host.querySelector(".stats__bd-toggle")).toBeNull();
  });

  it("opens the pane of a session a pane still holds", () => {
    render("session");
    const open = [...host.querySelectorAll<HTMLButtonElement>(".stats__bd-row .stats__link")];
    expect(open.map((button) => button.textContent)).toEqual(["Open ↗"]);
    act(() => open[0]?.click());
    expect(reveal).toHaveBeenCalledWith({ agent: "codex", sessionId: "s1" });
  });
});
