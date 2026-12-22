// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { IDLE, NOT_NARROWED, agentAmong, listViewOf } from "../../presentation/tasks";
import type { HeldBoard } from "../../presentation/tasks/boardView";
import { heldAt, teamAt } from "../../presentation/tasks/published.test-support";
import { taskRowViewOf } from "../../presentation/tasks/taskRowView";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { TaskList, TaskRowLine } from "./TaskList";
import { present } from "@keepdeck/plugin-api/testing";
import { instanceOf } from "../../testing/values.test-support";

let host: HTMLElement;
let root: Root;
let restore: () => void;
beforeEach(() => {
  installResizeObserver();
  restore = pinListViewport("tasks__list", 400, 600, 34);
  document.body.innerHTML = "";
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  restore();
});

/** Life 1 at 11 — task-1 "Write the whole brief", labelled docs, and
 * task-2 "Review the brief", waiting on it, both to do. */
const waiting = () => teamAt(1, 11);

/** A team with nobody on it. */
const agentAt = (role: string) => agentAmong([], role);

/** The list of team-1's `tasks`, drawn. */
function drawn(
  { tasks, board }: { tasks: readonly TaskView[]; board: HeldBoard },
  handlers: Partial<Parameters<typeof TaskList>[0]> = {},
  openId: string | null = null,
  teams: Parameters<typeof listViewOf>[2] = [{ id: "team-1", name: "api" }],
) {
  const items = listViewOf(tasks, board, teams, 0, NOT_NARROWED, new Set(), openId);
  act(() =>
    root.render(
      createElement(TaskList, {
        label: "The team's tasks",
        items,
        openId: null,
        stays: false,
        returnTo: null,
        onPlace: vi.fn(),
        drag: IDLE,
        hover: null,
        echo: null,
        folds: null,
        onPress: vi.fn(),
        onHover: vi.fn(),
        onSelect: vi.fn(),
        onOpen: vi.fn(),
        onFold: vi.fn(),
        onLabel: vi.fn(),
        covered: false,
        focusRow: null,
        onRowFocused: vi.fn(),
        agentAt,
        ...handlers,
      }),
    ),
  );
}

/** A list narrowed to nothing, no work moved under its epics. */
const PLAIN = { query: NOT_NARROWED, lastMoves: new Map(), shown: [] };

describe("TaskList", () => {
  it("draws a heading per status and a line per task, with its labels and what holds it", () => {
    drawn(waiting(), {}, "task-1");
    const rows = [...host.querySelectorAll<HTMLElement>(".tasks__row")];
    expect(rows.map((r) => r.querySelector(".tasks__row-title")?.textContent)).toEqual(["Write the whole brief", "Review the brief"]);
    // With no parents about, nothing heads a piece of work.
    expect(host.querySelector(".tasks__work")).toBeNull();
    expect(rows[0].querySelector(".kd-tag")?.textContent).toBe("docs");
    expect(rows[1].querySelector(".tasks__tag--blocking")?.textContent).toBe("waits on task-1");
    expect(rows[1].querySelector(".tasks__row-who")?.textContent).toBe("–");
    expect(rows[1].querySelector(".tasks__row-who")?.getAttribute("aria-label")).toBe("unassigned");
    expect(rows[0].querySelector(".tasks__row-open")?.getAttribute("aria-pressed")).toBe("true");
    // The pinned heading names the group of the first row in view.
    expect(host.querySelector(".tasks__list-pinned .tasks__group-label")?.textContent).toBe("Blocked");
  });

  it("names a row's team where the list has several, the name whole", () => {
    const { board } = heldAt(4, 27);
    const teams = [{ id: "team-1", name: "api" }, { id: "team-2", name: "kimi-parity-extra-usage-and-booster-wallet" }];
    const tasks = Object.values(board.tasks).filter((task) => ["task-1", "task-6"].includes(task.head.id));
    const drawnBy = (shown: typeof teams) => drawn({ tasks: tasks.filter((task) => shown.some((team) => team.id === task.head.teamId)), board }, {}, null, shown);
    drawnBy(teams);
    const names = [...host.querySelectorAll<HTMLElement>(".tasks__row-team")];
    expect(new Set(names.map((name) => name.textContent))).toEqual(new Set(teams.map((team) => team.name)));
    drawnBy(teams.slice(0, 1));
    expect(host.querySelector(".tasks__row-team")).toBeNull();
  });

  it("emits a row's id on a click, a label to filter by, and a heading's status on a fold", () => {
    const onSelect = vi.fn();
    const onFold = vi.fn();
    const onLabel = vi.fn();
    drawn(waiting(), { onSelect, onFold, onLabel });
    act(() => present(host.querySelectorAll<HTMLButtonElement>(".tasks__row-open")[1], "the second row's control").click());
    expect(onSelect).toHaveBeenCalledWith("task-2");
    // A label narrows the view.
    act(() => present(host.querySelector<HTMLButtonElement>(".tasks__row .kd-tag:not(.kd-tag--outline)"), "element \".tasks__row .kd-tag:not(.kd-tag--outline)\"").click());
    expect(onLabel).toHaveBeenCalledWith("docs");
    const heading = present([...host.querySelectorAll<HTMLButtonElement>(".tasks__list-item .tasks__group")].find(
      (h) => h.textContent?.startsWith("To do"),
    ), "task group containing \"To do\"");
    expect(heading.getAttribute("aria-expanded")).toBe("true");
    act(() => heading.click());
    expect(onFold).toHaveBeenCalledWith("todo");
  });

  it("a sign that folds many blockers opens its row's own task on them, and lists every one in its box, each opened by its own press; the label says its whole word in its tip", () => {
    const { tasks, board } = waiting();
    // task-2 as if both tasks of the board held it.
    const held = tasks.map((task) => (task.head.id === "task-2" ? { ...task, facts: { ...task.facts, blockedBy: ["task-1", "task-2"] } } : task));
    const onOpen = vi.fn();
    drawn({ tasks: held, board }, { onOpen });
    const sign = present(host.querySelector<HTMLButtonElement>(".tasks__row .tasks__tag--blocking"), "the blockers' sign");
    expect(host.querySelectorAll(".tasks__row .tasks__tag--blocking")).toHaveLength(1);
    expect(sign.textContent).toBe("waits on task-1 +1");
    expect(sign.getAttribute("aria-label")).toBe("Waits on: task-1 · to do, task-2 · to do");
    act(() => sign.click());
    expect(onOpen).toHaveBeenLastCalledWith("task-2", { kind: "waits", closed: false });
    vi.useFakeTimers();
    try {
      act(() => void present(sign.closest(".kd-tip__anchor"), "the tip's anchor").dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
      act(() => void vi.runAllTimers());
    } finally {
      vi.useRealTimers();
    }
    const box = present(document.querySelector('.kd-tip [role="group"]'), "the blockers' box");
    expect(document.getElementById(box.getAttribute("aria-labelledby") ?? "")?.textContent).toBe("Waits on");
    const rows = [...box.querySelectorAll("button")];
    expect(rows.map((row) => [row.querySelector(".tasks__row-title")?.textContent, row.tabIndex])).toEqual([["Write the whole brief", -1], ["Review the brief", -1]]);
    act(() => rows[1].click());
    expect(onOpen).toHaveBeenLastCalledWith("task-2");
    expect(document.querySelector(".kd-tip")).toBeNull();
    expect(host.querySelector(".tasks__row-label")?.getAttribute("title")).toBe("docs");
  });

  it("the row in flight says what the row does: its labels, cut with an ellipsis, and its signs' words", () => {
    const { tasks, board } = waiting();
    const held = present(tasks.find((task) => task.head.id === "task-2"), "task-2");
    const line = taskRowViewOf({ ...held, head: { ...held.head, labels: ["docs"] } }, board, 100_000, PLAIN);
    act(() => root.render(createElement(TaskRowLine, { line, agentAt })));
    expect(host.querySelector(".tasks__tag--blocking")?.textContent).toBe("waits on task-1");
    expect(host.querySelector(".tasks__row-label .kd-one-line")?.textContent).toBe("docs");
    expect(host.querySelector("button")).toBeNull();
    // On the list's own row alike, where they are controls.
    drawn(waiting());
    expect(host.querySelector("button.tasks__row-label .kd-one-line")?.textContent).toBe("docs");
    expect(host.querySelector("button.tasks__row-label")?.getAttribute("aria-label")).toBe("Filter by label docs");
  });

  it("says what a row's age means in its tip, and in its name to a screen reader", () => {
    const { tasks, board } = waiting();
    const line = { ...taskRowViewOf(tasks[0], board, 0, PLAIN), age: { text: "2h", lines: ["To do for 2h", "moved by lead, Dec 4, 16:12"], said: "To do for 2h; moved by lead, Dec 4, 16:12" } };
    vi.useFakeTimers();
    onTestFinished(() => void vi.useRealTimers());
    act(() => root.render(createElement(TaskRowLine, { line, agentAt })));
    const age = present(host.querySelector(".tasks__row-age"), "the row's age");
    expect([age.textContent, age.firstElementChild?.getAttribute("aria-label"), age.querySelector("[title]")]).toEqual(["2h", "To do for 2h; moved by lead, Dec 4, 16:12", null]);
    act(() => void age.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    act(() => void vi.advanceTimersByTime(BAR_TIP_DELAY_MS));
    expect([...document.querySelectorAll(".kd-tip .kd-tip__line")].map((line) => line.textContent)).toEqual(["To do for 2h", "moved by lead, Dec 4, 16:12"]);
  });

  it("folds the labels past the first behind their count, a menu that filters by each — and only a picture on the row in flight", () => {
    const { tasks, board } = waiting();
    const many = tasks.map((task) => (task.head.id === "task-2" ? { ...task, head: { ...task.head, labels: ["docs", "ui", "bug"] } } : task));
    const onLabel = vi.fn();
    drawn({ tasks: many, board }, { onLabel });
    const more = present(host.querySelector<HTMLButtonElement>(".tasks__row-more button"), "the labels' count");
    expect([more.textContent, more.getAttribute("aria-label")]).toEqual(["+2", "2 more labels: ui, bug"]);
    act(() => more.click());
    const items = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')];
    expect(items.map((item) => item.textContent)).toEqual(["ui", "bug"]);
    act(() => items[1].click());
    expect(onLabel).toHaveBeenCalledExactlyOnceWith("bug");
    const line = taskRowViewOf(present(many.find((task) => task.head.id === "task-2"), "task-2"), board, 100_000, PLAIN);
    act(() => root.render(createElement(TaskRowLine, { line, agentAt })));
    expect(host.querySelector(".tasks__row-more")?.textContent).toBe("+2");
    expect(host.querySelector("button")).toBeNull();
  });

  it("marks what a narrow row leaves out as the view says", () => {
    const { tasks, board } = waiting();
    const view = taskRowViewOf(present(tasks.find((task) => task.head.id === "task-2"), "task-2"), board, 100_000, PLAIN);
    const epic = { chip: "EPIC", count: "0/1", parts: [], label: "0 of 1 tasks done", summary: "0 of 1 done", composition: null };
    const line = { ...view, epic, barClassName: "the-bar", blockerSigns: view.blockerSigns.map((sign) => ({ ...sign, wordsClassName: "the-words" })) };
    act(() => root.render(createElement(TaskRowLine, { line, agentAt })));
    expect(host.querySelector(".tasks__epic-progress .the-bar")).not.toBeNull();
    expect(host.querySelector(".tasks__tag--blocking .the-words")?.textContent).toBe("waits on task-1");
  });

  it("names its group to a drop from the pinned heading as the group does, and keeps it the pointer's alone", () => {
    const onHover = vi.fn();
    drawn(waiting(), { onHover });
    // At the top it lies right over the first heading, so the pointer there
    // is over it, not over the heading under it — and a release drops on
    // the group it names.
    const pinned = present(host.querySelector<HTMLButtonElement>(".tasks__list-pinned .tasks__group"), "element \".tasks__list-pinned .tasks__group\"");
    act(() => void pinned.dispatchEvent(new PointerEvent("pointerover", { bubbles: true })));
    expect(onHover).toHaveBeenCalledWith("blocked");
    // Every row and heading names its group, for a list scrolled under a still pointer.
    expect(pinned.closest<HTMLElement>("[data-drop-group]")?.dataset.dropGroup).toBe("blocked");
    expect([...host.querySelectorAll<HTMLElement>(".tasks__list-item > *")].every((at) => at.dataset.dropGroup)).toBe(true);
    // The real heading is the one the keyboard and a reader reach.
    expect(pinned.getAttribute("aria-hidden")).toBe("true");
    expect(pinned.tabIndex).toBe(-1);
    expect(pinned.hasAttribute("aria-expanded")).toBe(false);
  });

  it("draws an epic's chip and progress on its row, and heads its tasks by its title and count: a press opens it", () => {
    // Life 3 at 11: the epic task-6 "Ship the docs", task-1 done under it.
    const { snapshot, board } = heldAt(3, 11);
    const onOpen = vi.fn();
    const onHover = vi.fn();
    drawn({ tasks: snapshot.tasks, board }, { onOpen, onHover });
    const rows = [...host.querySelectorAll<HTMLElement>(".tasks__row")];
    const epic = present(rows.find((row) => row.querySelector(".tasks__epic-chip")), "the epic's row");
    expect(epic.querySelector(".tasks__epic-chip")?.textContent).toBe("EPIC");
    expect(epic.querySelector(".tasks__epic-progress")?.textContent).toBe("1/1");
    // Bar and count are one image, named once with the breakdown; the bar inside is a picture only.
    const progress = present(epic.querySelector<HTMLElement>(".tasks__epic-progress"), "element \".tasks__epic-progress\"");
    expect([progress.getAttribute("role"), progress.getAttribute("aria-label")]).toEqual(["img", "1 of 1 tasks done"]);
    expect(progress.querySelectorAll("[aria-label]")).toHaveLength(0);
    const bar = present(progress.querySelector<HTMLElement>(".status-bar"), "element \".status-bar\"");
    expect(bar.className).toBe("status-bar tasks__epic-bar");
    expect(bar.getAttribute("aria-hidden")).toBe("true");
    expect([...bar.children].map((part) => [part.className, (instanceOf(part, HTMLElement, "part")).style.flexBasis])).toEqual([["status-bar__part status-bar__part--done", "100%"]]);
    const work = present(host.querySelector<HTMLElement>("li > h4 > button.tasks__work"), "the work's heading");
    expect([...work.children].map((part) => part.textContent)).toEqual(["Ship the docs", "1/1"]);
    expect(work.closest("li")?.nextElementSibling?.querySelector(".tasks__row-id")?.textContent).toBe("task-1");
    expect(work.closest("li")?.nextElementSibling?.querySelector(".tasks__epic-chip")).toBeNull();
    act(() => work.click());
    expect(onOpen.mock.calls).toEqual([["task-6"]]);
    // A drop on it lands in the group it is in.
    act(() => void work.dispatchEvent(new PointerEvent("pointerover", { bubbles: true })));
    expect(onHover).toHaveBeenCalledWith("done");
    expect(work.closest<HTMLElement>("[data-drop-group]")?.dataset.dropGroup).toBe("done");
  });

  it("names the team of a work in its heading, where the list has several", () => {
    // Life 3 at 4: task-1 to do, under the epic task-6.
    const teams = [{ id: "team-1", name: "api" }, { id: "team-2", name: "web" }];
    const named = () => [...host.querySelectorAll(".tasks__list-item button.tasks__work")].map((work) => work.querySelector(".tasks__work-team")?.textContent);
    drawn(teamAt(3, 4), {}, null, teams);
    expect(named()).toEqual(["api"]);
    drawn(teamAt(3, 4));
    expect(named()).toEqual([undefined]);
  });

  it("pins the heading of the work being read under its group's, for the pointer alone", async () => {
    // Life 3 at 4: task-1 to do, under the epic task-6.
    const onOpen = vi.fn();
    drawn(teamAt(3, 4), { onOpen });
    const pinned = () => host.querySelector<HTMLButtonElement>(".tasks__work-pinned .tasks__work");
    expect(pinned()).toBeNull();
    const at = [...host.querySelectorAll<HTMLElement>(".tasks__list-item")].findIndex((item) => item.textContent?.includes("task-1")) * 34;
    const list = present(host.querySelector<HTMLElement>(".tasks__list"), "the list");
    const scrollTo = (top: number) =>
      act(async () => {
        list.scrollTop = top;
        list.dispatchEvent(new Event("scroll"));
      });
    await scrollTo(at - 30);
    const heading = present(pinned(), "the pinned heading");
    expect(heading.firstElementChild?.textContent).toBe("Ship the docs");
    expect([heading.getAttribute("aria-hidden"), heading.tabIndex, heading.closest<HTMLElement>("[data-drop-group]")?.dataset.dropGroup]).toEqual(["true", -1, "todo"]);
    act(() => heading.click());
    expect(onOpen.mock.calls).toEqual([["task-6"]]);
    // The next piece's heading, a row on, pushes it out from under the group's.
    const layer = present(host.querySelector<HTMLElement>(".tasks__work-pinned"), "its layer");
    Object.defineProperty(layer, "offsetHeight", { configurable: true, value: 30 });
    await scrollTo(at + 34 - 30 - 20);
    expect([pinned()?.firstElementChild?.textContent, layer.style.transform]).toEqual(["Ship the docs", "translateY(-10px)"]);
  });

  it("is a list for a reader, its groups headings around their folds; under a panel only what stays in sight is a Tab stop", () => {
    drawn(waiting());
    const list = present(host.querySelector("ul"), "the list");
    expect([list.getAttribute("role"), list.getAttribute("aria-label")]).toEqual(["list", "The team's tasks"]);
    expect([...list.querySelectorAll("li > h3 > button")].map((heading) => heading.className.split(" ")[0])).toEqual(Array(7).fill("tasks__group"));
    const stops = () => [...list.querySelectorAll<HTMLElement>(".tasks__row button")].filter((button) => button.tabIndex >= 0).map((button) => button.className.split(" ")[0]);
    expect(new Set(stops()).size).toBeGreaterThan(1);
    drawn(waiting(), { covered: true });
    expect(new Set(stops())).toEqual(new Set(["tasks__row-open"]));
  });
});
