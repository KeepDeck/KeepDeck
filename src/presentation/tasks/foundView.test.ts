import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Match } from "../../ipc/generated/tasks/Match";
import { elsewhere, foundByKey, placeWords, searchNotes } from "./foundView";
import { heldAt } from "./published.test-support";

const TEAMS = [
  { id: "team-1", name: "api" },
  { id: "team-2", name: "web" },
];
const hit = (id: string, over: Partial<Match> = {}): Match => ({ id, number: false, title: [], snippet: null, ...over });

describe("what a search says on the page", () => {
  // Life 2 at 14: each team has a task.
  const { board, snapshot } = heldAt(2, 14);
  const other = present(snapshot.tasks.find((task) => task.head.teamId === "team-2"), "a task of web").head.id;
  const own = present(snapshot.tasks.find((task) => task.head.teamId === "team-1"), "a task of api").head.id;

  it("names where in a task the words stand", () => {
    expect([placeWords({ kind: "brief" }), placeWords({ kind: "comment", n: 3 })]).toEqual(["in the brief", "in comment 3"]);
  });

  it("keys what was found by the task", () => {
    const one = hit(own);
    expect([...foundByKey({ hits: [one], more: false })]).toEqual([[own, one]]);
  });

  it("tells of a number that is another team's task, and of no other hit there", () => {
    const at = (hits: Match[]) => elsewhere({ hits, more: false }, board, [TEAMS[0]], TEAMS);
    expect(at([hit(other, { number: true })])).toEqual({ id: other, team: "web" });
    expect(at([hit(other)])).toBeNull();
    expect(at([hit(own, { number: true })])).toBeNull();
    // Gone from the board since the answer.
    expect(at([hit("task-999", { number: true })])).toBeNull();
  });

  it("says what the list does not show of the answer, and that there was none", () => {
    const notes = (matches: { hits: Match[]; more: boolean } | null) => searchNotes({ text: "a", matches }, board, [TEAMS[0]], TEAMS);
    expect(searchNotes(null, board, [TEAMS[0]], TEAMS)).toEqual([]);
    expect(notes({ hits: [hit(own)], more: false })).toEqual([]);
    expect(notes({ hits: [hit(other, { number: true })], more: true })).toEqual([`${other} is on team web`, "Only the best matches are shown. Type more to narrow."]);
    expect(notes(null)).toEqual(["The search was not answered, so the text narrows nothing."]);
  });
});
