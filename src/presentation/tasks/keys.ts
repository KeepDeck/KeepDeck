import { isFindChord, type ChordFields } from "../chords";

/** What a key pressed in the Tasks window asks of the whole window, or null:
 * the search of the list. */
export function tasksKey(event: ChordFields): "find" | null {
  return isFindChord(event) ? "find" : null;
}
