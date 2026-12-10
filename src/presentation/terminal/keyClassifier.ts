import type { CharCode } from "../../ipc/generated/terminal/CharCode";
import type { Press } from "../../ipc/generated/terminal/Press";
import type { PressKey } from "../../ipc/generated/terminal/PressKey";

/** The fields of a keyboard event a hole's keys are classified by: plain
 * data, so a DOM event and a fixture's row are read alike. `code` is the
 * physical key's; `charCode` is the keypress's — a keydown's is not read. */
export interface KeyEventFields {
  code: string;
  key: string;
  keyCode: number;
  charCode: number;
  shiftKey: boolean;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  isComposing: boolean;
}

/** What becomes of a key event on a hole:
 * - `pass`: nothing is sent and the event is left alone — the composition
 *   owns it, or it is not a key of the terminal's;
 * - `send`: the press goes to the terminal now, the event cancelled
 *   (`preventDefault` and `stopPropagation`) when `cancel`;
 * - `await`: the keydown is left alone and its keypress carries the press;
 * - `copy`: the hole's view's selection is copied, `selectAll`: the view
 *   selects all its text, and `find`: the hole's find bar opens — the event
 *   cancelled each time. */
export type KeyVerdict = { kind: "pass" } | { kind: "send"; press: Press; cancel: boolean } | { kind: "await" } | { kind: "copy" } | { kind: "selectAll" } | { kind: "find" };

/** The one owner of which key goes where on a hole: a keydown — told
 * whether the hole's view `selects` anything — and the keypress that may
 * follow it, classified in turn. */
export interface KeyClassifier {
  keydown(event: KeyEventFields, selects: boolean): KeyVerdict;
  keypress(event: KeyEventFields): KeyVerdict;
}

const PASS: KeyVerdict = { kind: "pass" };
const AWAIT: KeyVerdict = { kind: "await" };
const COPY: KeyVerdict = { kind: "copy" };
const SELECT_ALL: KeyVerdict = { kind: "selectAll" };
const FIND: KeyVerdict = { kind: "find" };

/** The kinds of input that put what the person typed in a hole's input,
 * by the DOM's `inputType`: typing — dictation and the emoji picker too —
 * an input method's commit, and a word put in a typed one's place. */
const TYPED: ReadonlySet<string> = new Set(["insertText", "insertReplacementText", "insertFromComposition"]);

/** Whether an input of `inputType` into a hole's input is text the person
 * typed, to send: an undo putting back text already sent, or a drop, is
 * none. */
export function typesText(inputType: string): boolean {
  return TYPED.has(inputType);
}

/** The modifiers and physical key a chord is read by. */
type ChordFields = Pick<KeyEventFields, "code" | "shiftKey" | "altKey" | "ctrlKey" | "metaKey">;

/** Cmd with the physical key `code`, Shift or not: by the key, so a
 * Cyrillic layout's letter on it is the same chord; never with Ctrl — Ctrl
 * and a letter is the program's, ⌃⌘ and one the system's — nor with
 * Option. */
export function isCmdChord(event: ChordFields, code: string): boolean {
  return event.metaKey && !event.ctrlKey && !event.altKey && event.code === code;
}

/** Cmd+C, the copy, Shift or not: never Ctrl+C, which a terminal sends as
 * SIGINT. */
export function isCopyChord(event: ChordFields): boolean {
  return isCmdChord(event, "KeyC");
}

/** Cmd+A, with nothing else held: xterm's select all. */
function isSelectAllChord(event: ChordFields): boolean {
  return isCmdChord(event, "KeyA") && !event.shiftKey;
}

/** Cmd+F, with nothing else held: the find. Never ⌃⌘F, the system's Enter
 * Full Screen. */
export function isFindChord(event: ChordFields): boolean {
  return isCmdChord(event, "KeyF") && !event.shiftKey;
}

/** The keys that type no character, by their DOM `key`: no keypress
 * follows any of them that the terminal sends. */
const NAMED: Readonly<Record<string, PressKey>> = {
  Backspace: "Backspace",
  Tab: "Tab",
  Enter: "Enter",
  Escape: "Escape",
  ArrowLeft: "Left",
  ArrowUp: "Up",
  ArrowRight: "Right",
  ArrowDown: "Down",
  Insert: "Insert",
  Delete: "Delete",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  F1: "F1",
  F2: "F2",
  F3: "F3",
  F4: "F4",
  F5: "F5",
  F6: "F6",
  F7: "F7",
  F8: "F8",
  F9: "F9",
  F10: "F10",
  F11: "F11",
  F12: "F12",
};

/** A modifier pressed alone, by its DOM `key`. */
const MODIFIERS: ReadonlySet<string> = new Set(["Shift", "Control", "Alt", "AltGraph", "Meta", "CapsLock", "Fn", "FnLock", "OS"]);

/** xterm's classes of a character key's `keyCode` beyond letters and
 * digits. */
const CODES: Readonly<Record<number, CharCode>> = { 32: "Space", 219: "BracketLeft", 220: "Backslash", 221: "BracketRight" };

/** The keydown that composes: an input method's, or a dead key's. */
export function composes(event: Pick<KeyEventFields, "isComposing" | "keyCode" | "key">): boolean {
  return event.isComposing || event.keyCode === 229 || event.key === "Dead";
}

/** A character key's press off its keydown: the class of its `keyCode`,
 * its DOM `key` when that is one character, and the modifiers held. What it
 * types is its keypress's. */
function characterPress(event: KeyEventFields): Press {
  const keyCode = event.keyCode;
  const code: Pick<Press, "code" | "value"> =
    keyCode >= 65 && keyCode <= 90
      ? { code: "Letter", value: keyCode }
      : keyCode >= 48 && keyCode <= 57
        ? { code: "Digit", value: keyCode - 48 }
        : { code: CODES[keyCode] ?? "Other" };
  return { key: "Char", ...code, char: event.key.length === 1 ? event.key : null, text: null, ...held(event) };
}

function held(event: KeyEventFields): Pick<Press, "shift" | "alt" | "ctrl" | "meta"> {
  return { shift: event.shiftKey, alt: event.altKey, ctrl: event.ctrlKey, meta: event.metaKey };
}

/**
 * A hole's key classifier. A keydown that composes, or a modifier alone,
 * passes to the composition. A named key is sent from its keydown, which is
 * cancelled: nothing lands in the hole's input and no shortcut of the app
 * sees it. Cmd+C while the view selects copies the selection, and Cmd+A
 * selects all, each cancelled; any other character key with Cmd, Ctrl held
 * or not, is sent from its keydown and left alone, so the app's and the
 * system's chords keep working (⌃⌘F, ⌃⌘Space too). A character key with
 * Ctrl and no Cmd is sent from its keydown too, cancelled, typing nothing —
 * the encoder reads its key, not its keypress. Any other character key — none held, Shift, Option — waits
 * for its keypress, which carries what it types (Space, Option's third
 * level): the keypress is sent and cancelled, so the character stays out of
 * the input. A keypress no keydown of the hole awaits — a dialog's Escape
 * handing the keyboard back mid-event — sends nothing. Cmd+F opens the
 * hole's find bar, cancelled: the terminal sends nothing for it.
 */
export function createKeyClassifier(): KeyClassifier {
  let awaited: Press | null = null;
  return {
    keydown(event, selects) {
      awaited = null;
      if (composes(event) || MODIFIERS.has(event.key)) return PASS;
      const named = NAMED[event.key];
      if (named !== undefined) return { kind: "send", press: { key: named, ...held(event) }, cancel: true };
      const press = characterPress(event);
      if (isCopyChord(event) && selects) return COPY;
      if (isSelectAllChord(event)) return SELECT_ALL;
      if (isFindChord(event)) return FIND;
      if (event.metaKey) return { kind: "send", press, cancel: false };
      if (event.ctrlKey) return { kind: "send", press, cancel: true };
      awaited = press;
      return AWAIT;
    },
    keypress(event) {
      const press = awaited;
      awaited = null;
      if (press === null) return PASS;
      return { kind: "send", press: { ...press, text: String.fromCharCode(event.charCode) }, cancel: true };
    },
  };
}
