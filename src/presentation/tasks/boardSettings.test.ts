import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS } from "../../domain/settings";
import { FOLDED_BY_DEFAULT, foldedGroupsOf, groupFoldsAfterOn } from "./boardSettings";
import { publishedFacts } from "./published.test-support";

describe("a team's folded groups", () => {
  it("are its own, else the old app-wide list, else the parked and the closed work", () => {
    const setting = { list: { folded: ["todo"] } };
    expect(foldedGroupsOf(["done"], setting)).toEqual(["done"]);
    // Chosen, even to fold nothing, the choice stands.
    expect(foldedGroupsOf([], setting)).toEqual([]);
    expect(foldedGroupsOf(undefined, setting)).toEqual(["todo"]);
    expect(foldedGroupsOf(undefined, DEFAULT_SETTINGS.tasksBoard)).toEqual(["backlog", "done", "cancelled"]);
  });

  it("fold and unfold one group at a heading's toggle, in the order of the statuses the board publishes", () => {
    const { statuses } = publishedFacts();
    expect(groupFoldsAfterOn(["done"], "backlog", statuses)).toEqual(["backlog", "done"]);
    expect(groupFoldsAfterOn(["backlog", "done"], "backlog", statuses)).toEqual(["done"]);
    // From the default: the first toggle writes the whole list.
    expect(groupFoldsAfterOn(FOLDED_BY_DEFAULT, "todo", statuses)).toEqual(["backlog", "todo", "done", "cancelled"]);
    // Folded in the order given, whatever it is.
    expect(groupFoldsAfterOn(["done"], "backlog", ["done", "backlog"])).toEqual(["done", "backlog"]);
  });

  it("are written only as the board's statuses, at every toggle — a code no status is any more goes", () => {
    const { statuses } = publishedFacts();
    expect(groupFoldsAfterOn(["parked", "done"], "todo", statuses)).toEqual(["todo", "done"]);
    expect(groupFoldsAfterOn(["parked", "done"], "done", statuses)).toEqual([]);
  });
});
