import { describe, expect, it } from "vitest";
import { LAST_LIFE, heldAt } from "./published.test-support";
import { taskRefOf } from "./taskRef";
import { statusMark } from "./taskRowView";

const TEAMS = [
  { id: "team-1", name: "api" },
  { id: "team-2", name: "web" },
];
const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
const open = { id: "task-1", teamId: "team-1" };
const refOf = (key: string) => taskRefOf(key, open, board, TEAMS);

describe("taskRefOf — a key in a text of the open card", () => {
  it("is a door to a task of the board, with where it stands and with whom", () => {
    const ref = refOf("task-4");
    expect(ref).toMatchObject({ id: "task-4", ring: statusMark("blocked"), facts: "Blocked · impl-1" });
    expect(ref?.label).toBe(`task-4 · Blocked · impl-1 · ${ref?.title}`);
  });

  it("names the team of another team's task", () => {
    expect(refOf("task-6")?.facts).toMatch(/ · web$/);
    // A team the deck no longer has is named by its id.
    expect(taskRefOf("task-6", open, board, [])?.facts).toMatch(/ · team-2$/);
  });

  it("is plain text for a key the board does not hold, and for the open task's own", () => {
    expect(refOf("task-999")).toBeNull();
    expect(refOf("task-1")).toBeNull();
  });
});
