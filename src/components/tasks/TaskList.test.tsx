// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { IDLE, NO_QUERY, listViewOf } from "../../presentation/tasks";
import type { HeldBoard } from "../../presentation/tasks/boardView";
import { editedAt, heldAt } from "../../presentation/tasks/published.test-support";
import { TaskList } from "./TaskList";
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
 * task-2 "Review the brief", waiting on it — with task-2 blocked. */
const waiting = () => editedAt(1, 11, { "task-2": { head: { status: "blocked" } } });

/** The list of team-1's `tasks`, drawn. */
function drawn(
  { tasks, board }: { tasks: readonly TaskView[]; board: HeldBoard },
  handlers: Partial<Parameters<typeof TaskList>[0]> = {},
  openId: string | null = null,
) {
  const items = listViewOf(tasks, board, "team-1", 0, NO_QUERY, new Set(), openId, new Set());
  act(() =>
    root.render(
      createElement(TaskList, {
        items,
        openId: null,
        drag: IDLE,
        hover: null,
        folds: null,
        onFoldEpic: vi.fn(),
        onArm: vi.fn(),
        onHover: vi.fn(),
        onDrop: vi.fn(),
        onSelect: vi.fn(),
        onFold: vi.fn(),
        onLabel: vi.fn(),
        ...handlers,
      }),
    ),
  );
}

describe("TaskList", () => {
  it("draws a heading per status and a line per task, with its labels and what holds it", () => {
    drawn(waiting(), {}, "task-1");
    const rows = [...host.querySelectorAll<HTMLElement>(".tasks__row")];
    expect(rows.map((r) => r.querySelector(".tasks__row-title")?.textContent)).toEqual(["Review the brief", "Write the whole brief"]);
    // With no epic about them, every row leads with its gutter, empty: no fold, no guide.
    expect(rows.map((r) => r.firstElementChild?.className)).toEqual(["tasks__row-lead", "tasks__row-lead"]);
    expect(rows.some((r) => r.querySelector(".tasks__row-fold, .tasks__row-lead--guide"))).toBe(false);
    expect(rows[1].querySelector(".kd-tag")?.textContent).toBe("docs");
    expect(rows[0].querySelector(".tasks__tag--blocking")?.textContent).toBe("task-1");
    expect(rows[0].querySelector(".tasks__row-who")?.textContent).toBe("unassigned");
    expect(rows[1].querySelector(".tasks__row-open")?.getAttribute("aria-pressed")).toBe("true");
    // The pinned heading names the group of the first row in view.
    expect(host.querySelector(".tasks__list-pinned .tasks__group-label")?.textContent).toBe("Blocked");
  });

  it("emits a row's id on a click, a label to filter by, a blocker to open, and a heading's status on a fold", () => {
    const onSelect = vi.fn();
    const onFold = vi.fn();
    const onLabel = vi.fn();
    drawn(waiting(), { onSelect, onFold, onLabel });
    act(() => present(host.querySelector<HTMLButtonElement>(".tasks__row-open"), "element \".tasks__row-open\"").click());
    expect(onSelect).toHaveBeenCalledWith("task-2");
    // A label narrows the view; a blocker opens the task that holds it.
    act(() => present(host.querySelector<HTMLButtonElement>(".tasks__row .kd-tag:not(.kd-tag--outline)"), "element \".tasks__row .kd-tag:not(.kd-tag--outline)\"").click());
    expect(onLabel).toHaveBeenCalledWith("docs");
    act(() => present(host.querySelector<HTMLButtonElement>(".tasks__row .tasks__tag--blocking"), "element \".tasks__row .tasks__tag--blocking\"").click());
    expect(onSelect).toHaveBeenLastCalledWith("task-1");
    const heading = present([...host.querySelectorAll<HTMLButtonElement>(".tasks__list-item .tasks__group")].find(
      (h) => h.textContent?.startsWith("To do"),
    ), "task group containing \"To do\"");
    expect(heading.getAttribute("aria-expanded")).toBe("true");
    act(() => heading.click());
    expect(onFold).toHaveBeenCalledWith("todo");
  });

  it("takes a drop on the pinned heading as its group does, and keeps it the pointer's alone", () => {
    const onDrop = vi.fn();
    const onHover = vi.fn();
    drawn(waiting(), { onDrop, onHover });
    // At the top it lies right over the first heading, so a release there
    // reaches it, not the heading under it.
    const pinned = present(host.querySelector<HTMLButtonElement>(".tasks__list-pinned .tasks__group"), "element \".tasks__list-pinned .tasks__group\"");
    act(() => {
      pinned.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
      pinned.dispatchEvent(new PointerEvent("pointerup", { bubbles: true }));
    });
    expect(onHover).toHaveBeenCalledWith("blocked");
    expect(onDrop).toHaveBeenCalledWith("blocked");
    // The real heading is the one the keyboard and a reader reach.
    expect(pinned.getAttribute("aria-hidden")).toBe("true");
    expect(pinned.tabIndex).toBe(-1);
    expect(pinned.hasAttribute("aria-expanded")).toBe(false);
  });

  it("draws an epic's chip, progress and fold, its tasks under the guide down from it — and emits the epic's uid on a fold", () => {
    // Life 3 at 11: the epic task-6 "Ship the docs", task-1 done under it.
    const { snapshot, board } = heldAt(3, 11);
    const onFoldEpic = vi.fn();
    drawn({ tasks: snapshot.tasks, board }, { onFoldEpic });
    const rows = [...host.querySelectorAll<HTMLElement>(".tasks__row")];
    const epic = present(rows.find((row) => row.querySelector(".tasks__epic-chip")), "the epic's row");
    const step = present(rows[rows.indexOf(epic) + 1], "the row under the epic");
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
    expect(step.className).toContain("tasks__row--under-epic");
    // One gutter leads every row: the epic's holds its fold, its task's the guide (ending at the last).
    expect(step.firstElementChild?.className).toBe("tasks__row-lead tasks__row-lead--guide tasks__row-lead--end");
    expect(epic.firstElementChild?.className).toBe("tasks__row-lead tasks__row-fold tasks__row-control");
    expect(epic.querySelector(".tasks__row-lead--guide")).toBeNull();
    expect(step.querySelector(".tasks__epic-chip")).toBeNull();
    const fold = present(epic.querySelector<HTMLButtonElement>(".tasks__row-fold"), "element \".tasks__row-fold\"");
    expect(fold.getAttribute("aria-expanded")).toBe("true");
    // The fold is a control of its own, never inside the row's.
    expect(fold.closest(".tasks__row-open")).toBeNull();
    act(() => fold.click());
    expect(onFoldEpic).toHaveBeenCalledWith("uid-epic");
  });
});
