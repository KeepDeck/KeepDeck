import { describe, expect, it } from "vitest";
import type { BoardRefusal } from "../../ipc/generated/tasks/BoardRefusal";
import type { Condition } from "../../ipc/generated/tasks/Condition";
import { BEING_CLOSED_WORDS, TASKS_OFF_WORDS, boardRefusalWords, conditionWords, loadFaultWords, unreadWords } from "./boardWords";

describe("the words for the boards' codes", () => {
  it("say why a board cannot be read, the world's words carried through", () => {
    expect(loadFaultWords({ kind: "failed", detail: "file is not a database" })).toBe("the board could not be read: file is not a database");
    expect(loadFaultWords({ kind: "inconsistent", detail: "task-3 twice" })).toBe("the board does not hold together in the task database: task-3 twice");
    expect(loadFaultWords({ kind: "move-failed" })).toBe("the boards could not move into the task database, so no board is read until a move goes through");
  });

  it("say why the store takes no write, each condition in words of its own", () => {
    const conditions: Condition[] = ["damaged", "missing", "too-new", "pending", "failed"];
    const words = conditions.map(conditionWords);
    expect(new Set(words).size).toBe(conditions.length);
    expect(boardRefusalWords({ kind: "read-only", condition: "pending" })).toBe("the board is read-only: the boards are still moving into the task database");
  });

  it("say every board refusal, those an agent meets today as it meets them", () => {
    const refusals: BoardRefusal[] = [
      { kind: "unknown-task", id: "task-9" },
      { kind: "unknown-team", team: "web" },
      { kind: "read-only", condition: "damaged" },
      { kind: "unreadable", fault: { kind: "move-failed" } },
      { kind: "loading" },
      { kind: "off" },
      { kind: "closing" },
      { kind: "forgotten" },
      { kind: "closed" },
    ];
    expect(new Set(refusals.map(boardRefusalWords)).size).toBe(refusals.length);
    expect(boardRefusalWords({ kind: "unknown-task", id: "task-9" })).toBe("no such task: task-9");
    expect(boardRefusalWords({ kind: "unknown-team", team: "web" })).toBe('no team "web" in this workspace to hand it to');
    expect(boardRefusalWords({ kind: "loading" })).toBe("the board is still loading — ask again");
    expect(boardRefusalWords({ kind: "off" })).toBe(TASKS_OFF_WORDS);
    expect(boardRefusalWords({ kind: "closing" })).toBe(BEING_CLOSED_WORDS);
    expect(boardRefusalWords({ kind: "unreadable", fault: { kind: "move-failed" } })).toBe(loadFaultWords({ kind: "move-failed" }));
  });

  it("say why a board was not opened for the page", () => {
    expect(unreadWords({ kind: "off" })).toBe(TASKS_OFF_WORDS);
    expect(unreadWords({ kind: "refused", refusal: { kind: "forgotten" } })).toBe(boardRefusalWords({ kind: "forgotten" }));
    expect(unreadWords({ kind: "unpublished" })).toContain("turned off and on");
  });
});
