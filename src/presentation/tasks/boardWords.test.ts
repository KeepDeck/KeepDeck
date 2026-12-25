import { describe, expect, it } from "vitest";
import type { BoardRefusal } from "../../ipc/generated/tasks/BoardRefusal";
import type { Condition } from "../../ipc/generated/tasks/Condition";
import type { DiskStep } from "../../ipc/generated/tasks/DiskStep";
import type { Enabling } from "../../ipc/generated/tasks/Enabling";
import type { LeftBehind } from "../../ipc/generated/tasks/LeftBehind";
import type { NotSaved } from "../../ipc/generated/tasks/NotSaved";
import type { ReadFailure } from "../../ipc/generated/tasks/ReadFailure";
import type { StoreError } from "../../ipc/generated/tasks/StoreError";
import {
  BEING_CLOSED_WORDS,
  TASKS_SHUT_WORDS,
  boardRefusalWords,
  conditionWords,
  diskStepWords,
  enablingWords,
  leftBehindWords,
  loadFaultWords,
  notSavedWords,
  readFailureWords,
  storeErrorWords,
  unreadWords,
} from "./boardWords";
import { notAppliedWords, refusalWords, type AgentReader } from "./refusalWords";

const AGENT: AgentReader = { kind: "agent", address: "impl-1", runners: ["lead"], open: ["todo"], creating: false };
import { readOnlyBanner, savingBanner, stuckBanner, unsavedBanner } from "./words";

describe("the banner over how a board stands with its store", () => {
  it("says a store that takes no write first, then a refused write and whether it is tried again", () => {
    expect(savingBanner({ kind: "saved" })).toBeNull();
    expect(savingBanner({ kind: "owed", fault: null, store: null, retrying: true })).toBeNull();
    expect(savingBanner({ kind: "owed", fault: { code: "busy" }, store: "damaged", retrying: true })).toEqual({ tone: "alarm", words: readOnlyBanner(conditionWords("damaged")) });
    expect(savingBanner({ kind: "owed", fault: { code: "busy" }, store: null, retrying: true })).toEqual({ tone: "neutral", words: unsavedBanner(notSavedWords({ code: "busy" })) });
    const invalid: NotSaved = { code: "invalid", detail: "a bad row" };
    expect(savingBanner({ kind: "owed", fault: invalid, store: null, retrying: false })).toEqual({ tone: "alarm", words: stuckBanner(notSavedWords(invalid)) });
    expect(notSavedWords(invalid)).toBe("the task database refused it as malformed (a bad row)");
  });
});

describe("a refusal the board hands over", () => {
  it("is said by its own family: the board's, or its rules'", () => {
    expect(refusalWords({ kind: "unknown-task", id: "task-9" }, AGENT)).toBe("no such task: task-9");
    expect(refusalWords({ kind: "read-only", condition: "pending" }, AGENT)).toBe(boardRefusalWords({ kind: "read-only", condition: "pending" }));
    expect(refusalWords({ kind: "self-blocker" }, AGENT)).toBe("a task cannot block itself");
    expect(refusalWords({ kind: "blank", field: "title" }, AGENT)).toBe("title must not be blank");
  });
});

describe("the words for the boards' codes", () => {
  it("say why a board cannot be read, the world's words carried through", () => {
    expect(loadFaultWords({ kind: "failed", cause: { code: "io", detail: "eio" } })).toBe("the board could not be read: the disk refused: eio");
    expect(loadFaultWords({ kind: "inconsistent", detail: "task-3 twice" })).toBe("the board does not hold together in the task database: task-3 twice");
  });

  it("say why the boards did not go on, each code in words of its own, the store's in its own", () => {
    const refusals: Enabling[] = [
      { kind: "claim", refusal: { kind: "held" } },
      { kind: "claim", refusal: { kind: "failed", step: "make-root", detail: "eacces" } },
      { kind: "claim", refusal: { kind: "failed", step: "open-lock", detail: "eacces" } },
      { kind: "claim", refusal: { kind: "failed", step: "lock", detail: "eacces" } },
      { kind: "closing" },
      { kind: "store", error: { code: "busy" } },
      { kind: "no-root" },
    ];
    expect(new Set(refusals.map(enablingWords)).size).toBe(refusals.length);
    expect(enablingWords({ kind: "claim", refusal: { kind: "held" } })).toBe("the task board is owned by another KeepDeck process");
    expect(enablingWords({ kind: "claim", refusal: { kind: "failed", step: "lock", detail: "eacces" } })).toContain("eacces");
    expect(enablingWords({ kind: "store", error: { code: "busy" } })).toBe(storeErrorWords({ code: "busy" }));
  });

  it("say why the store could not read a board, each code in words of its own", () => {
    const causes: ReadFailure[] = [
      { code: "busy" },
      { code: "disk-full" },
      { code: "io", detail: "eio" },
      { code: "unusable" },
      { code: "invalid", detail: "a bad row" },
      { code: "refused" },
      { code: "no-answer" },
    ];
    expect(new Set(causes.map(readFailureWords)).size).toBe(causes.length);
    expect(readFailureWords({ code: "invalid", detail: "a bad row" })).toBe("the task database refused it as malformed (a bad row)");
  });

  it("say what a missing database left, a restore refused, and a malformed request, in words of their own", () => {
    expect(storeErrorWords({ code: "missing", left: { kind: "backups", count: 3 } })).toBe("the task database is missing, though 3 of its backups are still there");
    const left: LeftBehind[] = [{ kind: "backups", count: 1 }, { kind: "copyBeforeStep" }, { kind: "setAside" }];
    expect(new Set(left.map(leftBehindWords)).size).toBe(left.length);
    const refused: StoreError[] = [{ code: "notReplaceable" }, { code: "noSuchBackup", at: 5 }, { code: "invalid", detail: "a bad row" }];
    expect(new Set(refused.map(storeErrorWords)).size).toBe(refused.length);
    expect(storeErrorWords({ code: "invalid", detail: "a bad row" })).toBe("the task database refused it as malformed (a bad row)");
  });

  it("say where the disk refused, each step in words of its own, the disk's words after", () => {
    const steps: DiskStep[] = ["database", "makeFolder", "readFolder", "openToRead", "copyFile", "moveAside", "placeRestored", "placeCopy", "removeBackup"];
    expect(new Set(steps.map(diskStepWords)).size).toBe(steps.length);
    expect(storeErrorWords({ code: "io", step: "moveAside", detail: "/home/tasks/tasks.db: permission denied" })).toBe(
      "the disk refused while moving the task database aside: /home/tasks/tasks.db: permission denied",
    );
  });

  it("say why the store takes no write, each condition in words of its own", () => {
    const conditions: Condition[] = ["damaged", "missing", "too-new", "pending"];
    const words = conditions.map(conditionWords);
    expect(new Set(words).size).toBe(conditions.length);
    expect(boardRefusalWords({ kind: "read-only", condition: "pending" })).toBe(
      "the board is read-only: the task database has not said yet whether it takes writes — try again in a moment",
    );
  });

  it("say every board refusal, those an agent meets today as it meets them", () => {
    const refusals: BoardRefusal[] = [
      { kind: "unknown-task", id: "task-9" },
      { kind: "unknown-team", team: "web" },
      { kind: "read-only", condition: "damaged" },
      { kind: "unreadable", fault: { kind: "failed", cause: { code: "busy" } } },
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
    expect(boardRefusalWords({ kind: "off" })).toBe(TASKS_SHUT_WORDS);
    expect(boardRefusalWords({ kind: "closing" })).toBe(BEING_CLOSED_WORDS);
    expect(boardRefusalWords({ kind: "unreadable", fault: { kind: "failed", cause: { code: "busy" } } })).toContain(loadFaultWords({ kind: "failed", cause: { code: "busy" } }));
  });

  it("say why what a board holds is not saved, each code in words of its own", () => {
    const faults: NotSaved[] = [
      { code: "busy" },
      { code: "disk-full" },
      { code: "io", detail: "eio" },
      { code: "unknown" },
      { code: "forgotten" },
      { code: "rewritten", task: "task-1", part: "log" },
      { code: "conflict" },
      { code: "off" },
      { code: "unreadable", kind: "failed", cause: { code: "unusable" } },
      { code: "read-only" },
      { code: "invalid", detail: "a bad row" },
    ];
    expect(new Set(faults.map(notSavedWords)).size).toBe(faults.length);
    expect(notSavedWords({ code: "rewritten", task: "task-1", part: "log" })).toBe("it would rewrite the log of task-1 the task database holds");
    expect(notSavedWords({ code: "unreadable", kind: "failed", cause: { code: "unusable" } })).toBe(loadFaultWords({ kind: "failed", cause: { code: "unusable" } }));
  });

  it("say why a board was not opened for the page", () => {
    expect(unreadWords({ kind: "off" })).toBe(TASKS_SHUT_WORDS);
    expect(unreadWords({ kind: "refused", refusal: { kind: "forgotten" } })).toBe(boardRefusalWords({ kind: "forgotten" }));
    expect(unreadWords({ kind: "unpublished" })).toContain("restarted");
  });

  it("say an intent not applied: its refusal, the boards not open, and whether what was never answered may be done", () => {
    expect(notAppliedWords({ kind: "refused", refusal: { kind: "blank", field: "title" } }, AGENT)).toBe(refusalWords({ kind: "blank", field: "title" }, AGENT));
    expect(notAppliedWords({ kind: "off" }, AGENT)).toBe(TASKS_SHUT_WORDS);
    expect(notAppliedWords({ kind: "not-sent" }, AGENT)).toContain("nothing was done");
    expect(notAppliedWords({ kind: "unanswered" }, AGENT)).toContain("it may have been done");
  });
});
