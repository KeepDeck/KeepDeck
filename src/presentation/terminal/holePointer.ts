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

/** What becomes of a press on a hole:
 * - `send`: `pointer` goes to the view, and when `hint`, a plain click on a
 *   link is told how to open it;
 * - `link`: a Cmd-click on a link asks the view for the link at `at`, to
 *   open — the press goes nowhere, nor do its moves and its release;
 * - `pass`: a button the terminal takes no press of — back, forward. */
export type PressVerdict = { kind: "send"; pointer: Pointer; hint: boolean } | { kind: "link"; at: CssPoint } | { kind: "pass" };

/** A hole's box, in CSS px. */
export interface HoleSize {
  width: number;
  height: number;
}

/** The one owner of what a hole's pointer does: a press — told whether
 * the view says a link is under the pointer — the moves after it or with
 * nothing held, its leave of the hole — its box `size` — and its release,
 * each as the view reads it, or none; whether `buttons`, the DOM's mask, has
 * every button pressed; and the release of a press whose button the event
 * holds no more, one a call until there is none. */
export interface HolePointer {
  down(event: PointerEventFields, onLink: boolean): PressVerdict;
  move(event: PointerEventFields): Pointer | null;
  leave(event: PointerEventFields, size: HoleSize): Pointer | null;
  up(event: PointerEventFields): Pointer | null;
  holds(buttons: number): boolean;
  lost(event: PointerEventFields): Pointer | null;
}

const PASS: PressVerdict = { kind: "pass" };

/** The button a press or a release names, by the DOM's `button`: none for
 * back, forward and the rest. */
function pressed(button: number): Pressed | null {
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

/** Each button's bit in the DOM's `buttons` mask. */
const BITS = { left: 1, middle: 4, right: 2 } as const;

type Pressed = keyof typeof BITS;

/** The button a move holds, by the DOM's `buttons` mask: the left first,
 * then the middle, then the right. */
function held(buttons: number): Button {
  const order: Pressed[] = ["left", "middle", "right"];
  return order.find((button) => buttons & BITS[button]) ?? "none";
}

/** `event` as its view reads it: `button` did `action`, after `clicks`
 * clicks in a row, with the modifiers it holds. */
function pointerOf(event: PointerEventFields, button: Button, action: Pointer["action"], clicks: number): Pointer {
  const mods = { shift: event.shiftKey, alt: event.altKey, ctrl: event.ctrlKey, meta: event.metaKey };
  return { at: event.at, button, action, clicks, mods };
}

/** Where a pointer that left a hole of `size` at `at` is: there, when it
 * is out of the box; inside it — something over the hole, a find bar, took
 * the pointer — a pixel past the box's nearest edge. */
function outside(at: CssPoint, { width, height }: HoleSize): CssPoint {
  const { x, y } = at;
  if (x < 0 || y < 0 || x >= width || y >= height) return at;
  const edges: [number, CssPoint][] = [
    [x, { x: -1, y }],
    [width - x, { x: width + 1, y }],
    [y, { x, y: -1 }],
    [height - y, { x, y: height + 1 }],
  ];
  return edges.reduce((nearest, edge) => (edge[0] < nearest[0] ? edge : nearest))[1];
}

/**
 * A hole's pointer. A press of the left, middle or right button goes to the
 * view with its clicks in a row, which tell a word's and a line's
 * selection; a move goes with the button it holds, none for a hover; a
 * release with the button let go. A left press with Cmd where the view says
 * a link is opens the link instead, and the view hears nothing of it until
 * every button is up again; with no link there it is an ordinary press, so
 * a Cmd-drag selects. A plain left press where the view says a link is says
 * how to open it, and goes to the view all the same. A leave is a move out
 * of the hole, so the view's hover ends there. A press whose release the
 * page is told of by no release — another button is still held, the pointer
 * was cancelled, its capture lost — is released where the pointer was last.
 */
export function createHolePointer(): HolePointer {
  // A Cmd-click's buttons are still held.
  let linking = false;
  // The buttons of the presses the view was sent, until their releases.
  const pressing = new Set<Pressed>();
  const gone = (buttons: number) => [...pressing].find((button) => !(buttons & BITS[button]));
  const pointer: HolePointer = {
    down(event, onLink) {
      const button = pressed(event.button);
      if (button === null) return PASS;
      if (button === "left" && event.metaKey && onLink) {
        linking = true;
        return { kind: "link", at: event.at };
      }
      pressing.add(button);
      return { kind: "send", pointer: pointerOf(event, button, "down", event.detail), hint: button === "left" && onLink };
    },
    move(event) {
      if (linking && event.buttons !== 0) return null;
      linking = false;
      return pointerOf(event, held(event.buttons), "move", 0);
    },
    leave(event, size) {
      return pointer.move({ ...event, at: outside(event.at, size) });
    },
    up(event) {
      if (linking) {
        linking = event.buttons !== 0;
        return null;
      }
      const button = pressed(event.button);
      if (button === null) return null;
      pressing.delete(button);
      return pointerOf(event, button, "up", 0);
    },
    holds(buttons) {
      return gone(buttons) === undefined;
    },
    lost(event) {
      linking = linking && event.buttons !== 0;
      const button = gone(event.buttons);
      if (button === undefined) return null;
      pressing.delete(button);
      return pointerOf(event, button, "up", 0);
    },
  };
  return pointer;
}
