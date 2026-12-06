// What xterm 5.5 sends for an Option+click (`moveToCellSequence`,
// `browser/input/MoveToCell.ts`), run as it is on real headless buffers:
// `move_to_cell.json`.
//
// The function reads a buffer service; it gets the headless terminal's active
// buffer through a view with two changes:
// - a line above the screen (`lines.get(i)` with `i < 0`) is no line, xterm's
//   answer on a ring that has not rotated. Each row also runs on the ring as
//   it is; a row whose two answers differ is marked `ringDependent`;
// - `translateBufferLineToString` counts its calls and throws past
//   2 × (rows + 2), more than any walk that ends can make: xterm's walk loops
//   for ever there. Such a row is marked `xtermLoops` and expects no bytes.

import { Terminal } from "@xterm/headless";
import { moveToCellSequence } from "browser/input/MoveToCell";
import type { IBufferService } from "common/services/Services";
import { describe, expect, it } from "vitest";

import { XTERM, check, fixture, hex, table } from "./fixture";

const COLS = 10;
const ROWS = 5;
const ALT = "\u001b[?1049h";
const DECCKM = "\u001b[?1h";
const at = (col: number, row: number): string => `\u001b[${row + 1};${col + 1}H`;

/** The screens the clicks start from: plain, wrapped above, at and below the
 * cursor, the cursor in the pending-wrap column, and text whose cells count
 * other than one unit each. */
const SETUPS = [
  "",
  at(4, 2),
  `ab漢c\r\néx\u{1D400}y${at(7, 1)}`,
  "a".repeat(25),
  `\r\n\r\n${"b".repeat(15)}${at(3, 0)}`,
  `top\r\n${"c".repeat(15)}${at(6, 1)}`,
  "x".repeat(10),
  `\r\n${"x".repeat(20)}`,
  `${"漢".repeat(8)}\r\nend`,
  `${"a".repeat(55)}\r\nb`,
  `${"a".repeat(35)}`,
];

class Loops extends Error {}

/** `bufferService` over the headless terminal's active buffer. */
function view(term: Terminal, linesAbove: boolean): { service: IBufferService; calls: () => number } {
  const core = (term as unknown as { _core: { _bufferService: IBufferService } })._core;
  const buffer = core._bufferService.buffer;
  let calls = 0;
  const lines = {
    get: (i: number) => (i < 0 && !linesAbove ? undefined : buffer.lines.get(i)),
  };
  const service = {
    cols: core._bufferService.cols,
    rows: core._bufferService.rows,
    buffer: {
      get x() {
        return buffer.x;
      },
      get y() {
        return buffer.y;
      },
      get hasScrollback() {
        return buffer.hasScrollback;
      },
      lines,
      translateBufferLineToString(lineIndex: number, trimRight: boolean, startCol?: number, endCol?: number) {
        calls++;
        if (calls > 2 * (ROWS + 2)) {
          throw new Loops();
        }
        const line = lines.get(lineIndex);
        return line ? line.translateToString(trimRight, startCol, endCol) : "";
      },
    },
  } as unknown as IBufferService;
  return { service, calls: () => calls };
}

/** The bytes for a click at (`col`, `row`), or "loops". */
function click(term: Terminal, col: number, row: number, decckm: boolean, linesAbove: boolean): string | "loops" {
  try {
    return moveToCellSequence(col, row, view(term, linesAbove).service, decckm);
  } catch (error) {
    if (error instanceof Loops) {
      return "loops";
    }
    throw error;
  }
}

function terminal(scrollback: number, setup: string): Terminal {
  const term = new Terminal({ cols: COLS, rows: ROWS, scrollback, allowProposedApi: true });
  (term as unknown as { _core: { writeSync(data: string): void } })._core.writeSync(setup);
  return term;
}

describe("move to cell", () => {
  it("is what xterm sends", () => {
    const rows: object[] = [];
    for (const text of SETUPS) {
      for (const alt of [false, true]) {
        for (const scrollback of [0, 1000]) {
          for (const decckm of [false, true]) {
            const setup = `${alt ? ALT : ""}${decckm ? DECCKM : ""}${text}`;
            const term = terminal(scrollback, setup);
            for (let row = 0; row < ROWS; row++) {
              for (let col = 0; col < COLS; col++) {
                const sent = click(term, col, row, decckm, false);
                const onRing = click(term, col, row, decckm, true);
                const loops = sent === "loops";
                rows.push({
                  cols: COLS,
                  rows: ROWS,
                  scrollback,
                  setup: hex(setup),
                  target: [col, row],
                  bytes: loops || sent === "" ? null : hex(sent),
                  ...(loops ? { xtermLoops: true } : {}),
                  ...(onRing !== sent ? { ringDependent: true } : {}),
                });
              }
            }
            term.dispose();
          }
        }
      }
    }
    const marked = (key: string): number => rows.filter((row) => key in row).length;
    expect(marked("xtermLoops"), "the walks that never end are covered").toBeGreaterThan(0);
    expect(marked("ringDependent"), "a row read above the screen is covered").toBeGreaterThan(0);
    check(fixture("move_to_cell.json"), table({ xterm: XTERM, convertEol: false }, rows));
  });
});
