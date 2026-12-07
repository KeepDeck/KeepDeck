// What a wheel turn does in the browser terminal, ported from
// `browser/Terminal.ts` with only the DOM replaced:
// - the wheel branch of `sendEvent` (607-661);
// - the reporting listener, bound while the protocol takes wheel events
//   (`onProtocolChange`, 721-768; the listener 690-704);
// - the always-on listener (800-825).
// The turn's `lines` are `getLinesScrolled`'s whole lines with the
// fast-scroll factor applied, which the caller computes; its first branch,
// no vertical scroll while Shift is held, is ported here
// (`browser/Viewport.ts:349-352`, as `_getPixelsScrolled` 301-304).
// `viewport.handleWheel` scrolls xterm's DOM viewport by the turn's pixels,
// a part of a line too (`browser/Viewport.ts:256-262`), and by none while
// Shift is held: here every turn without Shift scrolls the view, whatever
// its whole lines.

import { C0 } from "common/data/EscapeSequences";
import { CoreMouseAction, CoreMouseButton, CoreMouseEventType } from "common/Types";

import type { MousePane } from "./mousePane";

export interface WheelTurn {
  col: number;
  row: number;
  x: number;
  y: number;
  /** Negative toward older output. */
  deltaY: number;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
}

export type WheelResult = { send: string } | "scrollView" | "nothing";

export interface WheelPane {
  /** What one turn of `lines` lines does. */
  turn(turn: WheelTurn, lines: number): WheelResult;
}

/** The wheel listeners over `pane`'s mouse service, for a buffer with or
 * without scrollback and the DECCKM given. */
export function wheelPane(pane: MousePane, hasScrollback: boolean, applicationCursorKeys: boolean): WheelPane {
  // `requestedEvents.wheel`, kept by `onProtocolChange` (747-753), which
  // fires once at once to bind the current protocol (770).
  let reporting = false;
  pane.mouse.onProtocolChange((events) => {
    reporting = (events & CoreMouseEventType.WHEEL) !== 0;
  });
  pane.mouse.activeProtocol = pane.mouse.activeProtocol;

  return {
    turn(turn, lines) {
      const amount = turn.shift ? 0 : lines;
      if (reporting) {
        // `sendEvent`'s wheel branch (641-651).
        if (amount === 0) {
          return "nothing";
        }
        pane.mouse.triggerMouseEvent({
          col: turn.col,
          row: turn.row,
          x: turn.x,
          y: turn.y,
          button: CoreMouseButton.WHEEL,
          action: turn.deltaY < 0 ? CoreMouseAction.UP : CoreMouseAction.DOWN,
          ctrl: turn.ctrl,
          alt: turn.alt,
          shift: turn.shift,
        });
        const sent = pane.take();
        return sent === null ? "nothing" : { send: sent };
      }
      if (!hasScrollback) {
        if (amount === 0) {
          return "nothing";
        }
        const sequence = C0.ESC + (applicationCursorKeys ? "O" : "[") + (turn.deltaY < 0 ? "A" : "B");
        let data = "";
        for (let i = 0; i < Math.abs(amount); i++) {
          data += sequence;
        }
        pane.send(data);
        return { send: pane.take() ?? "" };
      }
      return turn.shift ? "nothing" : "scrollView";
    },
  };
}
