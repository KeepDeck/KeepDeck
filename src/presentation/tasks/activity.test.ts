import { describe, expect, it } from "vitest";
import type { Change } from "../../ipc/generated/tasks/Change";
import type { LogChange } from "../../ipc/generated/tasks/LogChange";
import { activityLines, changeWords, foldRuns, type Entry } from "./activity";
import { momentOf } from "./moment";

const NOW = 10_000_000;
const NAMES = { artifact: (slug: string) => (slug === "kd-plan" ? "The plan" : slug) };
const TASK = { author: "lead", created: 1_000 };
const entry = (at: number, change: Change, who = "lead"): LogChange => ({ at, by: { kind: "role", address: who }, change });
const activityOf = (log: LogChange[], task = TASK) => activityLines(task, log, NAMES, (v) => BRIEFS[v - 1], "user", NOW);
/** The brief's versions the board kept: v1, v2, v3. */
const BRIEFS = ["One.", "Two.", "Three."];
/** Its lines with every run laid out. */
const linesOf = (log: LogChange[], task = TASK) => activityOf(log, task).flatMap((line) => (line.kind === "run" ? line.changes : [line]));
const renamed = (was: string): Change => ({ kind: "title", was, now: "x" });

describe("changeWords — a change as a sentence after its author", () => {
  it.each<[Change, string]>([
    [{ kind: "status", was: "in-progress", now: "review" }, "moved it to Review"],
    [{ kind: "assignee", was: null, now: "impl-1" }, "assigned it to impl-1"],
    [{ kind: "assignee", was: "impl-1", now: null }, "unassigned it"],
    [{ kind: "priority", was: "normal", now: "high" }, "set the priority to High"],
    [{ kind: "title", was: "Old", now: "New" }, "renamed it, was “Old”"],
    [{ kind: "labels", was: [], now: ["ui"] }, "added label ui"],
    [{ kind: "labels", was: ["bug"], now: [] }, "removed label bug"],
    [{ kind: "labels", was: ["bug", "a"], now: ["a", "ui", "docs"] }, "added labels ui, docs, removed label bug"],
    [{ kind: "labels", was: ["a", "b"], now: ["b", "a"] }, "reordered the labels"],
    [{ kind: "blockedBy", was: ["task-1"], now: ["task-1", "task-2"] }, "added blocker task-2"],
    [{ kind: "blockedBy", was: ["task-1", "task-2"], now: ["task-2", "task-1"] }, "reordered the blockers"],
    [{ kind: "artifacts", was: ["gone"], now: ["kd-plan"] }, "added artifact The plan, removed artifact gone"],
    [{ kind: "artifacts", was: ["a", "b"], now: ["b", "a"] }, "reordered the artifacts"],
    [{ kind: "body", versions: { was: 1, now: 2 } }, "edited the brief (v1 → v2)"],
    [{ kind: "body", versions: null }, "edited the brief (its earlier text was not kept)"],
    [{ kind: "parent", was: null, now: "task-6" }, "put it under task-6"],
    [{ kind: "parent", was: "task-6", now: null }, "took it out from under task-6"],
    [{ kind: "parent", was: "task-6", now: "task-9" }, "moved it from under task-6 to under task-9"],
    [{ kind: "copiedFrom", id: "task-1" }, "copied it from task-1"],
    [{ kind: "copiedTo", id: "task-4" }, "copied it to task-4"],
    [{ kind: "transferred", from: "api", to: "web" }, "moved it from api to web"],
    [{ kind: "unread", field: "status", was: "todo", now: "paused" }, "changed the task"],
  ])("%j", (change, words) => {
    expect(changeWords(change, NAMES)).toBe(words);
  });
});

describe("activityLines — what was done to a task", () => {
  it("distinguishes identical role addresses and keeps team changes visible between edits", () => {
    const lines = activityLines({ ...TASK, authorTeamId: "api" }, [
      { at: 2_000, by: { kind: "system" }, change: { kind: "team", was: "api", now: null } },
      { at: 2_001, by: { kind: "role", address: "lead", teamId: "web" }, change: { kind: "team", was: null, now: "web" } },
    ], NAMES, () => undefined, "user", NOW);
    expect(lines.map((line) => [line.who, line.text])).toEqual([
      ["lead · api", "created the task"],
      ["KeepDeck", "returned it from api to the project"],
      ["lead · web", "assigned it to web"],
    ]);
  });

  it("begins with who made it and when, and gives each entry one line", () => {
    const log = [entry(2_000, { kind: "assignee", was: null, now: "impl-1" }, "impl-1"), entry(2_000, { kind: "status", was: "todo", now: "in-progress" }, "impl-1")];
    // Started from the pool: two entries of one moment, two lines.
    expect(linesOf(log).map(({ who, text }) => `${who} ${text}`)).toEqual(["lead created the task", "impl-1 assigned it to impl-1", "impl-1 moved it to In progress"]);
    expect(linesOf([])).toEqual([{ kind: "change", key: "created", who: "lead", text: "created the task", at: momentOf(1_000, NOW), brief: null }]);
    expect(linesOf([], { ...TASK, author: "user" })[0].who).toBe("you");
  });

  it("names the task that put a parent in progress; when that can no longer be told, only who did it", () => {
    const raised = entry(2_000, { kind: "status", was: "todo", now: "in-progress" }, "impl-1");
    expect(linesOf([{ ...raised, raisedBy: "task-5" }, raised]).slice(1).map(({ who, text }) => `${who} ${text}`)).toEqual(["impl-1 moved it to In progress because of task-5", "impl-1 moved it to In progress"]);
  });

  it("says a copy's making once, and only when its log begins with it at that moment", () => {
    const from: Change = { kind: "copiedFrom", id: "task-5" };
    expect(linesOf([entry(1_000, from), entry(2_000, renamed("a"))]).map((line) => line.text)).toEqual(["created it as a copy of task-5", "renamed it, was “a”"]);
    expect(linesOf([entry(1_001, from)]).map((line) => line.text)).toEqual(["created the task", "copied it from task-5"]);
  });

  it("gives an edit of the brief the two texts it stands between, and nothing to open where one was not kept", () => {
    const edited = (versions: { was: number; now: number } | null) => linesOf([entry(2_000, { kind: "body", versions })])[1].brief;
    expect(edited({ was: 1, now: 2 })).toEqual({ v: 1, was: "One.", now: "Two." });
    expect(edited({ was: 2, now: 3 })).toEqual({ v: 2, was: "Two.", now: "Three." });
    expect([edited(null), edited({ was: 3, now: 4 })]).toEqual([null, null]);
  });

  it("keys each line by what it is, never its place: twins apart, and a log cut from the front keeps the rest", () => {
    const keys = (log: LogChange[]) => linesOf(log).map((line) => line.key);
    const log = [entry(2_000, renamed("a")), entry(2_000, renamed("b")), entry(3_000, renamed("c"))];
    expect(new Set(keys(log)).size).toBe(4);
    expect(keys(log.slice(2))[1]).toBe(keys(log)[3]);
  });
});

describe("foldRuns — edits of one author in a row, as one", () => {
  const SECOND = 1_000;
  /** Edits of the lead, each so many seconds after the one before. */
  const edits = (...gaps: number[]): Entry[] => {
    let at = 0;
    return [0, ...gaps].map((gap, n) => ({ key: `e${n}`, who: "lead", at: (at += gap * SECOND), alone: false }));
  };
  /** What each line of the answer is: an entry's key, or a run's `key×count`. */
  const folded = (entries: Entry[]) => foldRuns(entries).map((one) => ("entries" in one ? `${one.key}×${one.entries.length}` : one.key));
  const but = (entries: Entry[], n: number, fields: Partial<Entry>) => entries.map((entry, i) => (i === n ? { ...entry, ...fields } : entry));

  it("folds from three; one or two stay", () => {
    expect(folded([])).toEqual([]);
    expect(folded(edits())).toEqual(["e0"]);
    expect(folded(edits(1))).toEqual(["e0", "e1"]);
    expect(folded(edits(1, 1))).toEqual(["e0×3"]);
  });

  it("goes on within a minute of the edit before, however long that makes it, and over a clock that stepped back", () => {
    expect(folded(edits(59, 59))).toEqual(["e0×3"]);
    expect(folded(edits(60, 60))).toEqual(["e0×3"]);
    expect(folded(edits(60, 61))).toEqual(["e0", "e1", "e2"]);
    expect(folded(edits(...Array.from({ length: 9 }, () => 40)))).toEqual(["e0×10"]);
    expect(folded(edits(1, -500))).toEqual(["e0×3"]);
  });

  it("ends at another author's edit and at an event of its own, which stands between", () => {
    const seven = edits(1, 1, 1, 1, 1, 1);
    expect(folded(but(seven, 3, { who: "impl-1" }))).toEqual(["e0×3", "e3", "e4×3"]);
    expect(folded(but(seven, 3, { alone: true }))).toEqual(["e0×3", "e3", "e4×3"]);
    expect(folded(but(edits(1, 1), 1, { alone: true }))).toEqual(["e0", "e1", "e2"]);
  });

  it("is known by its first edit and dated by its last, and grows as the same run", () => {
    const [run] = foldRuns(edits(10, 20));
    expect(run).toMatchObject({ key: "e0", who: "lead", at: 30 * SECOND });
    expect(foldRuns(edits(10, 20, 5))[0]).toMatchObject({ key: run.key, at: 35 * SECOND });
  });

  it("holds edits of every kind; a move along the ladder, a handover and the making stand alone", () => {
    const of = (...changes: Change[]) => activityOf(changes.map((change, n) => entry(1_000 + n, change))).map((line) => line.text);
    const unread = (field: "status" | "labels"): Change => ({ kind: "unread", field, was: null, now: "x" });
    // The making is the lead's too, a moment before: it is not in the run.
    expect(of(renamed("a"), { kind: "copiedTo", id: "task-9" }, unread("labels"))).toEqual(["created the task", "made 3 changes"]);
    for (const alone of [{ kind: "status", was: "todo", now: "review" }, { kind: "transferred", from: "api", to: "web" }, unread("status")] satisfies Change[]) {
      expect(of(renamed("a"), renamed("b"), alone, renamed("c")), alone.kind).toHaveLength(5);
    }
  });
});
