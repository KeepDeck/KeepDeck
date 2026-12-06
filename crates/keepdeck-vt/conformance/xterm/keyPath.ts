// The browser terminal's key path, `_keyDown`, `_isThirdLevelShift` and
// `_keyPress` (`browser/Terminal.ts:1001-1150`), ported line by line over
// xterm's own `evaluateKeyboardEvent`, with the DOM replaced: macOS
// (`isMac`), `macOptionIsMeta` off and `screenReaderMode` off, as today's
// pane runs, and no custom key handler (the `today` column adds KeepDeck's).
//
// Left out, because no row reaches them: composition (`keyCode` 229, an
// IME), dead keys and AltGraph (the layouts leave dead levels out), and
// the scroll and selection a key asks of the view, which send nothing.

import { evaluateKeyboardEvent } from "common/input/Keyboard";
import { KeyboardResultType } from "common/Types";
import type { IKeyboardEvent } from "common/Types";

import type { PageKey } from "../webkit";

/** `_isThirdLevelShift` on macOS with `macOptionIsMeta` off (1083-1095). */
function isThirdLevelShift(ev: IKeyboardEvent): boolean {
  const thirdLevelKey = ev.altKey && !ev.ctrlKey && !ev.metaKey;
  if (ev.type === "keypress") {
    return thirdLevelKey;
  }
  // Don't invoke for arrows, pageDown, home, backspace, etc. (on non-keypress events)
  return thirdLevelKey && (!ev.keyCode || ev.keyCode > 47);
}

/** `_keyPress` (1116-1150): the character the keypress types, if any. */
function keyPress(ev: IKeyboardEvent, charCode: number | null): string | null {
  if (charCode === null) {
    return null;
  }
  const keypress = { ...ev, type: "keypress" };
  if (!charCode || ((ev.altKey || ev.ctrlKey || ev.metaKey) && !isThirdLevelShift(keypress))) {
    return null;
  }
  return String.fromCharCode(charCode);
}

/** What xterm sends for a key: `_keyDown` (1001-1081), then the keypress
 * when the keydown neither sent nor cancelled. */
export function xtermKey(page: PageKey, applicationCursorKeys: boolean): string | null {
  const event = page.keydown;
  const result = evaluateKeyboardEvent(event, applicationCursorKeys, true, false);
  if (result.type === KeyboardResultType.PAGE_DOWN || result.type === KeyboardResultType.PAGE_UP) {
    // The view scrolls; the event is cancelled.
    return null;
  }
  // SELECT_ALL selects; nothing is sent.
  if (isThirdLevelShift(event)) {
    return keyPress(event, page.keypressCharCode);
  }
  const cancelled = result.cancel;
  if (!result.key) {
    return cancelled ? null : keyPress(event, page.keypressCharCode);
  }
  // HACK: Process A-Z in the keypress event (1053-1059).
  if (event.key && !event.ctrlKey && !event.altKey && !event.metaKey && event.key.length === 1) {
    if (event.key.charCodeAt(0) >= 65 && event.key.charCodeAt(0) <= 90) {
      return cancelled ? null : keyPress(event, page.keypressCharCode);
    }
  }
  // Sent, and the event cancelled: no keypress follows.
  return result.key;
}
