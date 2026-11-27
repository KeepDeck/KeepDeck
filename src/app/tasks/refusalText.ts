import type { StoreError } from "../../ipc/generated/tasks/StoreError";
import type { MigrationOutcome } from "./migration";
import type { Workspace } from "../../domain/deck";
import type { DecodeFault, NotCarried } from "../../domain/tasks";
import { TASKS_OFF_WORDS, boardRefusalWords } from "../../presentation/tasks/boardWords";
import { taskRefusalWords } from "../../presentation/tasks/refusalWords";
import type { TaskProblem, UnsavedBoard } from "./tasksService";

/** Why an Off was refused: the boards the store would have closed over
 * unsaved, by the workspace's name where it has one. */
export function unsavedBoardsText(unsaved: readonly UnsavedBoard[], workspaces: readonly Workspace[]): string {
  return unsaved
    .map((board) => {
      const name = workspaces.find((workspace) => workspace.id === board.workspaceId)?.name ?? board.workspaceId;
      return `${name}'s board — ${board.error}`;
    })
    .join("; ");
}

/** Why a board file was refused, for the log and the dialog — the codec
 * names the fault, this names it in words. */
export function decodeFaultText(fault: DecodeFault, source = "board.json"): string {
  switch (fault.kind) {
    case "not-json":
      return `${source} is not JSON: ${fault.detail}`;
    case "not-object":
      return `${source} is not an object`;
    case "tasks-not-array":
      return `${source}: tasks must be an array`;
    case "bad-counter":
      return `${source}: nextId must be a safe integer of at least ${fault.atLeast}, above every task id`;
    case "bad-task":
      return `${source}: tasks[${fault.index}]${fault.id ? ` (${fault.id})` : ""}: ${fault.field} does not fit`;
    case "duplicate-id":
      return `${source}: duplicate task id ${fault.id}`;
    case "duplicate-uid":
      return `${source}: ${fault.id} has the uid of another task`;
    case "relations-not-array":
      return `${source}: relations must be an array`;
    case "bad-relation": {
      const end = (key: string | null) => key ?? "a task not on this board";
      return `${source}: relations[${fault.index}] (${end(fault.from)} → ${end(fault.to)}): ${fault.field} does not fit`;
    }
    case "unknown-field":
      return `${source}: a field this KeepDeck does not know — "${fault.field}"`;
  }
}

/** Why nothing can be written before the store is open. */
export const BOARD_NOT_OPEN = "the task board is not open";

/** A read that set out under a database since replaced (a restore). */
export const BOARD_READ_STALE = "the task database was replaced while the board was read — read it again";

/** Why nothing can be written after a move that did not make the database
 * the source. */
export function migrationRefusalText(outcome: Exclude<MigrationOutcome, { kind: "active" }>): string {
  if (outcome.kind === "failed") return `the boards could not move into the task database — ${outcome.reason}`;
  switch (outcome.status.kind) {
    case "damaged":
      return `the task database is damaged: ${outcome.status.detail}`;
    case "missing":
      return `the task database is missing, though ${outcome.status.detail}`;
    case "tooNew":
      return `a newer KeepDeck wrote the task database (${outcome.status.migration})`;
  }
}

/** A coded refusal from the task database, in words for the person —
 * and for the log line an unsaved board shows. */
export function storeErrorText(error: StoreError): string {
  switch (error.code) {
    case "off":
      return TASKS_OFF_WORDS;
    case "busy":
      return "another program has the task database open — try again once it lets go";
    case "diskFull":
      return "the disk is full";
    case "io":
      return `the disk refused: ${error.detail}`;
    case "constraint":
      return `the change does not fit the stored board: ${error.detail}`;
    case "conflict":
      return "the board changed in the database meanwhile — it was read again";
    case "inconsistent":
      return `board ${error.board} does not hold together in the task database: ${error.detail}`;
    case "corrupt":
      return `the task database is damaged: ${error.detail}`;
    case "missing":
      return `the task database is missing, though ${error.detail}`;
    case "schemaTooNew":
      return `a newer KeepDeck wrote the task database (${error.migration}) — this one neither reads nor writes it`;
    case "invalid":
      return error.detail;
    case "migrationFailed":
      return `the task database could not be brought to this KeepDeck's schema (step ${error.migration}): ${error.detail} — it is as it was, and a copy taken before the step is beside it`;
    case "forgotten":
      return "what this change was for is closed — nothing more is written for it";
    case "notMoved":
      return "the boards have not moved to the task database yet";
    case "stale":
      return "the task database was replaced meanwhile — the board is read from the new one";
  }
}

/**
 * A refusal, in the words the calling agent can act on. Facts about the
 * board and the one honest next step — never an instruction about what the
 * agent should have wanted. The ONE switch over the kinds; the domain
 * writes no English and the dialog renders the same kinds its own way.
 */
/** What a copy left at its default, said to the agent that asked for it
 * (task.duplicate), or null when it carried everything. */
export function notCarriedText(left: readonly NotCarried[]): string | null {
  if (left.length === 0) return null;
  const said = left.map((item) => {
    switch (item.field) {
      case "priority":
        return `priority (${item.was}) — yours to set at creation is normal`;
      case "labels":
        return `labels (${item.was}) — a pool task's are the lead's to set`;
      case "parent":
        return `the epic ${item.was} — it is closed, and open work enters no closed epic`;
    }
  });
  return `not carried over: ${said.join("; ")}`;
}

/** A refusal of the page's own board owner, in words: the board's and its
 * rules' through their one switch, the owner's own two kinds here. */
export function refusalText(refusal: TaskProblem): string {
  switch (refusal.kind) {
    case "board-read-only":
      return `the board is read-only: ${refusal.error}`;
    case "board-unreadable":
      return `the board file could not be read and is not written to until fixed: ${refusal.error}`;
    case "unknown-task":
    case "unknown-team":
      return boardRefusalWords(refusal);
    default:
      return taskRefusalWords(refusal);
  }
}
