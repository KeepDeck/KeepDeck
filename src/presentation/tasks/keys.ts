import { isCmdChord, isFindChord, type ChordFields } from "../chords";

/** What a key pressed in the Tasks window asks of the whole window: the
 * search of the list (⌘F), or the board's spotlight (⌘K). */
export type TasksKey = "find" | "spotlight";

export function tasksKey(event: ChordFields): TasksKey | null {
  if (isFindChord(event)) return "find";
  return isCmdChord(event, "KeyK") && !event.shiftKey ? "spotlight" : null;
}
