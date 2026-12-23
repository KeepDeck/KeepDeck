/**
 * What holds a task, as every place that says it reads it: its row, its card,
 * a glance at it, the heading of a folded group, the tasks around it.
 */
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { WaitingParent } from "../../ipc/generated/tasks/WaitingParent";
import type { HeldBoard } from "./boardView";
import { HOLD_WORDS } from "./words";

export interface Hold {
  /** The open tasks it waits on, in board order. */
  waits: readonly string[];
  /** The parent it waits with, and what that one waits on: nothing when it
   * stands in Blocked. */
  parent: WaitingParent | null;
}

/** What holds `task` now. A closed one waits on nothing, whatever became of
 * its blockers. */
export function holdOf(board: HeldBoard, { head, facts }: TaskView): Hold {
  return { waits: board.facts.open.includes(head.status) ? facts.openBlockers : [], parent: facts.waitingParent };
}

/** Whether anything holds it. */
export function isHeld({ waits, parent }: Hold): boolean {
  return waits.length > 0 || parent !== null;
}

/** A piece of a sentence: words, or a task by its key. */
export type HoldPiece = { text: string } | { task: string };

/** That a task waits with `parent`, and why that one waits, each task it names
 * apart: a card opens them. */
export function waitsWithPieces({ id, blockers }: WaitingParent): HoldPiece[] {
  return [
    { text: `${HOLD_WORDS.waitsWith} ` },
    { task: id },
    ...(blockers.length === 0
      ? [{ text: `, ${HOLD_WORDS.isBlocked}` }]
      : blockers.flatMap((task, at) => [{ text: at === 0 ? `, ${HOLD_WORDS.whichWaitsOn} ` : ", " }, { task }])),
  ];
}

/** What holds a task, a sentence each: its own blockers, then its parent. */
export function holdSentences({ waits, parent }: Hold): string[] {
  return [
    ...(waits.length === 0 ? [] : [`${HOLD_WORDS.waitsOn} ${waits.join(", ")}`]),
    ...(parent === null ? [] : [waitsWithPieces(parent).map((piece) => ("task" in piece ? piece.task : piece.text)).join("")]),
  ];
}
