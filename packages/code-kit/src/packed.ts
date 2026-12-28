import { isJsonRecord } from "@keepdeck/plugin-api";
import type { LineTokens, ThemedTokenLike, Token } from "./tokens";

type Style = Omit<Token, "text">;
const MAX_STYLES = 512;
const STRIDE = 3;

/** Only styles cross the worker boundary. Offsets are absolute UTF-16
 * positions in the original string. Rows index triples, with a sentinel. */
export interface PackedLines {
  version: 1;
  length: number;
  rows: Uint32Array<ArrayBuffer>;
  runs: Uint32Array<ArrayBuffer>;
  palette: Style[];
}

/** Keep source boundaries on the reader's side. A bad worker range must
 * never substitute, drop or reorder source characters. */
export function indexSource(text: string): Uint32Array {
  const starts = [0];
  for (let i = text.indexOf("\n"); i !== -1; i = text.indexOf("\n", i + 1)) {
    starts.push(i + 1);
  }
  return Uint32Array.from(starts);
}

function lineEnd(text: string, lf: number): number {
  return lf < text.length && text.charCodeAt(lf - 1) === 13 ? lf - 1 : lf;
}

function splitsPair(text: string, at: number): boolean {
  const unit = text.charCodeAt(at);
  if (unit < 0xdc00 || unit > 0xdfff) return false;
  const before = text.charCodeAt(at - 1);
  return before >= 0xd800 && before <= 0xdbff;
}

/** One forward pass over sorted style ranges. Skip unstyled gaps and
 * intersect multiline spans with each line's content, excluding CRLF. */
export class RangeBuilder {
  private readonly rows = [0];
  private readonly runs: number[] = [];
  private readonly palette: Style[] = [];
  private readonly ids = new Map<string, number>();
  private lf: number;
  private cursor = 0;

  constructor(private readonly text: string) {
    this.lf = text.indexOf("\n");
  }

  private advance(): void {
    this.rows.push(this.runs.length / STRIDE);
    this.lf = this.text.indexOf("\n", this.lf + 1);
  }

  add(from: number, to: number, style: Style): void {
    if (!Number.isInteger(from) || !Number.isInteger(to) || from < this.cursor ||
        from > to || to > this.text.length || splitsPair(this.text, from) || splitsPair(this.text, to)) {
      throw new Error("Invalid highlight range");
    }
    this.cursor = to;
    if (from === to || (!style.color && !style.italic)) return;
    const key = (style.color ?? "") + (style.italic ? "i" : "");
    let id = this.ids.get(key);
    if (id === undefined) {
      id = this.palette.length;
      if (id >= MAX_STYLES) throw new Error("Too many highlight styles");
      this.ids.set(key, id);
      this.palette.push({
        ...(style.color ? { color: style.color } : {}),
        ...(style.italic ? { italic: true } : {}),
      });
    }
    while (this.lf !== -1 && this.lf < from) this.advance();
    while (from < to) {
      const end = this.lf === -1 ? to : Math.min(to, lineEnd(this.text, this.lf));
      if (from < end) this.runs.push(from, end, id);
      if (this.lf === -1 || this.lf >= to) break;
      from = this.lf + 1;
      this.advance();
    }
  }

  finish(): PackedLines {
    while (this.lf !== -1) this.advance();
    this.rows.push(this.runs.length / STRIDE);
    return {
      version: 1, length: this.text.length, palette: this.palette,
      rows: Uint32Array.from(this.rows), runs: Uint32Array.from(this.runs),
    };
  }
}

/** Validate each Shiki line against the original text before writing any
 * colors for it. No intermediate token arrays or reconstructed strings. */
export function packThemed(text: string, lines: readonly (readonly ThemedTokenLike[])[]): PackedLines {
  const builder = new RangeBuilder(text);
  let start = 0;
  for (const line of lines) {
    const lf = text.indexOf("\n", start);
    const end = lf === -1 ? text.length : lineEnd(text, lf);
    let at = start;
    const matches = line.every(({ content }) => {
      if (at + content.length > end || !text.startsWith(content, at)) return false;
      at += content.length;
      return true;
    });
    if (matches && at === end) {
      at = start;
      for (const { content, color, fontStyle } of line) {
        const to = at + content.length;
        builder.add(at, to, { color, italic: ((fontStyle ?? 0) & 1) !== 0 });
        at = to;
      }
    }
    if (lf === -1) break;
    start = lf + 1;
  }
  return builder.finish();
}

function isStyle(value: unknown): value is Style {
  return isJsonRecord(value) &&
    (value.color === undefined || (typeof value.color === "string" &&
      /^#(?:[\da-f]{3}|[\da-f]{4}|[\da-f]{6}|[\da-f]{8})$/i.test(value.color))) &&
    (value.italic === undefined || typeof value.italic === "boolean");
}

/** Bounded work on receipt, regardless of the number of source lines. */
export function isPackedLines(value: unknown): value is PackedLines {
  if (!isJsonRecord(value) || value.version !== 1) return false;
  const { length, rows, runs, palette } = value;
  return typeof length === "number" && Number.isSafeInteger(length) && length >= 0 &&
    rows instanceof Uint32Array && rows.length >= 2 && rows.length <= length + 2 &&
    runs instanceof Uint32Array && runs.length % STRIDE === 0 && runs.length <= length * STRIDE &&
    rows[0] === 0 && rows[rows.length - 1] === runs.length / STRIDE &&
    Array.isArray(palette) && palette.length <= MAX_STYLES && palette.every(isStyle);
}

/** Decode the requested row only. A bad row loses its colors, never its text. */
export function readLine(text: string, packed: PackedLines, index: number, starts: Uint32Array): LineTokens {
  const start = starts[index];
  if (start === undefined) return [];
  const end = index + 1 < starts.length ? lineEnd(text, starts[index + 1] - 1) : text.length;
  if (start === end) return [];
  const plain = () => [{ text: text.slice(start, end) }];
  const { rows, runs, palette } = packed;
  const first = rows[index];
  const stop = rows[index + 1];
  if (first >= stop || stop > runs.length / STRIDE || stop - first > end - start) return plain();
  const tokens: LineTokens = [];
  let cursor = start;
  for (let i = first * STRIDE; i < stop * STRIDE; i += STRIDE) {
    const from = runs[i], to = runs[i + 1], style = palette[runs[i + 2]];
    if (!style || from < cursor || from >= to || to > end ||
        splitsPair(text, from) || splitsPair(text, to)) return plain();
    if (from > cursor) tokens.push({ text: text.slice(cursor, from) });
    tokens.push({ ...style, text: text.slice(from, to) });
    cursor = to;
  }
  if (cursor < end) tokens.push({ text: text.slice(cursor, end) });
  return tokens;
}

/** A view over one immutable source. Decoding costs only the requested row. */
export interface HighlightedDocument {
  readonly lineCount: number;
  line(index: number): LineTokens;
}

export function highlightedDocument(
  text: string, starts: Uint32Array, packed: PackedLines,
): HighlightedDocument | null {
  if (packed.length !== text.length || packed.rows.length !== starts.length + 1) return null;
  return {
    lineCount: starts.length,
    line: (index) => readLine(text, packed, index, starts),
  };
}
