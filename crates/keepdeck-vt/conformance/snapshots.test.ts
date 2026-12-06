// The diff-run's references: every stream under `tests/conformance/streams`
// run through `@xterm/headless` 5.5 twice, with a snapshot of what a program
// shows at each quiet point, in `tests/conformance/snapshots/<stream>.<ref>.json`:
// - `today`: the pane's options (`convertEol`, `cursorBlink`, the header's
//   scrollback) and Unicode 6, xterm's default;
// - `unicode11`: the same with the Unicode 11 addon active.
// Both answer colour queries and focus requests as the browser terminal does.
// The crate's `diff_run` replays the streams and compares.
//
// With `VT_CAMPAIGN_DIR` set, the streams in that directory are run instead
// and their snapshots written beside them, unchecked.

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { Unicode11Addon } from "@xterm/addon-unicode11";
import { type IBufferCell, type IBufferLine, Terminal } from "@xterm/headless";
import { describe, expect, it } from "vitest";

import { TERMINAL_THEME } from "../../../packages/terminal-kit/src/theme";
import { XTERM, check, fixture, hex } from "./fixture";
import { answerAsBrowser } from "./xterm/browserReplies";

const CAMPAIGN = process.env.VT_CAMPAIGN_DIR;

type Reference = "today" | "unicode11";
const REFERENCES: Reference[] = ["today", "unicode11"];

interface Header {
  cols: number;
  rows: number;
  scrollback: number;
  source: string;
}

type Step = { bytes: string } | { resize: [number, number] } | { quiet: true };

/** The parts of the headless core a snapshot reads. */
interface Core {
  writeSync(data: Uint8Array): void;
  coreService: { isCursorHidden: boolean };
  coreMouseService: { activeEncoding: string };
  unicodeService: { wcwidth(codepoint: number): number };
  _oscLinkService: { getLinkData(id: number): { uri: string } | undefined };
}

/** A cell as `getCell` gives it: xterm's own `CellData`, with its extended
 * attributes. */
interface CellData extends IBufferCell {
  bg: number;
  extended: { underlineColor: number; urlId: number; _ext: number };
  getUnderlineStyle(): number;
}

/** `ExtFlags.UNDERLINE_STYLE`: the bits of the underline style stored. */
const UNDERLINE_STYLE = 0x1c000000;

/** `BgFlags.HAS_EXTENDED`: the cell's extended attributes apply. */
const HAS_EXTENDED = 0x10000000;
/** A colour mode's bits (`Attributes.CM_MASK`), as 0 to 3. */
const MODE_SHIFT = 2 ** 24;

/** `[wrapped, text, exceptions, runs]`: one code point a cell in `text` (a
 * space for an empty cell), trailing spaces cut; the cells that are not one
 * code point one column wide as `[col, code points, width]`, a space in
 * `text`; the style runs as `[col, style]`. */
type Line = [number, string, [number, number[], number][], [number, number][]];

interface Point {
  step: number;
  buffer: "normal" | "alt";
  history: number;
  held: number[];
  cursor: [number, number, number];
  modes: [number, number, string, number, string];
  replies: string;
}

/** Equal values share one index. */
class Table<T> {
  readonly values: T[] = [];
  private readonly indices = new Map<string, number>();

  index(value: T): number {
    const key = JSON.stringify(value);
    let index = this.indices.get(key);
    if (index === undefined) {
      index = this.values.length;
      this.values.push(value);
      this.indices.set(key, index);
    }
    return index;
  }
}

function unhex(text: string): Uint8Array {
  const bytes = new Uint8Array(text.length / 2);
  for (let i = 0; i < bytes.length; i++) {
    bytes[i] = Number.parseInt(text.slice(2 * i, 2 * i + 2), 16);
  }
  return bytes;
}

function isSurrogate(code: number): boolean {
  return code >= 0xd800 && code <= 0xdfff;
}

/** A cell's style: `[fg mode, fg, bg mode, bg, flags, underline style, raw
 * underline colour, link]`. Flags: bold 1, dim 2, italic 4, blink 8, inverse
 * 16, invisible 32, strikethrough 64, overline 128. */
function style(cell: CellData, core: Core): (number | string)[] {
  const flags =
    (cell.isBold() ? 1 : 0) |
    (cell.isDim() ? 2 : 0) |
    (cell.isItalic() ? 4 : 0) |
    (cell.isBlink() ? 8 : 0) |
    (cell.isInverse() ? 16 : 0) |
    (cell.isInvisible() ? 32 : 0) |
    (cell.isStrikethrough() ? 64 : 0) |
    (cell.isOverline() ? 128 : 0);
  const extended = (cell.bg & HAS_EXTENDED) !== 0;
  const urlId = extended ? cell.extended.urlId : 0;
  // xterm reads a linked cell's underline as dashed, the way it draws a
  // link; the style the cell holds is read instead.
  const drawn = cell.getUnderlineStyle();
  const underline = drawn !== 0 && urlId ? (cell.extended._ext & UNDERLINE_STYLE) / 2 ** 26 : drawn;
  const underlineColor = extended && underline !== 0 ? cell.extended.underlineColor : 0;
  const link = urlId ? (core._oscLinkService.getLinkData(urlId)?.uri ?? "") : "";
  return [
    cell.getFgColorMode() / MODE_SHIFT,
    cell.getFgColor(),
    cell.getBgColorMode() / MODE_SHIFT,
    cell.getBgColor(),
    flags,
    underline,
    underlineColor,
    link,
  ];
}

/** Cells `0..cols-1` of `line` (an alternate line may hold more). */
function readLine(
  line: IBufferLine | undefined,
  cols: number,
  core: Core,
  styles: Table<(number | string)[]>,
  seen: Set<number>,
): Line {
  const cell = line?.getCell(0) as CellData | undefined;
  let text = "";
  const exceptions: Line[2] = [];
  const runs: Line[3] = [];
  let last = -1;
  for (let x = 0; x < cols; x++) {
    const got = line?.getCell(x, cell) as CellData | undefined;
    const points = Array.from(got?.getChars() ?? "", (char) => char.codePointAt(0) ?? 0);
    const width = got?.getWidth() ?? 1;
    for (const point of points) {
      if (point >= 0x80) {
        seen.add(point);
      }
    }
    if (width === 1 && points.length <= 1 && !isSurrogate(points[0] ?? 0)) {
      text += points.length ? String.fromCodePoint(points[0]) : " ";
    } else {
      text += " ";
      exceptions.push([x, points, width]);
    }
    const index = got ? styles.index(style(got, core)) : 0;
    if (index !== last) {
      runs.push([x, index]);
      last = index;
    }
  }
  return [line?.isWrapped ? 1 : 0, text.replace(/ +$/, ""), exceptions, runs];
}

/** Runs `steps` through a terminal built as `reference` says, and lays out
 * its snapshots. */
export function snapshots(name: string, header: Header, steps: Step[], reference: Reference): string {
  const term = new Terminal({
    cols: header.cols,
    rows: header.rows,
    scrollback: header.scrollback,
    convertEol: true,
    cursorBlink: true,
    // Headless keeps its buffers behind the proposed API; it changes nothing
    // else.
    allowProposedApi: true,
  });
  if (reference === "unicode11") {
    term.loadAddon(new Unicode11Addon());
    term.unicode.activeVersion = "11";
  }
  answerAsBrowser(term, TERMINAL_THEME);
  const core = (term as unknown as { _core: Core })._core;
  let replies = "";
  term.onData((sent) => (replies += sent));
  const styles = new Table<(number | string)[]>();
  styles.index(style(term.buffer.active.getNullCell() as CellData, core));
  const lines = new Table<Line>();
  const seen = new Set<number>();
  const decoder = new TextDecoder();
  const points: Point[] = [];
  let referenceError: { step: number; message: string } | null = null;
  for (const [index, step] of steps.entries()) {
    if ("bytes" in step) {
      const bytes = unhex(step.bytes);
      for (const char of decoder.decode(bytes, { stream: true })) {
        const point = char.codePointAt(0) ?? 0;
        if (point >= 0x80) {
          seen.add(point);
        }
      }
      try {
        core.writeSync(bytes);
      } catch (error) {
        referenceError = { step: index, message: String(error) };
        break;
      }
    } else if ("resize" in step) {
      const [cols, rows] = step.resize;
      // The browser terminal's `resize` does nothing for the size it has.
      if (cols !== term.cols || rows !== term.rows) {
        term.resize(cols, rows);
      }
    } else {
      const buffer = term.buffer.active;
      const held: number[] = [];
      for (let y = 0; y < buffer.length; y++) {
        held.push(lines.index(readLine(buffer.getLine(y), term.cols, core, styles, seen)));
      }
      const modes = term.modes;
      points.push({
        step: index,
        buffer: buffer.type === "alternate" ? "alt" : "normal",
        history: buffer.length - term.rows,
        held,
        cursor: [buffer.cursorX, buffer.cursorY, core.coreService.isCursorHidden ? 1 : 0],
        modes: [
          modes.applicationCursorKeysMode ? 1 : 0,
          modes.bracketedPasteMode ? 1 : 0,
          modes.mouseTrackingMode,
          modes.sendFocusMode ? 1 : 0,
          core.coreMouseService.activeEncoding,
        ],
        replies: hex(replies),
      });
      replies = "";
    }
  }
  term.dispose();
  const widths = [...seen].sort((a, b) => a - b).map((point) => [point, core.unicodeService.wcwidth(point)]);
  const list = (values: unknown[]): string => values.map((value) => `    ${JSON.stringify(value)}`).join(",\n");
  return [
    "{",
    `  "xterm": ${JSON.stringify(XTERM)},`,
    `  "reference": ${JSON.stringify(reference)},`,
    `  "stream": ${JSON.stringify(name)},`,
    `  "referenceError": ${JSON.stringify(referenceError)},`,
    `  "widths": ${JSON.stringify(widths)},`,
    `  "styles": [\n${list(styles.values)}\n  ],`,
    `  "lines": [\n${list(lines.values)}\n  ],`,
    `  "points": [\n${list(points)}\n  ]`,
    "}",
    "",
  ].join("\n");
}

/** A stream file: its header, then its steps. */
function read(path: string): { header: Header; steps: Step[] } {
  const [first, ...rest] = readFileSync(path, "utf8").split("\n").filter((line) => line.trim() !== "");
  const header = JSON.parse(first) as Header;
  expect(header.scrollback, `${path} has a scrollback`).toBeGreaterThan(0);
  return { header, steps: rest.map((line) => JSON.parse(line) as Step) };
}

function streams(dir: string): string[] {
  return readdirSync(dir)
    .filter((file) => file.endsWith(".jsonl"))
    .map((file) => file.slice(0, -".jsonl".length))
    .sort();
}

if (CAMPAIGN) {
  describe("snapshots of the campaign's streams", () => {
    for (const name of streams(CAMPAIGN)) {
      it(name, () => {
        const { header, steps } = read(join(CAMPAIGN, `${name}.jsonl`));
        for (const reference of REFERENCES) {
          writeFileSync(join(CAMPAIGN, `${name}.${reference}.json`), snapshots(name, header, steps, reference));
        }
      });
    }
  });
} else {
  describe("snapshots of the committed streams", () => {
    const dir = fixture("streams/");
    for (const name of streams(dir.pathname)) {
      it(name, { timeout: 120_000 }, () => {
        const { header, steps } = read(new URL(`${name}.jsonl`, dir).pathname);
        for (const reference of REFERENCES) {
          check(fixture(`snapshots/${name}.${reference}.json`), snapshots(name, header, steps, reference));
        }
      });
    }
  });
}
