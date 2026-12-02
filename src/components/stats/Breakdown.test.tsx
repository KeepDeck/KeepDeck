// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import type { UsageRow } from "../../domain/usage/history/event";
import { TEST_NOW, usageEvent } from "../../domain/usage/history/event.testSupport";
import { ledgerOf } from "../../domain/usage/history/ledger.testSupport";
import type { StatsDimension } from "../../domain/usage/stats/dimensions";
import { Breakdown } from "./Breakdown";
import { present } from "@keepdeck/plugin-api/testing";
import { NO_TEAM_HISTORY } from "../../domain/usage/stats/teams";
import { BREAKDOWN_ROW_ESTIMATE_PX } from "../../presentation/stats/breakdownView";

/** The table maps breakdownView (tested on its own); the cases here read
 * what the reader sees and what the table emits. */
const NOW = TEST_NOW;
const rows: UsageRow[] = ["s1", "s2"].map((sessionId, i) =>
  usageEvent({ occurredAt: NOW - 60_000, sessionId, paneName: `pane ${sessionId}`, costUsd: 2 - i }),
);
/** One workspace of many sessions — more than a window holds. */
const many: UsageRow[] = Array.from({ length: 200 }, (_, i) =>
  usageEvent({ occurredAt: NOW - 60_000, sessionId: `m${i}`, paneName: `pane m${i}`, costUsd: 200 - i }),
);
const ROW = BREAKDOWN_ROW_ESTIMATE_PX;

describe("Breakdown", () => {
  let root: Root;
  let host: HTMLElement;
  let restore: () => void;

  beforeEach(() => {
    // A fold plays out on animation frames: the clock is the test's.
    vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame", "performance", "setTimeout", "clearTimeout"] });
    installResizeObserver();
    // Ten rows tall; every row measures as the estimate, so nothing shifts.
    restore = pinListViewport("stats__bd-list", 10 * ROW, 900, ROW);
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    restore();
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
  /** The table's own rows — not its head, nor the pinned copy of a group. */
  const bodyRows = () =>
    [...host.querySelectorAll(".stats__bd-row:not(.stats__bd-row--head)")].filter((row) => row.closest(".stats__bd-pinned") === null);
  const sessionRows = () => bodyRows().filter((row) => row.classList.contains("stats__bd-row--child"));
  const list = () => present(host.querySelector<HTMLElement>(".stats__bd-list"), "the table's list");
  const toggleOf = (name: string) =>
    present(
      [...host.querySelectorAll<HTMLButtonElement>(".stats__bd-list .stats__bd-toggle")].find(
        (toggle) => toggle.closest(".stats__bd-pinned") === null && toggle.textContent === name,
      ),
      `${name}'s toggle`,
    );
  /** A fold played out to its end. */
  const playedOut = () => act(() => vi.advanceTimersByTime(1_000));
  /** The reader opens (or closes) a group, and the fold lands. */
  const toggle = (name: string) => {
    act(() => toggleOf(name).click());
    playedOut();
  };
  const scrollTo = (top: number) =>
    act(() => {
      list().scrollTop = top;
      list().dispatchEvent(new Event("scroll"));
    });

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

  it("says its notes in the panel's foot, after the table — not under its rows, where an opened group would move them", () => {
    render("workspace");
    const notes = present(host.querySelector(".stats__bd-panel > .stats__bd-notes"), "the panel's notes");
    expect(notes.previousElementSibling?.classList.contains("stats__bd")).toBe(true);
    expect([...notes.querySelectorAll(".stats__coverage")].map((note) => note.textContent)).not.toEqual([]);
  });

  it("opens a group into its sessions and closes it again, the sessions rolling up into it", () => {
    render("workspace");
    const group = () => toggleOf("KeepDeck");
    // The house's chevron, turned with the group — not a glyph of its own.
    const chevron = () => present(group().querySelector(".kd-chevron"), "the group's chevron");
    expect(group().getAttribute("aria-expanded")).toBe("false");
    expect(chevron().classList.contains("kd-chevron--open")).toBe(false);
    toggle("KeepDeck");
    expect(group().getAttribute("aria-expanded")).toBe("true");
    expect(chevron().classList.contains("kd-chevron--open")).toBe(true);
    expect(sessionRows().map((row) => row.querySelector(".stats__bd-name b")?.textContent)).toEqual(["pane s1", "pane s2"]);
    act(() => group().click());
    expect(chevron().classList.contains("kd-chevron--open")).toBe(false);
    // The list's own fold: the sessions roll up as ghosts — inert, hidden
    // from a reader — then go.
    const ghosts = () => [...host.querySelectorAll<HTMLElement>("[inert][aria-hidden='true'] .stats__bd-row--child")];
    expect(ghosts()).toHaveLength(2);
    playedOut();
    expect(ghosts()).toHaveLength(0);
    expect(sessionRows()).toHaveLength(0);
  });

  it("lists every session of an opened group, mounting only the window of them in view", () => {
    render("workspace", vi.fn(), many);
    toggle("KeepDeck");
    // All 200 have their room in the list; a window's worth is drawn.
    const spacer = present(list().firstElementChild?.nextElementSibling ?? list().firstElementChild, "the list's spacer");
    expect(spacer instanceof HTMLElement && spacer.style.height).toBe(`${201 * ROW}px`);
    expect(sessionRows().length).toBeGreaterThan(5);
    expect(sessionRows().length).toBeLessThan(40);
    expect(host.textContent).not.toMatch(/\d+ more/);
    // Scrolled to the foot, the last session is drawn.
    scrollTo(201 * ROW - 10 * ROW);
    expect(sessionRows().map((row) => row.querySelector(".stats__bd-name b")?.textContent)).toContain("pane m199");
  });

  it("pins the opened group over its sessions as they scroll — the pointer's alone, and it closes the group", () => {
    render("workspace", vi.fn(), many);
    toggle("KeepDeck");
    scrollTo(50 * ROW);
    const pinned = present(host.querySelector<HTMLElement>(".stats__bd-pinned .stats__bd-row"), "the pinned group");
    expect(pinned.querySelector(".stats__bd-name b")?.textContent).toBe("KeepDeck");
    // The real row is the one the keyboard and a reader reach.
    expect(pinned.getAttribute("aria-hidden")).toBe("true");
    const close = present(pinned.querySelector<HTMLButtonElement>(".stats__bd-toggle"), "the pinned group's toggle");
    expect(close.tabIndex).toBe(-1);
    expect(close.hasAttribute("aria-expanded")).toBe(false);
    act(() => close.click());
    playedOut();
    expect(host.querySelector(".stats__bd-pinned .stats__bd-row")).toBeNull();
    expect(bodyRows().map((row) => row.querySelector(".stats__bd-name b")?.textContent)).toEqual(["KeepDeck"]);
  });

  it("pins no group while none is open", () => {
    render("workspace", vi.fn(), many);
    expect(host.querySelector(".stats__bd-pinned .stats__bd-row")).toBeNull();
  });

  it("draws an opened group's session bars inside their tracks", () => {
    // Lone's one session is the whole of a group smaller than Big: on the
    // groups' scale its bar would run past its track, over the cells beside.
    const events = [
      { workspaceName: "Big", sessionId: "b1", costUsd: 6 },
      { workspaceName: "Lone", sessionId: "l1", costUsd: 4 },
    ].map((row) => usageEvent({ occurredAt: NOW - 60_000, ...row }));
    render("workspace", vi.fn(), events);
    toggle("Lone");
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
