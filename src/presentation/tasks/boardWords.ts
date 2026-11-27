/**
 * The words for the codes the boards' machines hand over, one function per
 * family: why a board cannot be read, why it takes no write, why it
 * refused, why it was not opened. Every surface says them through these,
 * the page's and the agents' answers alike.
 */
import type { BoardRefusal } from "../../ipc/generated/tasks/BoardRefusal";
import type { Condition } from "../../ipc/generated/tasks/Condition";
import type { LoadFault } from "../../ipc/generated/tasks/LoadFault";
import type { NotSaved } from "../../ipc/generated/tasks/NotSaved";
import type { Unread } from "../../ipc/generated/tasks/Unread";

/** A wire type with its lists only read: the page's own copy of the
 * board's rules hands the same codes over with read-only lists, and the
 * words take either. */
export type ReadLists<T> = T extends unknown
  ? { [K in keyof T]: NonNullable<T[K]> extends readonly (infer U)[] ? readonly U[] | Exclude<T[K], NonNullable<T[K]>> : T[K] }
  : never;

/** The boards are off. */
export const TASKS_OFF_WORDS = "the task board is off — turn Tasks on first";

/** The caller is being closed: the board takes nothing from it. */
export const BEING_CLOSED_WORDS = "this agent is being closed, so the board takes nothing from it";

/** Why a board could not be read whole. */
export function loadFaultWords(fault: LoadFault): string {
  switch (fault.kind) {
    case "inconsistent":
      return `the board does not hold together in the task database: ${fault.detail}`;
    case "failed":
      return `the board could not be read: ${fault.detail}`;
    case "move-failed":
      return "the boards could not move into the task database, so no board is read until a move goes through";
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
    case "failed":
      return "the boards could not move into the task database";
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
    case "off":
      return TASKS_OFF_WORDS;
    case "closing":
      return BEING_CLOSED_WORDS;
    case "forgotten":
      return "this board's workspace is closing — nothing more is written to it";
    case "closed":
      return "the board was closed as it was asked — ask again";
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
    case "off":
      return TASKS_OFF_WORDS;
    case "unreadable":
      return loadFaultWords(fault);
    case "read-only":
      return "the task database takes no write now";
    case "invalid":
      return fault.detail;
  }
}

/** Why a board was not opened for the page. */
export function unreadWords(unread: Unread): string {
  switch (unread.kind) {
    case "off":
      return TASKS_OFF_WORDS;
    case "unpublished":
      return "the board can no longer be shown here — it is shown again once Tasks is turned off and on";
    case "refused":
      return boardRefusalWords(unread.refusal);
  }
}
