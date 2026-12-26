/**
 * The chords more than one surface answers, read by the PHYSICAL key: a
 * Cyrillic layout's letter on it is the same chord.
 */

/** The modifiers and physical key a chord is read by. */
export interface ChordFields {
  code: string;
  shiftKey: boolean;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
}

/** Cmd with the physical key `code`, Shift or not; never with Ctrl — Ctrl
 * and a letter is the program's, ⌃⌘ and one the system's — nor with
 * Option. */
export function isCmdChord(event: ChordFields, code: string): boolean {
  return event.metaKey && !event.ctrlKey && !event.altKey && event.code === code;
}

/** Cmd+F, with nothing else held: the find. Never ⌃⌘F, the system's Enter
 * Full Screen. */
export function isFindChord(event: ChordFields): boolean {
  return isCmdChord(event, "KeyF") && !event.shiftKey;
}

/** Cmd+K, with nothing else held: the search palette of the window it is
 * pressed in, the board's in Tasks and the way to a team in the main one. */
export function isPaletteChord(event: ChordFields): boolean {
  return isCmdChord(event, "KeyK") && !event.shiftKey;
}
