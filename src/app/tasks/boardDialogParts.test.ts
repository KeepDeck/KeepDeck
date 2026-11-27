// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS, type Settings } from "../../domain/settings";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { viewsOfTeam } from "../../presentation/tasks/boardView";
import { listViewOf, rowInFlightOf } from "../../presentation/tasks/listView";
import { heldAt } from "../../presentation/tasks/published.test-support";
import { NO_QUERY } from "../../presentation/tasks/queryView";
import { initialScreen } from "../../presentation/tasks/screenState";
import { useBoardPosture, useOneCopy, useRowDrag, useRowWalk } from "./boardDialogParts";

// The board dialog's board-free parts, on their own: what the dialogs'
// suites do not reach of them.

const settingsStore = vi.hoisted(() => ({ current: null as Settings | null }));
vi.mock("../useSettings", async () => (await import("../testing")).settingsHooksOver(settingsStore));

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  settingsStore.current = DEFAULT_SETTINGS;
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
});

/** Mounts `use`, handing out what it answers each render. */
function mount<T>(use: () => T): { latest: () => T; render: () => void } {
  let latest: T | null = null;
  function Probe() {
    latest = use();
    return null;
  }
  const render = () => act(() => root.render(createElement(Probe)));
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
const pointer = (type: string, at = 0) => act(() => window.dispatchEvent(new PointerEvent(type, { clientX: at, clientY: at })));

describe("the row drag", () => {
  /** A drag over the board at 1@9, whose row may leave it on `gone`. */
  function dragging(gone = { now: false }) {
    const run = vi.fn();
    const moved = vi.fn();
    const drag = mount(() =>
      useRowDrag(
        {
          targetsOf: () => new Set<TaskStatus>(["in-progress"]),
          inFlightOf: (state) => (gone.now ? null : rowInFlightOf(state, board, "team-1", 0, new Set())),
          move: moved,
        },
        run,
      ),
    );
    return { drag, run, moved };
  }
  const grip = { width: 100, offsetX: 0, offsetY: 0 };

  it("hears the window only while a row is pressed or in flight", () => {
    const { run } = dragging();
    pointer("pointerup");
    pointer("pointercancel");
    expect(run).not.toHaveBeenCalled();
  });

  it("ends at a cancel as at a release, dropping nothing", () => {
    const { drag, moved } = dragging();
    act(() => drag.latest().arm("task-1", 0, 0, grip));
    pointer("pointermove", 40);
    expect(drag.latest().drag.kind).toBe("dragging");
    pointer("pointercancel");
    expect(drag.latest().drag.kind).toBe("idle");
    expect(moved).not.toHaveBeenCalled();
  });

  it("says whether it is dragging as the pointer goes over a group", () => {
    const { drag, run } = dragging();
    act(() => drag.latest().hover("todo"));
    expect(run).toHaveBeenLastCalledWith({ type: "hover", status: "todo", dragging: false });
    act(() => drag.latest().arm("task-1", 0, 0, grip));
    pointer("pointermove", 40);
    act(() => drag.latest().hover("in-progress"));
    expect(run).toHaveBeenLastCalledWith({ type: "hover", status: "in-progress", dragging: true });
  });

  it("is put back by Escape, the hover cleared, and only while a row is pressed", () => {
    const { drag, run } = dragging();
    expect(drag.latest().putBack()).toBe(false);
    act(() => drag.latest().arm("task-1", 0, 0, grip));
    let put = false;
    act(() => {
      put = drag.latest().putBack();
    });
    expect(put).toBe(true);
    expect(drag.latest().drag.kind).toBe("idle");
    expect(run).toHaveBeenLastCalledWith({ type: "hover", status: null, dragging: false });
    expect(drag.latest().clickAfterDrag()).toBe(true);
  });

  it("ends when its row leaves the board on screen, the hover cleared", () => {
    const gone = { now: false };
    const { drag, run } = dragging(gone);
    act(() => drag.latest().arm("task-1", 0, 0, grip));
    pointer("pointermove", 40);
    expect(drag.latest().inFlight).not.toBeNull();
    gone.now = true;
    drag.render();
    expect(drag.latest().drag.kind).toBe("idle");
    expect(run).toHaveBeenLastCalledWith({ type: "hover", status: null, dragging: false });
  });
});

describe("one copy at a time", () => {
  it("asks for no second copy while one is on its way, and says it is busy", async () => {
    let done = () => {};
    const work = vi.fn(() => new Promise<void>((resolve) => (done = resolve)));
    const copy = mount(() => useOneCopy());
    act(() => copy.latest().copy(work));
    act(() => copy.latest().copy(work));
    expect(work).toHaveBeenCalledTimes(1);
    expect(copy.latest().copying).toBe(true);
    await act(async () => done());
    expect(copy.latest().copying).toBe(false);
    act(() => copy.latest().copy(work));
    expect(work).toHaveBeenCalledTimes(2);
  });
});

describe("J and K", () => {
  it("walk the list's rows and keep the key from doing anything else", () => {
    const items = listViewOf(viewsOfTeam(board, "team-1"), board, "team-1", 0, NO_QUERY, new Set(), null, new Set());
    const run = vi.fn();
    mount(() => useRowWalk(initialScreen(null), items, null, run));
    const key = new KeyboardEvent("keydown", { key: "j", cancelable: true });
    act(() => window.dispatchEvent(key));
    expect(run).toHaveBeenCalledWith(expect.objectContaining({ type: "row", open: null }));
    expect(key.defaultPrevented).toBe(true);
  });
});

describe("the list's posture", () => {
  it("is changed from the posture stored when it changes, never from the one rendered", () => {
    const posture = mount(() => useBoardPosture({ folded: [], onChange: vi.fn() }));
    // Written meanwhile, by another surface, with no render here since.
    const stored = { ...DEFAULT_SETTINGS.tasksBoard, list: { ...DEFAULT_SETTINGS.tasksBoard.list, folded: ["todo" as const] } };
    settingsStore.current = { ...DEFAULT_SETTINGS, tasksBoard: stored };
    const seen = vi.fn(() => null);
    posture.latest().keepPosture(seen);
    expect(seen).toHaveBeenCalledWith(stored);
  });
});
