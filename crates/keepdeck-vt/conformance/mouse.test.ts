// What xterm 5.5 reports for mouse events (`CoreMouseService`, run as it is)
// and what a wheel turn does (`xterm/wheelPath.ts`): `mouse.json`.
//
// Report rows are sequences, so a move to the place last reported is seen
// dropped. Every protocol and encoding meets every button, action and
// modifier, on a screen of 80×24 and on one of 300×120 (coordinates past 223
// and bytes past 127).

import { CoreMouseAction, CoreMouseButton } from "common/Types";
import { describe, it } from "vitest";

import { XTERM, check, fixture, table } from "./fixture";
import { mousePane } from "./xterm/mousePane";
import { wheelPane } from "./xterm/wheelPath";

const PROTOCOLS = ["NONE", "X10", "VT200", "DRAG", "ANY"];
const ENCODINGS = ["DEFAULT", "SGR", "SGR_PIXELS"];
const BUTTONS: [string, CoreMouseButton][] = [
  ["left", CoreMouseButton.LEFT],
  ["middle", CoreMouseButton.MIDDLE],
  ["right", CoreMouseButton.RIGHT],
  ["none", CoreMouseButton.NONE],
  ["wheel", CoreMouseButton.WHEEL],
];
const ACTIONS: [string, CoreMouseAction][] = [
  ["up", CoreMouseAction.UP],
  ["down", CoreMouseAction.DOWN],
  ["move", CoreMouseAction.MOVE],
];
const MODS = Array.from({ length: 8 }, (_, bits) => ({
  shift: (bits & 1) !== 0,
  alt: (bits & 2) !== 0,
  ctrl: (bits & 4) !== 0,
}));

interface Event {
  col: number;
  row: number;
  x: number;
  y: number;
  button: string;
  action: string;
  shift: boolean;
  alt: boolean;
  ctrl: boolean;
}

const buttonOf = (name: string): CoreMouseButton => BUTTONS.find(([n]) => n === name)![1];
const actionOf = (name: string): CoreMouseAction => ACTIONS.find(([n]) => n === name)![1];

/** The events of one sequence: every button × action × modifiers, a move
 * repeated where it was, then the same cell at another pixel, and the
 * edges. */
function events(cols: number, rows: number): Event[] {
  const list: Event[] = [];
  let i = 0;
  for (const [button] of BUTTONS) {
    for (const [action] of ACTIONS) {
      for (const mods of MODS) {
        const col = (i * 37) % cols;
        const row = (i * 11) % rows;
        const event = { col, row, x: col * 9 + 4, y: row * 17 + 8, button, action, ...mods };
        list.push(event);
        if (action === "move") {
          list.push(event, { ...event, x: event.x + 1 });
        }
        i++;
      }
    }
  }
  const press = { button: "left", action: "down", shift: false, alt: false, ctrl: false };
  const edges = [
    [cols, 0],
    [0, rows],
    [cols - 1, rows - 1],
    [222, 5],
    [223, 5],
    [224, 5],
    [5, 100],
    [95, 96],
    [96, 95],
    [150, 119],
  ].filter(([col, row]) => col <= cols && row <= rows);
  for (const [col, row] of edges) {
    list.push({ col, row, x: col * 9, y: row * 17, ...press });
  }
  return list;
}

function reportRows(cols: number, rows: number): object[] {
  return PROTOCOLS.flatMap((protocol) =>
    ENCODINGS.map((encoding) => {
      const pane = mousePane(cols, rows);
      pane.mouse.activeProtocol = protocol;
      pane.mouse.activeEncoding = encoding;
      const sequence = events(cols, rows).map((event) => {
        pane.mouse.triggerMouseEvent({ ...event, button: buttonOf(event.button), action: actionOf(event.action) });
        return { event, bytes: pane.take() };
      });
      return { kind: "report", protocol, encoding, cols, rows, events: sequence };
    }),
  );
}

function wheelRows(): object[] {
  const rows: object[] = [];
  for (const protocol of PROTOCOLS) {
    for (const encoding of ENCODINGS) {
      for (const decckm of [false, true]) {
        for (const alt of [false, true]) {
          for (const scrollback of [0, 1000]) {
            for (const lines of [0, 1, 3]) {
              for (const action of ["up", "down"]) {
                // Option is the fast-scroll modifier, already in `lines`;
                // Shift reads no vertical scroll.
                for (const [shift, option] of [[false, false], [true, false], [false, true]]) {
                  const pane = mousePane(80, 24);
                  pane.mouse.activeProtocol = protocol;
                  pane.mouse.activeEncoding = encoding;
                  // `buffer.hasScrollback`: the normal buffer with a limit.
                  const wheel = wheelPane(pane, !alt && scrollback > 0, decckm);
                  const turn = { col: 4, row: 2, x: 40, y: 38, deltaY: action === "up" ? -1 : 1, ctrl: false, alt: option, shift };
                  const result = wheel.turn(turn, lines);
                  rows.push({ kind: "wheel", protocol, encoding, decckm, alt, scrollback, lines, action, shift, option, result });
                }
              }
            }
          }
        }
      }
    }
  }
  return rows;
}

describe("mouse", () => {
  it("is what xterm reports", () => {
    const rows = [...reportRows(80, 24), ...reportRows(300, 120), ...wheelRows()];
    check(fixture("mouse.json"), table({ xterm: XTERM, wheel: "xterm/wheelPath.ts" }, rows));
  });
});
