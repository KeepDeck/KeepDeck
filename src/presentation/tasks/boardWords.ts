/**
 * The words for the codes the boards' machines hand over, one function per
 * family: why a board cannot be read, why it takes no write, why it
 * refused, why it was not opened. Every surface says them through these,
 * the page's and the agents' answers alike.
 */
import type { BoardRefusal } from "../../ipc/generated/tasks/BoardRefusal";
import type { Condition } from "../../ipc/generated/tasks/Condition";
import type { DiskStep } from "../../ipc/generated/tasks/DiskStep";
import type { Enabling } from "../../ipc/generated/tasks/Enabling";
import type { LeftBehind } from "../../ipc/generated/tasks/LeftBehind";
import type { LoadFault } from "../../ipc/generated/tasks/LoadFault";
import type { NotSaved } from "../../ipc/generated/tasks/NotSaved";
import type { ReadFailure } from "../../ipc/generated/tasks/ReadFailure";
import type { StoreError } from "../../ipc/generated/tasks/StoreError";
import type { Unread } from "../../ipc/generated/tasks/Unread";
import { claimRefusalWords } from "../claimWords";

/** The boards are not open, and nothing said why. */
export const TASKS_SHUT_WORDS = "the task board is not open — try again";

/** A coded refusal from the task database, in words for the person and the
 * agents — and for the log line an unsaved board shows. */
export function storeErrorWords(error: StoreError): string {
  switch (error.code) {
    case "off":
      return TASKS_SHUT_WORDS;
    case "busy":
      return "another program has the task database open — try again once it lets go";
    case "diskFull":
      return "the disk is full";
    case "io":
      return `the disk refused while ${diskStepWords(error.step)}: ${error.detail}`;
    case "constraint":
      return `the change does not fit the stored board: ${error.detail}`;
    case "conflict":
      return "the board changed in the database meanwhile — it was read again";
    case "inconsistent":
      return `board ${error.board} does not hold together in the task database: ${error.detail}`;
    case "corrupt":
      return `the task database is damaged: ${error.detail}`;
    case "missing":
      return `the task database is missing, though ${leftBehindWords(error.left)}`;
    case "schemaTooNew":
      return `a newer KeepDeck wrote the task database (${error.migration}) — this one neither reads nor writes it`;
    case "invalid":
      return malformedWords(error.detail);
    case "notReplaceable":
      return "only a damaged or missing task database is replaced — this one is not";
    case "noSuchBackup":
      return "that backup no longer passes its check — choose another";
    case "migrationFailed":
      return `the task database could not be brought to this KeepDeck's schema (step ${error.migration}): ${error.detail} — it is as it was, and a copy taken before the step is beside it`;
    case "forgotten":
      return "what this change was for is closed — nothing more is written for it";
    case "staleTeams":
      return "the teams in this project changed while the board was being saved";
    case "stale":
      return "the task database was replaced meanwhile — the board is read from the new one";
  }
}

/** Why the boards did not open, as the dialog and an agent's command say
 * it. */
export function enablingWords(refused: Enabling): string {
  switch (refused.kind) {
    case "claim":
      return claimRefusalWords("the task board", refused.refusal);
    case "store":
      return storeErrorWords(refused.error);
    case "no-root":
      return "there is no KeepDeck home folder to keep the task board in";
  }
}

/** Keep raw OS and storage diagnostics on the local surface. */
export function commandOpenFailure(reason: Enabling | null): string {
  if (reason?.kind === "claim" && reason.refusal.kind === "held") return notOpenWords(enablingWords(reason));
  if (reason?.kind === "no-root") return notOpenWords(enablingWords(reason));
  if (reason?.kind === "store") return notOpenWords(commandStoreFailure(reason.error));
  return TASKS_SHUT_WORDS;
}

export function commandStoreFailure(error: StoreError): string {
  if ("detail" in error) return "The task database reported a storage error. Check the board before retrying.";
  return storeErrorWords(error);
}

/** What the task database was doing on the disk when the disk refused. */
export function diskStepWords(step: DiskStep): string {
  switch (step) {
    case "database":
      return "using the task database";
    case "makeFolder":
      return "making a folder";
    case "readFolder":
      return "reading a folder";
    case "openToRead":
      return "opening a task database file to read it";
    case "copyFile":
      return "copying the task database";
    case "moveAside":
      return "moving the task database aside";
    case "placeRestored":
      return "putting the restored task database in place";
    case "placeCopy":
      return "putting a copy of the task database in place";
    case "removeBackup":
      return "removing an old backup";
  }
}

/** What a missing task database left beside it, which says it was there. */
export function leftBehindWords(left: LeftBehind): string {
  switch (left.kind) {
    case "backups":
      return `${left.count} of its backups are still there`;
    case "copyBeforeStep":
      return "a copy taken before a schema step is still there";
    case "setAside":
      return "a copy of it set aside is still there";
  }
}

/** What the task database refused as malformed — a bug, never the disk —
 * with its diagnostic, for a report. */
function malformedWords(detail: string): string {
  return `the task database refused it as malformed (${detail})`;
}

/** The caller is being closed: the board takes nothing from it. */
export const BEING_CLOSED_WORDS = "this agent is being closed, so the board takes nothing from it";

/** Why a board could not be read whole. */
export function loadFaultWords(fault: LoadFault): string {
  switch (fault.kind) {
    case "inconsistent":
      return `the board does not hold together in the task database: ${fault.detail}`;
    case "failed":
      return `the board could not be read: ${readFailureWords(fault.cause)}`;
  }
}

/** Why the store could not read a board now; it is read again after a
 * pause. */
export function readFailureWords(cause: ReadFailure): string {
  switch (cause.code) {
    case "busy":
      return "another program has the task database open — it is read again once it lets go";
    case "disk-full":
      return "the disk is full";
    case "io":
      return `the disk refused: ${cause.detail}`;
    case "unusable":
      return "the task database cannot be read now";
    case "invalid":
      return malformedWords(cause.detail);
    case "refused":
      return "the task database refused the read";
    case "no-answer":
      return "the read did not finish — it is tried again";
  }
}

/** Why the store takes no write now. */
export function conditionWords(condition: Condition): string {
  switch (condition) {
    case "damaged":
      return "the task database is damaged";
    case "missing":
      return "the task database is missing";
    case "too-new":
      return "a newer KeepDeck wrote the task database";
    case "pending":
      return "the task database has not said yet whether it takes writes — try again in a moment";
  }
}

/** A board's own refusal: what it does not hold, or the state in which it
 * takes nothing. */
export function boardRefusalWords(refusal: BoardRefusal): string {
  switch (refusal.kind) {
    case "unknown-task":
      return `no such task: ${refusal.id}`;
    case "unknown-team":
      return `no team "${refusal.team}" in this workspace to hand it to`;
    case "read-only":
      return `the board is read-only: ${conditionWords(refusal.condition)}`;
    case "unreadable":
      return loadFaultWords(refusal.fault);
    case "loading":
      return "the board is still loading — ask again";
    case "closing":
      return BEING_CLOSED_WORDS;
    case "forgotten":
      return "this board's workspace is closing — nothing more is written to it";
  }
}

/** Why what a board holds is not saved. */
export function notSavedWords(fault: NotSaved): string {
  switch (fault.code) {
    case "busy":
      return "another program has the task database open";
    case "disk-full":
      return "the disk is full";
    case "io":
      return `the disk refused: ${fault.detail}`;
    case "unknown":
      return "the last write's outcome was lost on its way";
    case "forgotten":
      return "what it was for is closed — nothing more is written for it";
    case "rewritten":
      return `it would rewrite the ${fault.part} of ${fault.task} the task database holds`;
    case "conflict":
      return "the board kept changing in the task database meanwhile";
    case "unreadable":
      return loadFaultWords(fault);
    case "read-only":
      return "the task database takes no write now";
    case "invalid":
      return malformedWords(fault.detail);
  }
}

/** Why a board was not opened for the page. */
export function unreadWords(unread: Unread): string {
  switch (unread.kind) {
    case "off":
      return TASKS_SHUT_WORDS;
    case "unpublished":
      return "the board can no longer be shown here — it is shown again once KeepDeck is restarted";
    case "refused":
      return boardRefusalWords(unread.refusal);
  }
}

/** That the boards did not open, with the reason they were refused with. */
export const notOpenWords = (reason: string): string => `The task board did not open: ${reason}`;
