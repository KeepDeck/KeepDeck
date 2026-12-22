/**
 * What a press on a task's number in a terminal does: the terminal knows
 * only that the app names something there. Which board the number is of,
 * the text does not say: it is read on the one of the workspace on screen,
 * and no other is asked.
 */
import { heldBoard, taskByKey, type BoardView } from "./boardView";

export type ReferencePress = { kind: "open" } | { kind: "say"; words: string };

/** The press on `key` with the board as the page has it: `offered`, whether
 * the app offers a way into the boards; `view`, null while none is read. A
 * board that is not held opens, and says itself how it stands: whether it
 * has the task nobody knows yet. */
export function referencePress(key: string, offered: boolean, view: BoardView | null): ReferencePress {
  if (!offered) return { kind: "say", words: "Tasks is off" };
  const board = heldBoard(view);
  if (board !== null && taskByKey(board, key) === undefined) return { kind: "say", words: `${key} is not on this workspace's board` };
  return { kind: "open" };
}
