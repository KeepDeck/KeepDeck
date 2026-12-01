import { describe, expect, it } from "vitest";
import { TASKS_OFF_WORDS } from "./boardWords";
import { notReadWords, readRefusalWords, taskRefusalWords } from "./refusalWords";

// The words a read's refusal is said in, pinned by the sentence: each code
// reaches its family's words, and a read the board refused for its rules
// says the rule's own.

describe("a read's refusal, in words", () => {
  it("says each of a read's own refusals in words the asker can act on", () => {
    expect(readRefusalWords({ kind: "unknown-task", id: "task-9" })).toBe("no such task: task-9");
    expect(readRefusalWords({ kind: "not-a-label", label: "a/b" })).toBe('"a/b" is not a label');
    expect(readRefusalWords({ kind: "unknown-field", field: "bogus" })).toBe('"bogus" is not a field a task\'s log records — status, assignee, body, …');
    expect(readRefusalWords({ kind: "mark-ahead", mark: 99, count: 11 })).toBe("rev 99 is past the board, which stands at 11 — read it again and take the rev its answer gives");
    expect(readRefusalWords({ kind: "manages-no-board" })).toContain("task.brief is for whoever runs this team's board");
  });

  it("names the power over the board, never one address that may not hold it", () => {
    // Who runs a team's board is whichever roles grant it — the head's may
    // not, another member's may — so no refusal sends the asker to `lead`.
    const words = [
      taskRefusalWords({ kind: "not-your-task", assignee: "impl-2" }),
      taskRefusalWords({ kind: "not-yours-to-assign", field: "priority" }),
      taskRefusalWords({ kind: "not-yours-to-move" }),
      taskRefusalWords({ kind: "not-yours-to-label", assignee: null }),
      taskRefusalWords({ kind: "not-yours-to-label", assignee: "impl-2" }),
      taskRefusalWords({ kind: "not-yours-to-transfer" }),
      readRefusalWords({ kind: "manages-no-board" }),
    ];
    for (const said of words) {
      expect(said).toContain("whoever runs this team's board");
      expect(said).not.toMatch(/\blead\b/);
    }
  });

  it("says a read the board's rules refused in the rule's words, and the board's and the store's in theirs", () => {
    expect(notReadWords({ kind: "read", refusal: { kind: "task", refusal: { kind: "no-team-named" } } })).toBe(
      "no team was named — a task lives on a team's board; say whose",
    );
    expect(notReadWords({ kind: "read", refusal: { kind: "task", refusal: { kind: "not-on-team" } } })).toBe(
      "that is another team's board — you read and write only your own team's",
    );
    expect(notReadWords({ kind: "board", refusal: { kind: "off" } })).toBe(TASKS_OFF_WORDS);
    expect(notReadWords({ kind: "store", refusal: { code: "diskFull" } })).toBe("the disk is full");
  });
});
