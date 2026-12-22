import { describe, expect, it } from "vitest";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { TASK_STATUSES } from "../../ipc/generated/tasks/ladder";
import { publishedFacts } from "./published.test-support";
import {
  BOARD_ORDER,
  LINKS_NAMED,
  blockerLinkWords,
  openWorkWords,
  measureCount,
  readOnlyBanner,
  restoreView,
  unsavedBanner,
  priorityMark,
  priorityOptions,
  shownName,
  statusTone,
} from "./words";
import { present } from "@keepdeck/plugin-api/testing";

describe("words", () => {
  it("reads the board blocked first, then down the ladder, every status once", () => {
    expect(BOARD_ORDER).toEqual(["blocked", "backlog", "todo", "in-progress", "review", "done", "cancelled"]);
    expect(BOARD_ORDER).toEqual(["blocked", ...TASK_STATUSES.filter((status) => status !== "blocked")]);
  });

  it("marks only the ends of the priority scale, and maps statuses onto the four hues", () => {
    expect([priorityMark("high"), priorityMark("normal"), priorityMark("low")].map((mark) => mark?.label)).toEqual(["High priority", undefined, "Low priority"]);
    const statuses: TaskStatus[] = ["in-progress", "review", "blocked", "done", "todo", "cancelled"];
    expect(statuses.map((s) => statusTone(s))).toEqual([
      "working",
      "waiting",
      "failed",
      "done",
      "none",
      "none",
    ]);
  });
});

describe("the words over what the board publishes", () => {
  it("count a field as the board measured it, marked past its cap", () => {
    expect(measureCount({ kept: 15, cap: 120 })).toEqual({ text: "15/120", className: "tasks__count" });
    expect(measureCount({ kept: 120, cap: 120 })).toEqual({ text: "120/120", className: "tasks__count" });
    expect(measureCount({ kept: 121, cap: 120 })).toEqual({ text: "121/120", className: "tasks__count tasks__count--over" });
  });

  it("name the board's person `you`, and anyone else as they are", () => {
    const { person } = publishedFacts();
    expect(shownName(person, person)).toBe("you");
    expect(shownName("impl-1", person)).toBe("impl-1");
  });

  it("offer the priorities the board has, in its order", () => {
    const { priorities } = publishedFacts();
    expect(priorityOptions(priorities)).toEqual([
      { value: "high", label: "High" },
      { value: "normal", label: "Normal" },
      { value: "low", label: "Low" },
    ]);
  });
});

describe("openWorkWords — an epic's open work in a phrase", () => {
  const asCoded = (status: string) => status;

  it("names each where it stands, and counts what is past the first five", () => {
    expect(openWorkWords([{ id: "task-3", status: "todo" }, { id: "task-5", status: "in-progress" }], asCoded)).toBe("task-3 (todo), task-5 (in-progress)");
    const seven = Array.from({ length: 7 }, (_, i) => ({ id: `task-${i + 1}`, status: "review" as const }));
    expect(openWorkWords(seven, asCoded)).toBe("task-1 (review), task-2 (review), task-3 (review), task-4 (review), task-5 (review) and 2 more");
    expect(openWorkWords(seven.slice(0, 5), asCoded)).not.toContain("more");
    expect(openWorkWords(seven.slice(0, 6), asCoded)).toMatch(/ and 1 more$/);
  });
});

/** A link with `other`, of the task itself or of the epic's `member`. */
const tie = (other: string, member: string | null = null) => ({ member, other });

describe("blockerLinkWords — the links that keep a task on its team", () => {
  it("names what it waits on, then what waits on it", () => {
    expect(blockerLinkWords({ blockers: [tie("task-2")], dependants: [tie("task-3"), tie("task-4")] })).toEqual([
      "it waits on task-2",
      "task-3 waits on it",
      "task-4 waits on it",
    ]);
  });

  it("names which of an epic's own tasks is tied, and counts the links past the first few", () => {
    expect(blockerLinkWords({ blockers: [tie("task-7", "task-14")], dependants: [tie("task-8", "task-15")] })).toEqual([
      "task-14 of this epic waits on task-7",
      "task-8 waits on task-15 of this epic",
    ]);
    const many = blockerLinkWords({ blockers: Array.from({ length: LINKS_NAMED + 2 }, (_, at) => tie(`task-${at}`)), dependants: [] });
    expect([many.length, many[LINKS_NAMED]]).toEqual([LINKS_NAMED + 1, "and 2 more"]);
  });
});

describe("restoreView — the way out of an unusable database", () => {
  const HOUR = 3_600_000;
  it("offers the newest verified backup, says how old it is and what a restore loses", () => {
    const view = present(restoreView({ kind: "damaged", backups: [10 * HOUR, 9 * HOUR] }, 12 * HOUR), "the restore view");
    expect(view.choice).toEqual({ kind: "backup", at: 10 * HOUR });
    expect(view.label).toBe("Restore the backup from 2h ago");
    expect(view.message).toContain("set aside, not deleted");
    expect(view.message).toContain("every board open in this session is written over it");
  });

  it("says a missing database is missing — nothing of it is set aside", () => {
    const view = present(restoreView({ kind: "missing", backups: [10 * HOUR] }, 12 * HOUR), "the restore view");
    expect(view.choice).toEqual({ kind: "backup", at: 10 * HOUR });
    expect(view.message).toMatch(/^The task database is missing\./);
    expect(view.message).not.toContain("set aside");
  });

  it("with no backup to restore, offers a new database — never with a backup there", () => {
    const view = present(restoreView({ kind: "damaged", backups: [] }, 0), "the restore view");
    expect(view.choice).toEqual({ kind: "empty" });
    expect(view.label).toBe("Start a new task database");
    expect(view.confirm).toBe("Start new");
    expect(view.message).toContain("Every board open in this session is written into it");
    expect(view.message).not.toContain("files");
    expect(view.message).toContain("any other board is not in it");
    expect(present(restoreView({ kind: "missing", backups: [] }, 0), "the restore view").message).toMatch(/^The task database is missing\. There is no backup/);
  });

  it("offers nothing when the database is usable", () => {
    expect(restoreView(null, 0)).toBeNull();
  });
});

describe("the board's banners — a disk lagging, a board that cannot be written", () => {
  it("speaks of the person's changes kept and retried, or of a board nothing can change, with the reason", () => {
    expect(unsavedBanner("disk full")).toBe("Changes not saved yet — disk full. The board keeps them and retries on its own.");
    expect(readOnlyBanner("the task database is damaged: page 3")).toBe(
      "The board is read-only — the task database is damaged: page 3. Nothing can be changed until this is resolved.",
    );
  });
});
