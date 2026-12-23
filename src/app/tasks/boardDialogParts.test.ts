// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { present } from "@keepdeck/plugin-api/testing";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { DEFAULT_SETTINGS, type Settings } from "../../domain/settings";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { viewsOfTeam } from "../../presentation/tasks/boardView";
import { DROP_ECHO_MS, listViewOf, rowInFlightOf } from "../../presentation/tasks/listView";
import { heldAt } from "../../presentation/tasks/published.test-support";
import { NOT_NARROWED } from "../../presentation/tasks/queryView";
import { DRAG_THRESHOLD_PX } from "../../presentation/tasks/rowDrag";
import { initialScreen } from "../../presentation/tasks/screenState";
import { createDragManager, DragManagerProvider, type DragManager } from "../../ui/dragManager";
import { inertBackground } from "../../ui/inertBackground";
import { pointerEvent } from "../../ui/dragManager.test-support";
import { useBoardPosture, useDropEcho, useRowDrag, useRowWalk } from "./boardDialogParts";
import { useOneSend } from "./useOneSend";

// The board dialog's board-free parts, on their own: what the dialogs'
// suites do not reach of them.

const settingsStore = vi.hoisted(() => ({ current: null as Settings | null }));
vi.mock("../useSettings", async () => (await import("../testing")).settingsHooksOver(settingsStore));

let host: HTMLDivElement;
let root: Root;
let drags: DragManager;

beforeEach(() => {
  settingsStore.current = DEFAULT_SETTINGS;
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  drags = createDragManager();
});
afterEach(() => {
  act(() => root.unmount());
});

/** Mounts `use` under the page's drag manager, handing out what it
 * answers each render. */
function mount<T>(use: () => T): { latest: () => T; render: () => void } {
  let latest: T | null = null;
  function Probe() {
    latest = use();
    return null;
  }
  const render = () => act(() => root.render(createElement(DragManagerProvider, { manager: drags }, createElement(Probe))));
  render();
  return {
    latest: () => {
      if (latest === null) throw new Error("not rendered");
      return latest;
    },
    render,
  };
}

const { board } = heldAt(1, 9);
/** The pointer's `type` at (`x`, `y`), on the window. */
const pointer = (type: string, x = 0, y = 0) => act(() => void window.dispatchEvent(pointerEvent(type, { clientX: x, clientY: y })));

const API = [{ id: "team-1", name: "api" }];

describe("what the list says after a drop", () => {
  /** Task-1 on the board at 1@9, its group folded or not. */
  const { status } = present(viewsOfTeam(board, "team-1").find((task) => task.head.id === "task-1"), "task-1").head;
  const itemsOf = (folded: boolean) => listViewOf(viewsOfTeam(board, "team-1"), board, API, 0, NOT_NARROWED, new Set(folded ? [status] : []), null);
  function dropped(folded: boolean) {
    vi.useFakeTimers();
    onTestFinished(() => void vi.useRealTimers());
    const on = { board, shown: API, items: itemsOf(folded) };
    const echo = mount(() => useDropEcho(on.board, on.shown, on.items));
    return { on, echo, land: (rev = board.rev) => act(() => echo.latest().landed({ id: "task-1", to: status, rev })) };
  }

  it("says it for a while, once the board has the move, and once a drop", () => {
    const { on, echo, land } = dropped(true);
    land(board.rev + 1);
    expect(echo.latest().echo).toBeNull();
    on.board = { ...board, rev: board.rev + 1 };
    echo.render();
    expect(echo.latest().echo).toEqual({ status, words: "task-1 is here" });
    act(() => void vi.advanceTimersByTime(DROP_ECHO_MS - 1));
    expect(echo.latest().echo).not.toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    expect(echo.latest().echo).toBeNull();
    on.board = { ...on.board };
    echo.render();
    expect(echo.latest().echo).toBeNull();
  });

  it("starts nothing when the group is folded by hand after a drop seen in its place", () => {
    const { on, echo, land } = dropped(false);
    land();
    on.items = itemsOf(true);
    echo.render();
    expect(echo.latest().echo).toBeNull();
  });

  it("ends at the next drop, and with the team", () => {
    const { on, echo, land } = dropped(true);
    land();
    act(() => echo.latest().forget());
    expect(echo.latest().echo).toBeNull();
    land();
    expect(echo.latest().echo).not.toBeNull();
    on.shown = [{ id: "team-2", name: "web" }];
    echo.render();
    expect(echo.latest().echo).toBeNull();
    on.shown = API;
    echo.render();
    expect(echo.latest().echo).toBeNull();
  });
});

describe("the row drag", () => {
  const HELD: TaskRefusal = { kind: "blocked-by-open", blockers: ["task-2"] };
  const MOVED = { id: "task-1", to: "in-progress", refusal: null };
  /** A drag over the board at 1@9 whose task may go to `targets` — none
   * when it is gone — and whose row may leave the board on `gone`. */
  function dragging(gone = { now: false }, targets: ReadonlySet<TaskStatus> | null = new Set<TaskStatus>(["in-progress"])) {
    const run = vi.fn();
    const dropped = vi.fn();
    const drag = mount(() =>
      useRowDrag(
        {
          movesOf: () => (targets === null ? null : { from: "todo", targets, refused: new Map<TaskStatus, TaskRefusal>([["done", HELD]]) }),
          inFlightOf: (state) => (gone.now ? null : rowInFlightOf(state, board, API, 0, NOT_NARROWED)),
          drop: dropped,
        },
        run,
      ),
    );
    return { drag, run, dropped };
  }
  const grip = { width: 100, offsetX: 0, offsetY: 0 };
  /** Task-1's row pressed at (0, 0), and carried to (40, 40). */
  const press = (drag: { latest: () => ReturnType<typeof useRowDrag> }) =>
    act(() => drag.latest().press(pointerEvent("pointerdown"), "task-1", grip));
  const carry = (drag: { latest: () => ReturnType<typeof useRowDrag> }) => {
    press(drag);
    pointer("pointermove", 40, 40);
  };

  it("is a click until the press travels its threshold, then flies to where its task may go", () => {
    const { drag, run } = dragging();
    press(drag);
    pointer("pointermove", DRAG_THRESHOLD_PX - 1, 0);
    expect(drag.latest().drag.kind).toBe("idle");
    pointer("pointermove", DRAG_THRESHOLD_PX, 0);
    expect(drag.latest().drag).toEqual({ kind: "dragging", id: "task-1", x: DRAG_THRESHOLD_PX, y: 0, grip, from: "todo", targets: new Set(["in-progress"]), refused: new Map<TaskStatus, TaskRefusal>([["done", HELD]]) });
    pointer("pointermove", 40, 50);
    expect(drag.latest().drag).toMatchObject({ kind: "dragging", x: 40, y: 50 });
    // The list named no group: none is under it.
    expect(run.mock.calls).toEqual([[{ type: "hover", status: null, dragging: true }]]);
  });

  it("drops on the group the list last named, once: a target moves its task, one that refuses it says why; its own group, or none, does nothing", () => {
    const { drag, run, dropped } = dragging();
    carry(drag);
    act(() => drag.latest().hover("in-progress"));
    pointer("pointerup", 40, 40);
    expect(dropped.mock.calls).toEqual([[MOVED]]);
    expect(drag.latest().drag.kind).toBe("idle");
    expect(run).toHaveBeenLastCalledWith({ type: "hover", status: null, dragging: false });

    for (const over of ["todo", null] as const) {
      carry(drag);
      act(() => drag.latest().hover("in-progress"));
      act(() => drag.latest().hover(over));
      pointer("pointerup", 40, 40);
      expect(drag.latest().drag.kind, String(over)).toBe("idle");
    }
    expect(dropped).toHaveBeenCalledTimes(1);
    carry(drag);
    act(() => drag.latest().hover("done"));
    pointer("pointerup", 40, 40);
    expect(dropped).toHaveBeenLastCalledWith({ id: "task-1", to: "done", refusal: HELD });
  });

  it("shows the group the pointer was over as the drag began under it, and drops on it", () => {
    const { drag, run, dropped } = dragging();
    act(() => drag.latest().hover("in-progress"));
    carry(drag);
    expect(run).toHaveBeenLastCalledWith({ type: "hover", status: "in-progress", dragging: true });
    pointer("pointerup", 40, 40);
    expect(dropped.mock.calls).toEqual([[MOVED]]);
  });

  it("finds the group under a still pointer again once the list scrolled, and drops on it", () => {
    vi.useFakeTimers();
    onTestFinished(() => void vi.useRealTimers());
    const { drag, run, dropped } = dragging();
    // A list from 0 to 400, more in it than it shows, the press on its row.
    const list = document.body.appendChild(document.createElement("div"));
    onTestFinished(() => list.remove());
    list.style.overflowY = "auto";
    list.innerHTML = '<button id="row"></button><div data-drop-group="in-progress"><i id="under"></i></div>';
    Object.defineProperties(list, { clientHeight: { value: 400 }, scrollHeight: { value: 1000 }, scrollTop: { value: 0, writable: true } });
    vi.spyOn(list, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 300, 400));
    const under = vi.spyOn(document, "elementFromPoint").mockReturnValue(list.querySelector("#under"));
    onTestFinished(() => under.mockRestore());
    list.querySelector("#row")?.addEventListener("pointerdown", (event) => {
      if (event instanceof PointerEvent) drag.latest().press(event, "task-1", grip);
    });
    act(() => void list.querySelector("#row")?.dispatchEvent(pointerEvent("pointerdown", { clientX: 50, clientY: 200 })));
    pointer("pointermove", 50, 400);
    act(() => void vi.advanceTimersByTime(100));
    expect(list.scrollTop).toBeGreaterThan(0);
    expect(run).toHaveBeenLastCalledWith({ type: "hover", status: "in-progress", dragging: true });
    pointer("pointerup", 50, 400);
    expect(dropped.mock.calls).toEqual([[MOVED]]);
  });

  it("says whether it is dragging as the pointer goes over a group", () => {
    const { drag, run } = dragging();
    act(() => drag.latest().hover("todo"));
    expect(run).toHaveBeenLastCalledWith({ type: "hover", status: "todo", dragging: false });
    carry(drag);
    act(() => drag.latest().hover("in-progress"));
    expect(run).toHaveBeenLastCalledWith({ type: "hover", status: "in-progress", dragging: true });
  });

  it("ends at whatever ends its press — dropping nothing, the hover cleared", () => {
    const enders: [string, () => void][] = [
      ["the pointer lost", () => window.dispatchEvent(pointerEvent("pointercancel"))],
      ["the window's blur", () => window.dispatchEvent(new Event("blur"))],
      ["a context menu", () => window.dispatchEvent(new MouseEvent("contextmenu"))],
      ["the window resized", () => window.dispatchEvent(new Event("resize"))],
      ["Escape", () => document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))],
      ["another press", () => drags.start(pointerEvent("pointerdown", { pointerId: 2 }), { source: "elsewhere" })?.()],
    ];
    const { drag, run, dropped } = dragging();
    for (const [what, end] of enders) {
      carry(drag);
      act(() => drag.latest().hover("in-progress"));
      act(end);
      expect(drag.latest().drag.kind, what).toBe("idle");
      expect(run, what).toHaveBeenLastCalledWith({ type: "hover", status: null, dragging: false });
      pointer("pointerup", 40, 40);
    }
    expect(dropped).not.toHaveBeenCalled();
  });

  it("keeps a drag's Escape from the dialog under it", () => {
    const { drag } = dragging();
    const heard = vi.fn();
    window.addEventListener("keydown", heard);
    onTestFinished(() => window.removeEventListener("keydown", heard));
    carry(drag);
    act(() => void document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    expect(drag.latest().drag.kind).toBe("idle");
    expect(heard).not.toHaveBeenCalled();
  });

  it("ends when its row leaves the board on screen, its press with it, the hover cleared", () => {
    const gone = { now: false };
    const { drag, run } = dragging(gone);
    carry(drag);
    expect(drag.latest().inFlight).not.toBeNull();
    gone.now = true;
    drag.render();
    expect(drag.latest().drag.kind).toBe("idle");
    expect(run).toHaveBeenLastCalledWith({ type: "hover", status: null, dragging: false });
    expect(drags.current()).toBeNull();
  });

  it("lifts nothing when its task is gone as the drag would begin, and ends its press", () => {
    const { drag, run } = dragging({ now: false }, null);
    carry(drag);
    expect(drag.latest().drag.kind).toBe("idle");
    expect(drags.current()).toBeNull();
    expect(run).not.toHaveBeenCalledWith(expect.objectContaining({ dragging: true }));
  });

  it("ends its press when the dialog goes", () => {
    const { drag } = dragging();
    carry(drag);
    expect(drags.current()).not.toBeNull();
    act(() => root.render(null));
    expect(drags.current()).toBeNull();
  });
});

describe("one send at a time", () => {
  it("sends nothing more while one is on its way, and says it is busy", async () => {
    let done = () => {};
    const work = vi.fn(() => new Promise<void>((resolve) => (done = resolve)));
    const one = mount(() => useOneSend());
    act(() => {
      // Two presses in one event: no render between them says it is busy.
      void one.latest().send(work);
      void one.latest().send(work);
    });
    act(() => void one.latest().send(work));
    expect(work).toHaveBeenCalledTimes(1);
    expect(one.latest().sending).toBe(true);
    await act(async () => done());
    expect(one.latest().sending).toBe(false);
    act(() => void one.latest().send(work));
    expect(work).toHaveBeenCalledTimes(2);
  });

  it("is free again after work that fails, thrown at once or later, and leaves the error to its caller", async () => {
    const failures: (() => Promise<unknown>)[] = [
      () => {
        throw new Error("at once");
      },
      () => Promise.reject(new Error("later")),
    ];
    const one = mount(() => useOneSend());
    for (const work of failures) {
      await act(async () => {
        await expect(one.latest().send(work)).rejects.toThrow();
      });
      expect(one.latest().sending).toBe(false);
    }
    const next = vi.fn(async () => {});
    await act(async () => one.latest().send(next));
    expect(next).toHaveBeenCalledTimes(1);
  });
});

describe("J and K", () => {
  /** The walk over team-1's rows, the dialog's surface being the test's host
   * with `html` beside the probe. */
  function walking(html = "") {
    const items = listViewOf(viewsOfTeam(board, "team-1"), board, API, 0, NOT_NARROWED, new Set(), null);
    const run = vi.fn();
    const surface = document.body.appendChild(document.createElement("div"));
    surface.innerHTML = html;
    onTestFinished(() => surface.remove());
    mount(() => useRowWalk({ current: surface }, initialScreen(null), items, null, run));
    const press = (init: KeyboardEventInit, target: EventTarget = document.body) => {
      const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
      act(() => void target.dispatchEvent(event));
      return event;
    };
    const ids = items.flatMap((item) => (item.kind === "row" ? [item.key] : []));
    return { ids, run, press, at: (selector: string) => present(surface.querySelector(selector), selector) };
  }

  it("walk the list's rows and keep the key from doing anything else, in any layout and case", () => {
    const { run, press } = walking();
    const event = press({ code: "KeyJ", key: "j" });
    expect(run).toHaveBeenCalledWith(expect.objectContaining({ type: "row", open: null, step: true }));
    expect(event.defaultPrevented).toBe(true);
    press({ code: "KeyJ", key: "о" });
    press({ code: "KeyK", key: "Л", shiftKey: true });
    press({ code: "ArrowDown", key: "ArrowDown" });
    expect(run).toHaveBeenCalledTimes(4);
  });

  it("start in a list scrolled down from what is seen under its pinned headings, in one at its top from its ends", () => {
    const { ids, run, press, at } = walking('<div class="tasks__list" tabindex="-1"><div class="tasks__list-pinned"></div><div class="tasks__work-pinned"></div></div>');
    const list = at(".tasks__list");
    const stands = (el: Element, top: number, bottom: number) => vi.spyOn(el, "getBoundingClientRect").mockReturnValue(new DOMRect(0, top, 100, bottom - top));
    // The view starts at 100; the headings cover it to 160.
    stands(list, 100, 500);
    stands(at(".tasks__list-pinned"), 100, 130);
    stands(at(".tasks__work-pinned"), 130, 160);
    ids.forEach((id, n) => {
      const item = list.appendChild(document.createElement("div"));
      item.className = "tasks__list-item";
      item.innerHTML = `<div class="tasks__row"><button class="tasks__row-open" data-item-focus="${id}"></button><button class="sign"></button></div>`;
      const row = present(item.firstElementChild, "the row");
      // The first row is under the headings: the second is the first seen.
      stands(row, 126 + n * 34, 160 + n * 34);
    });
    expect(ids).toHaveLength(2);
    const walked = (from: EventTarget = list) => {
      run.mockClear();
      press({ code: "KeyJ", key: "j" }, from);
      press({ code: "KeyK", key: "k" }, from);
      return run.mock.calls.map(([action]) => action.id);
    };
    expect(walked()).toEqual([ids[0], ids[1]]);
    list.scrollTop = 40;
    expect(walked()).toEqual([ids[1], ids[0]]);
    // From a sign of a row, or a label, the walk goes on from that row.
    list.scrollTop = 0;
    expect(walked(at(".sign"))).toEqual([ids[1], ids[0]]);
  });

  it("do nothing under a layer over the dialog", () => {
    const { run, press } = walking();
    const layer = document.body.appendChild(document.createElement("div"));
    const release = inertBackground(layer);
    press({ code: "KeyJ", key: "j" });
    press({ code: "ArrowDown", key: "ArrowDown" });
    expect(run).not.toHaveBeenCalled();
    release();
    layer.remove();
    press({ code: "KeyJ", key: "j" });
    expect(run).toHaveBeenCalledTimes(1);
  });

  it("the arrows are an open picker's, and the card's to scroll — focused there, or only pressed", () => {
    const { run, press, at } = walking(
      '<button id="picker" aria-haspopup="listbox" aria-expanded="true"></button><button id="row"></button><aside class="tasks__detail"><p>the brief</p></aside>',
    );
    const down = { code: "ArrowDown", key: "ArrowDown" };
    press(down, at("#picker"));
    press(down, at("aside p"));
    act(() => void at("aside p").dispatchEvent(pointerEvent("pointerdown")));
    press(down);
    expect(run).not.toHaveBeenCalled();
    act(() => void at("#row").dispatchEvent(pointerEvent("pointerdown")));
    press(down);
    expect(run).toHaveBeenCalledTimes(1);
  });

  it("a press counts only within the key's target: a picker's trigger in what took its focus, never a card gone", () => {
    const { run, press, at } = walking(
      '<div id="overlay"><button id="picker" aria-haspopup="listbox" aria-expanded="true"></button></div><aside class="tasks__detail"><p>the brief</p></aside>',
    );
    const down = { code: "ArrowDown", key: "ArrowDown" };
    act(() => void at("#picker").dispatchEvent(pointerEvent("pointerdown")));
    press(down, at("#overlay"));
    expect(run).not.toHaveBeenCalled();
    act(() => void at("aside p").dispatchEvent(pointerEvent("pointerdown")));
    at("aside").remove();
    press(down);
    expect(run).toHaveBeenCalledTimes(1);
  });
});

describe("the list's posture", () => {
  it("folds a team's own groups, and what the old setting holds for a team with none", () => {
    settingsStore.current = { ...DEFAULT_SETTINGS, tasksBoard: { list: { folded: ["todo"] } } };
    const folds = { by: "status" as const, onBy: vi.fn(), epics: [], onEpics: vi.fn(), groups: { "team-1": [] }, onGroups: vi.fn() };
    expect(mount(() => useBoardPosture(folds, "team-1")).latest().groups).toEqual([]);
    expect(mount(() => useBoardPosture(folds, "team-2")).latest().groups).toEqual(["todo"]);
  });
});
