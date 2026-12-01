import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS, type TasksBoardSettings } from "../../domain/settings";
import { FOLDED_BY_DEFAULT, boardFolded, boardWithFoldIn } from "./boardSettings";
import { publishedFacts } from "./published.test-support";

const at = (folded: TasksBoardSettings["list"]["folded"]): TasksBoardSettings => ({ list: { folded } });

describe("the board's stored posture", () => {
  it("rests with the parked and the closed work folded until the person folds anything", () => {
    // Nothing chosen is stored: the view folds by its own default.
    expect(DEFAULT_SETTINGS.tasksBoard).toEqual({ list: {} });
    expect([...boardFolded(DEFAULT_SETTINGS.tasksBoard)]).toEqual(["backlog", "done", "cancelled"]);
    expect(FOLDED_BY_DEFAULT).toEqual(["backlog", "done", "cancelled"]);
    // Chosen, even to fold nothing, the choice stands.
    expect([...boardFolded(at([]))]).toEqual([]);
  });

  it("folds and unfolds one group at a heading's toggle, in the order of the statuses the board publishes", () => {
    const { statuses } = publishedFacts();
    expect(boardWithFoldIn(at(["done"]), "backlog", statuses).list.folded).toEqual(["backlog", "done"]);
    expect(boardWithFoldIn(at(["backlog", "done"]), "backlog", statuses).list.folded).toEqual(["done"]);
    // From the default: the first toggle writes the whole posture.
    expect(boardWithFoldIn({ list: {} }, "todo", statuses).list.folded).toEqual(["backlog", "todo", "done", "cancelled"]);
    // Folded in the order given, whatever it is.
    expect(boardWithFoldIn(at(["done"]), "backlog", ["done", "backlog"]).list.folded).toEqual(["done", "backlog"]);
  });

  it("writes only what is one of the board's statuses, at every toggle — a code no status is any more goes", () => {
    const { statuses } = publishedFacts();
    expect(boardWithFoldIn(at(["parked", "done"]), "todo", statuses).list.folded).toEqual(["todo", "done"]);
    expect(boardWithFoldIn(at(["parked", "done"]), "done", statuses).list.folded).toEqual([]);
    // Asked, a stored code no status is any more is never one a list lays out.
    expect(boardFolded(at(["parked"])).has("parked")).toBe(true);
  });
});
