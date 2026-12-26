import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { NOT_NARROWED, QUERY_WORDS } from "./queryView";
import { taskRowViewOf } from "./taskRowView";
import { rowInFlightOf, type RowInFlight } from "./listView";
import type { ActRefusal, OpenCard } from "./actRefusal";
import type { SavingBanner } from "./words";
import { IDLE, liftRow } from "./rowDrag";
import { tasksDialogView } from "./dialogView";
import { oneTeam, type TeamChoice } from "./teamOnScreen";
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
  workspace: "KeepDeck" as string | null,
  backTo: null as string | null,
  teams: TEAMS,
  choice: oneTeam("team-1") as TeamChoice | null,
  composing: false,
  detail: null as OpenCard | null,
  layer: null,
  found: null,
  wide: false,
  nothingFound: null as string | null,
  refusal: null as ActRefusal | null,
  saving: null as SavingBanner | null,
};
/** The card of task-1, as much as its frame asks of it. */
const CARD: OpenCard = { id: "task-1" };
const view = (over: Partial<typeof base> = {}) => tasksDialogView({ ...base, ...over });

/** How our own words stand in the list's place. */
const QUIET = { titleClassName: "tasks__placeholder-title", titleRole: undefined, clear: null };

describe("tasksDialogView", () => {
  it("over a board: the toolbar, the team pick, the list, nothing open", () => {
    expect(view()).toEqual({
      className: "form tasks",
      toolbar: true,
      team: { kind: "pick", name: "api" },
      listLabel: "The team's tasks",
      newTaskDisabled: false,
      body: { kind: "stage", main: { kind: "list" } },
      panel: null,
      headCover: "none",
      rowsCovered: false,
      place: { words: "· KeepDeck", tip: "KeepDeck" },
      back: null,
      ghost: null,
      refusal: null,
      saving: null,
    });
  });

  it("over all teams the choice and the list are called so", () => {
    expect(view({ choice: { kind: "all" } })).toMatchObject({ team: { kind: "pick", name: "All teams" }, listLabel: "All project tasks" });
    expect(view({ teams: [], choice: oneTeam("none") })).toMatchObject({ team: { kind: "pick", name: "No team" }, listLabel: "Tasks without a team" });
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
      clear: null,
      titleClassName: "tasks__placeholder-title kd-selectable",
      titleRole: "alert",
    });
  });

  it("the form outranks an open task for the panel; + Task needs a team", () => {
    expect(view({ composing: true, detail: CARD }).panel).toBe("form");
    expect(view({ detail: CARD }).panel).toBe("detail");
    expect(view({ choice: null }).newTaskDisabled).toBe(true);
  });

  it("only what lies under a panel is out of reach: + Task and the close under the card, the whole head under a wide one and under the form", () => {
    expect(view().headCover).toBe("none");
    // What lies under a panel is no Tab stop.
    expect([view(), view({ detail: CARD }), view({ composing: true })].map((one) => one.rowsCovered)).toEqual([false, true, true]);
    // The head is laid out the same with any of them: no class says which.
    expect(view({ detail: CARD })).toMatchObject({ headCover: "trail", className: "form tasks" });
    expect(view({ detail: CARD, wide: true })).toMatchObject({ headCover: "all", className: "form tasks" });
    expect(view({ composing: true })).toMatchObject({ headCover: "all", className: "form tasks" });
    expect(view({ composing: true, detail: CARD }).headCover).toBe("all");
    // No board to show, no panel over it: a task still named covers nothing.
    expect(view({ ladder: { kind: "loading" }, detail: CARD }).headCover).toBe("none");
  });

  it("names the workspace, and the way back while there is one — over any rung", () => {
    expect(view({ backTo: "Site" }).back).toBe("Back to Site");
    expect(view({ backTo: "Site", ladder: { kind: "loading" } }).back).toBe("Back to Site");
    expect(view({ workspace: null }).place).toBeNull();
  });

  it("says no task matches when the filter lets none through", () => {
    expect(view({ nothingFound: "No task matches “zz”" }).body).toEqual({ kind: "stage", main: { kind: "empty", title: "No task matches “zz”", hint: null, ...QUIET, clear: QUERY_WORDS.clear } });
    expect(view({ nothingFound: "No task matches “zz”" }).toolbar).toBe(true);
  });

  it("a row in flight is drawn as a ghost under its grip and dims the board; nothing in flight draws nothing", () => {
    const grip = { width: 200, offsetX: 20, offsetY: 10 };
    expect(view({ drag: IDLE })).toMatchObject({ className: "form tasks", ghost: null });
    const dragging = liftRow("task-1", 50, 50, grip, { from: "todo", targets: new Set(["done"]) });
    const flying = view({ drag: dragging, inFlight: rowInFlightOf(dragging, b, TEAMS.slice(0, 1), 0, NOT_NARROWED) });
    expect(flying.className).toBe("form tasks tasks--dragging");
    expect(flying.ghost).toEqual({
      box: { left: 30, top: 40, width: 200 },
      row: { line: taskRowViewOf(present(taskByKey(b, "task-1"), "task-1"), b, 0, { query: NOT_NARROWED, lastMoves: new Map(), shown: [] }), className: "tasks__row tasks__row--ghost" },
    });
    // A ghost needs both its place and its row: the row gone mid-drag, or no drag, draws none.
    expect(view({ drag: dragging, inFlight: null }).ghost).toBeNull();
    expect(view({ drag: IDLE, inFlight: rowInFlightOf(dragging, b, TEAMS.slice(0, 1), 0, NOT_NARROWED) }).ghost).toBeNull();
    expect(rowInFlightOf(dragging, null, TEAMS.slice(0, 1), 0, NOT_NARROWED)).toBeNull();
  });

  it("says what was refused, and what is not saved, on the panel drawn — else in the head", () => {
    const refusal: ActRefusal = { act: "task", taskId: "task-1", field: "status", why: { kind: "unanswered" } };
    const saving: SavingBanner = { tone: "neutral", words: "not yet" };
    const places = (over: Partial<typeof base>) => {
      const shown = view({ refusal, saving, ...over });
      return [shown.refusal?.at, shown.saving?.at];
    };
    expect(places({})).toEqual(["head", "head"]);
    expect(places({ detail: CARD })).toEqual(["field", "panel"]);
    expect(places({ detail: { ...CARD, id: "task-2" } })).toEqual(["panel", "panel"]);
    expect(places({ composing: true, detail: CARD })).toEqual(["panel", "panel"]);
    // The card of a board that cannot be shown is not drawn.
    expect(places({ ladder: { kind: "loading" }, detail: CARD })).toEqual(["head", "head"]);
    expect(view({ saving }).saving).toEqual({ at: "head", ...saving });
  });
});
