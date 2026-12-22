// @vitest-environment happy-dom
import { act, createElement, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { present } from "@keepdeck/plugin-api/testing";
import type { UsageGroupKey } from "../../ipc/generated/usage/UsageGroupKey";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { BREAKDOWN_ROW_ESTIMATE_PX } from "../../presentation/stats/breakdownView";
import { breakdownReply, sessionGroup, sumOf, workspaceGroup, workspaceOf } from "../../presentation/stats/usageReply.testSupport";
import { Breakdown } from "./Breakdown";

/** The table maps breakdownView (tested on its own); the cases here read
 * what the reader sees and what the table emits. */
const NOW = Date.UTC(2026, 11, 22, 12);
const KEEPDECK = workspaceOf("KeepDeck");
const OPENED: UsageGroupKey = { kind: "workspace", identity: KEEPDECK.identity };
const GROUP = workspaceGroup(KEEPDECK, sumOf({ input: 3, cacheReads: 70 }, { costs: { input: 3, cacheReads: 0 } }));
const named = (id: string) => sessionGroup(id, sumOf({ input: 1 }, { costs: { input: 1 } }), { name: `pane ${id}` });
const TWO = ["s1", "s2"].map(named);
/** More than a window holds. */
const MANY = Array.from({ length: 200 }, (_, at) => named(`m${at}`));

const shut = (over: Parameters<typeof breakdownReply>[0] = {}) => breakdownReply({ measure: "spend", groups: { workspace: [GROUP] }, ...over });
const opened = (sessions = TWO) => shut({ opened: OPENED, sessions });
const bySession = () => shut({ dimension: "session", groups: { session: TWO }, workspaces: [KEEPDECK] });
const ROW = BREAKDOWN_ROW_ESTIMATE_PX;

describe("Breakdown", () => {
  let root: Root;
  let host: HTMLElement;
  let restore: () => void;

  beforeEach(() => {
    // A fold plays out on animation frames: the clock is the test's.
    vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame", "performance", "setTimeout", "clearTimeout", "setInterval", "clearInterval", "Date"] });
    vi.setSystemTime(NOW);
    vi.clearAllMocks();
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
  const held = vi.fn((session: { sessionId: string }) => session.sessionId === "s1");
  type Props = ComponentProps<typeof Breakdown>;
  const picks = { selectDimension: vi.fn(), selectOrder: vi.fn(), selectOpened: vi.fn() };
  /** What stays the same from one render of the dialog to the next. */
  const steady: Omit<Props, "reply" | "view"> = { deck: [{ id: "KeepDeck", name: "KeepDeck", cwd: KEEPDECK.folder }], agents: [], colors: new Map(), sessions: { held, reveal } };
  const render = (reply: UsageReply, view: Partial<Props["view"]> = {}) =>
    act(() => root.render(createElement(Breakdown, { reply, view: { workspace: null, dimension: "workspace", order: "amount", ...picks, ...view }, ...steady })));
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
  /** The answer with the group's sessions comes, and the fold lands. */
  const open = (sessions = TWO) => {
    render(shut());
    render(opened(sessions));
    playedOut();
  };
  const scrollTo = (top: number) =>
    act(() => {
      list().scrollTop = top;
      list().dispatchEvent(new Event("scroll"));
    });

  const nameIn = (row: Element) => row.querySelector(".stats__bd-name b")?.textContent;
  const choice = (label: string) =>
    present([...host.querySelectorAll<HTMLButtonElement>(".stats__choices button")].find((button) => button.textContent === label), label);

  it("lists the groups with their figures and emits a new grouping and order", () => {
    render(shut());
    expect(bodyRows().map(nameIn)).toEqual(["KeepDeck"]);
    const heads = [...host.querySelectorAll('[role="columnheader"]')].map((head) => head.textContent);
    expect(heads).toEqual(["Workspace ▸ Session", "Share", "Cost", "Cache reads", "vs before", "Output", "Last", ""]);
    expect([...present(bodyRows()[0], "the row").querySelectorAll('[role="cell"]')].map((cell) => cell.textContent)).toEqual([
      "KeepDeck", "—", "≈$3.00", "≈$0.00", "—", "0", "now", "",
    ]);
    act(() => choice("Agent").click());
    expect(picks.selectDimension).toHaveBeenCalledWith("agent");
    act(() => choice("By change").click());
    expect(picks.selectOrder).toHaveBeenCalledWith("change");
  });

  it("dims the order by change over a period that cannot be compared", () => {
    render(shut({ found: { comparable: false } }), { order: "change" });
    expect([choice("By change").disabled, choice("By change").getAttribute("aria-pressed"), choice("By cost").getAttribute("aria-pressed")]).toEqual([true, "false", "true"]);
  });

  it("says that nothing was used in place of the table, under the choices", () => {
    render(shut({ answer: { used: false }, groups: {} }));
    expect(host.querySelector('[role="table"]')).toBeNull();
    expect(host.querySelector(".stats__empty")?.textContent).toBe("No usage in 7 days");
    expect(choice("Agent").disabled).toBe(false);
  });

  it("says its notes in the panel's foot, after the table — not under its rows, where an opened group would move them", () => {
    render(shut({ found: { someInferred: true } }));
    const notes = present(host.querySelector(".stats__bd-panel > .stats__bd-notes"), "the panel's notes");
    expect(notes.previousElementSibling?.classList.contains("stats__bd")).toBe(true);
    expect([...notes.querySelectorAll(".stats__note")].map((note) => note.textContent)).not.toEqual([]);
  });

  it("opens a group once its sessions are there, and not at the click", () => {
    render(shut());
    // The house's chevron, turned with the group — not a glyph of its own.
    const chevron = () => present(toggleOf("KeepDeck").querySelector(".kd-chevron"), "the group's chevron");
    const ghosts = () => [...host.querySelectorAll<HTMLElement>("[inert][aria-hidden='true'] .stats__bd-row--child")];
    act(() => toggleOf("KeepDeck").click());
    expect(picks.selectOpened).toHaveBeenLastCalledWith(OPENED);
    playedOut();
    expect([toggleOf("KeepDeck").getAttribute("aria-expanded"), chevron().classList.contains("kd-chevron--open"), sessionRows()]).toEqual(["false", false, []]);

    render(opened());
    playedOut();
    expect(toggleOf("KeepDeck").getAttribute("aria-expanded")).toBe("true");
    expect(chevron().classList.contains("kd-chevron--open")).toBe(true);
    expect(sessionRows().map(nameIn)).toEqual(["pane s1", "pane s2"]);

    act(() => toggleOf("KeepDeck").click());
    expect(picks.selectOpened).toHaveBeenLastCalledWith(null);
    expect(ghosts(), "they stay until the answer without them").toHaveLength(0);
    expect(sessionRows()).toHaveLength(2);
    render(shut());
    // The list's own fold: the sessions roll up as ghosts — inert, hidden
    // from a reader — then go.
    expect(ghosts()).toHaveLength(2);
    playedOut();
    expect([ghosts(), sessionRows()]).toEqual([[], []]);
  });

  it("folds nothing when another grouping comes in place of an opened group", () => {
    open();
    render(bySession(), { dimension: "session" });
    expect(host.querySelector("[inert]")).toBeNull();
    expect(bodyRows().map(nameIn)).toEqual(["pane s1", "pane s2"]);
  });

  it("lists every session of an opened group, mounting only the window of them in view", () => {
    open(MANY);
    // All 200 have their room in the list; a window's worth is drawn.
    const spacer = present(list().firstElementChild?.nextElementSibling ?? list().firstElementChild, "the list's spacer");
    expect(spacer instanceof HTMLElement && spacer.style.height).toBe(`${201 * ROW}px`);
    expect(sessionRows().length).toBeGreaterThan(5);
    expect(sessionRows().length).toBeLessThan(40);
    expect(host.textContent).not.toMatch(/\d+ more/);
    // Scrolled to the foot, the last session is drawn.
    scrollTo(201 * ROW - 10 * ROW);
    expect(sessionRows().map(nameIn)).toContain("pane m199");
  });

  it("pins the opened group over its sessions as they scroll — the pointer's alone, and it closes the group", () => {
    open(MANY);
    scrollTo(50 * ROW);
    const pinned = present(host.querySelector<HTMLElement>(".stats__bd-pinned .stats__bd-row"), "the pinned group");
    expect(nameIn(pinned)).toBe("KeepDeck");
    // The real row is the one the keyboard and a reader reach.
    expect(pinned.getAttribute("aria-hidden")).toBe("true");
    const close = present(pinned.querySelector<HTMLButtonElement>(".stats__bd-toggle"), "the pinned group's toggle");
    expect(close.tabIndex).toBe(-1);
    expect(close.hasAttribute("aria-expanded")).toBe(false);
    act(() => close.click());
    expect(picks.selectOpened).toHaveBeenLastCalledWith(null);
    render(shut());
    playedOut();
    expect(host.querySelector(".stats__bd-pinned .stats__bd-row")).toBeNull();
    expect(bodyRows().map(nameIn)).toEqual(["KeepDeck"]);
  });

  it("draws no row again for an answer that says the same, nor for another render of the dialog", () => {
    const reply = bySession();
    render(reply, { dimension: "session" });
    const drawn = held.mock.calls.length;
    expect(drawn).toBeGreaterThan(0);
    render({ ...reply, rev: 2, now: reply.now + 500 }, { dimension: "session" });
    expect(held).toHaveBeenCalledTimes(drawn);
  });

  it("lets a last use grow older while the answer stands", () => {
    render(bySession(), { dimension: "session" });
    const last = () => bodyRows().map((row) => row.querySelector(".stats__bd-last")?.textContent);
    expect(last()).toEqual(["now", "now"]);
    act(() => vi.advanceTimersByTime(90_000));
    expect(last()).toEqual(["1m ago", "1m ago"]);
  });

  it("offers nothing to open under a session, and the pane of one a pane still holds", () => {
    render(bySession(), { dimension: "session" });
    expect(host.querySelector(".stats__bd-toggle")).toBeNull();
    const doors = [...host.querySelectorAll<HTMLButtonElement>(".stats__bd-row .stats__link")];
    expect(doors.map((button) => button.textContent)).toEqual(["Open ↗"]);
    act(() => doors[0]?.click());
    expect(reveal).toHaveBeenCalledWith({ agent: "claude", sessionId: "s1" });
  });
});
