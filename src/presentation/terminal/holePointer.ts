import type { Button } from "../../ipc/generated/terminal/Button";
import type { CssPoint } from "../../ipc/generated/terminal/CssPoint";
import type { Pointer } from "../../ipc/generated/terminal/Pointer";

/** The fields of a mouse or pointer event a hole's pointer is read by:
 * plain data, its point already in CSS px from the hole's top-left. */
export interface PointerEventFields {
  at: CssPoint;
  /** The button that went down or up: the DOM's `button`. */
  button: number;
  /** The buttons held: the DOM's `buttons` mask. */
  buttons: number;
  /** The clicks in a row: the DOM's `detail`. */
  detail: number;
  shiftKey: boolean;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
}

/** The one owner of what a hole's pointer sends its view: a press, the
 * moves after it or with nothing held, and its release, each as the view
 * reads it — none for a button the terminal takes no press of. */
export interface HolePointer {
  down(event: PointerEventFields): Pointer | null;
  move(event: PointerEventFields): Pointer | null;
  up(event: PointerEventFields): Pointer | null;
}

/** The button a press or a release names, by the DOM's `button`: none for
 * back, forward and the rest. */
function pressed(button: number): Button | null {
  switch (button) {
    case 0:
      return "left";
    case 1:
      return "middle";
    case 2:
      return "right";
    default:
      return null;
  }
}

/** The button a move holds, by the DOM's `buttons` mask: the left first,
 * then the middle, then the right. */
function held(buttons: number): Button {
  if (buttons & 1) return "left";
  if (buttons & 4) return "middle";
  if (buttons & 2) return "right";
  return "none";
}

/** `event` as its view reads it: `button` did `action`, after `clicks`
 * clicks in a row, with the modifiers it holds. */
function pointerOf(event: PointerEventFields, button: Button, action: Pointer["action"], clicks: number): Pointer {
  const mods = { shift: event.shiftKey, alt: event.altKey, ctrl: event.ctrlKey, meta: event.metaKey };
  return { at: event.at, button, action, clicks, mods };
}

/**
 * A hole's pointer. A press of the left, middle or right button goes to the
 * view with its clicks in a row, which tell a word's and a line's
 * selection; a move goes with the button it holds, none for a hover; a
 * release with the button let go.
 */
export function createHolePointer(): HolePointer {
  return {
    down(event) {
      const button = pressed(event.button);
      return button === null ? null : pointerOf(event, button, "down", event.detail);
    },
    move(event) {
      return pointerOf(event, held(event.buttons), "move", 0);
    },
    up(event) {
      const button = pressed(event.button);
      return button === null ? null : pointerOf(event, button, "up", 0);
    },
  };
}
