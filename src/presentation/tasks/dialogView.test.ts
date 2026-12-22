import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { QUERY_WORDS } from "./queryView";
import { taskRowViewOf } from "./taskRowView";
import { rowInFlightOf, type RowInFlight } from "./listView";
import { IDLE, liftRow } from "./rowDrag";
import { tasksDialogView } from "./dialogView";
import { LADDER_WORDS, type TasksLadder } from "./ladderView";
import { taskByKey } from "./boardView";
import { loadFaultWords } from "./boardWords";
import { heldAt } from "./published.test-support";

/** Life 1 at 9: task-1 and task-2, both to do on team-1's board. */
const { board: b } = heldAt(1, 9);
const TEAMS = [
  { id: "team-1", name: "api" },
  { id: "team-2", name: "web" },
];
const base = {
  ladder: { kind: "board" } as TasksLadder,
  drag: IDLE,
  inFlight: null as RowInFlight | null,
  teams: TEAMS,
  teamId: "team-1" as string | null,
  composing: false,
  detailOpen: false,
  wide: false,
  nothingFound: false,
};
const view = (over: Partial<typeof base> = {}) => tasksDialogView({ ...base, ...over });

/** How our own words stand in the list's place. */
const QUIET = { titleClassName: "tasks__placeholder-title", titleRole: undefined };

describe("tasksDialogView", () => {
  it("over a board: the toolbar, the team pick, the list, nothing open", () => {
    expect(view()).toEqual({
      className: "form tasks",
      toolbar: true,
      team: { kind: "pick", options: [{ value: "team-1", label: "api" }, { value: "team-2", label: "web" }], value: "team-1" },
      newTaskDisabled: false,
      body: { kind: "stage", main: { kind: "list" } },
      panel: null,
      headInert: false,
      ghost: null,
    });
  });

  it("an empty board keeps the toolbar and says so on the stage; a wide task puts the board away", () => {
    expect(view({ ladder: { kind: "empty" } }).body).toEqual({ kind: "stage", main: { kind: "empty", ...LADDER_WORDS.empty, ...QUIET } });
    expect(view({ ladder: { kind: "empty" } }).toolbar).toBe(true);
    expect(view({ wide: true }).body).toEqual({ kind: "stage", main: null });
  });

  it("a rung with no board shows its words and no toolbar; the backend's refusal is read out and selectable", () => {
    const loading = view({ ladder: { kind: "loading" } });
    expect(loading.toolbar).toBe(false);
    // "Loading…" has no hint line: an empty hint is none.
    expect(loading.body).toMatchObject({ kind: "placeholder", title: "Loading…", hint: null, titleRole: undefined });
    const unreadable = loadFaultWords({ kind: "inconsistent", detail: "task-3 twice" });
    expect(view({ ladder: { kind: "refusal", message: unreadable } }).body).toEqual({
      kind: "placeholder",
      title: unreadable,
      hint: null,
      titleClassName: "tasks__placeholder-title kd-selectable",
      titleRole: "alert",
    });
  });

  it("the form outranks an open task for the panel; + Task needs a team", () => {
    // Under a panel the head is out of reach — no Tab stop nobody can see.
    expect(view({ detailOpen: true }).headInert).toBe(true);
    expect(view({ composing: true }).headInert).toBe(true);
    expect(view().headInert).toBe(false);
    expect(view({ composing: true, detailOpen: true }).panel).toBe("form");
    expect(view({ detailOpen: true }).panel).toBe("detail");
    expect(view({ teamId: null }).newTaskDisabled).toBe(true);
  });

  it("says no task matches when the filter lets none through", () => {
    expect(view({ nothingFound: true }).body).toEqual({ kind: "stage", main: { kind: "empty", ...QUERY_WORDS.nothing, ...QUIET } });
    expect(view({ nothingFound: true }).toolbar).toBe(true);
  });

  it("a row in flight is drawn as a ghost under its grip and dims the board; nothing in flight draws nothing", () => {
    const grip = { width: 200, offsetX: 20, offsetY: 10 };
    expect(view({ drag: IDLE })).toMatchObject({ className: "form tasks", ghost: null });
    const dragging = liftRow("task-1", 50, 50, grip, new Set(["done" as const]));
    const flying = view({ drag: dragging, inFlight: rowInFlightOf(dragging, b, "team-1", 0, new Set()) });
    expect(flying.className).toBe("form tasks tasks--dragging");
    expect(flying.ghost).toEqual({
      box: { left: 30, top: 40, width: 200 },
      row: { line: taskRowViewOf(present(taskByKey(b, "task-1"), "task-1"), b, 0), fold: null, lead: "none", leadClassName: "tasks__row-lead" },
    });
    // A ghost needs both its place and its row: the row gone mid-drag, or no drag, draws none.
    expect(view({ drag: dragging, inFlight: null }).ghost).toBeNull();
    expect(view({ drag: IDLE, inFlight: rowInFlightOf(dragging, b, "team-1", 0, new Set()) }).ghost).toBeNull();
    expect(rowInFlightOf(dragging, null, "team-1", 0, new Set())).toBeNull();
  });
});
