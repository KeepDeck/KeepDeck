import type { SourceFile } from "@keepdeck/code-kit";

export interface SourceSelection {
  source: SourceFile;
  side: "before" | "after";
  anchor: number;
  focus: number;
}

export function selectedText({ source, anchor, focus }: SourceSelection) {
  return source.text.slice(Math.min(anchor, focus), Math.max(anchor, focus));
}

export function rowFor(source: SourceFile, offset: number) {
  let lo = 0;
  let hi = source.starts.length;
  while (lo + 1 < hi) {
    const mid = (lo + hi) >>> 1;
    if (source.starts[mid] <= offset) lo = mid;
    else hi = mid;
  }
  return lo;
}

const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });
const words = new Intl.Segmenter(undefined, { granularity: "word" });

/** DOM ranges use UTF-16 offsets, including positions inside a cluster. */
export function clusterAt(text: string, offset: number) {
  return graphemes.segment(text).containing(offset);
}

export function clusterStart(text: string, offset: number) {
  return clusterAt(text, offset)?.index ?? text.length;
}

export function selectWord(source: SourceFile, offset: number) {
  const row = rowFor(source, offset);
  const start = source.starts[row];
  const word = words.segment(source.line(row)).containing(offset - start);
  if (!word) return { anchor: offset, focus: offset };
  return { anchor: start + word.index, focus: start + word.index + word.segment.length };
}

/** All offsets address the original string. Skip CRLF as a single step,
 * and never split an emoji or a combining sequence at the keyboard. */
export function moveCaret(source: SourceFile, offset: number, key: string, page: number, command: boolean) {
  const row = rowFor(source, offset);
  const column = offset - source.starts[row];
  const last = source.starts.length - 1;
  if (key === "Home" || (command && key === "ArrowLeft")) return source.starts[row];
  if (key === "End" || (command && key === "ArrowRight")) return source.end(row);
  if (key === "ArrowLeft") {
    if (!column) return row ? source.end(row - 1) : 0;
    const prev = graphemes.segment(source.line(row)).containing(column - 1);
    return source.starts[row] + (prev?.index ?? 0);
  }
  if (key === "ArrowRight") {
    const next = graphemes.segment(source.line(row)).containing(column);
    return next ? source.starts[row] + next.index + next.segment.length
      : source.starts[row + 1] ?? source.text.length;
  }
  if (!["ArrowUp", "ArrowDown", "PageUp", "PageDown"].includes(key)) return null;
  const up = key.endsWith("Up");
  if (command) return up ? 0 : source.text.length;
  const step = key.startsWith("Page") ? page : 1;
  const to = row + (up ? -step : step);
  if (to < 0) return 0;
  if (to > last) return source.text.length;
  return source.starts[to] + clusterStart(source.line(to), column);
}

export function findText(source: SourceFile, query: string, from: number, backwards: boolean) {
  if (!query) return null;
  const text = source.text;
  let match = backwards ? (from > 0 ? text.lastIndexOf(query, from - 1) : -1) : text.indexOf(query, from);
  if (match < 0) match = backwards ? text.lastIndexOf(query) : text.indexOf(query);
  return match < 0 ? null : { anchor: match, focus: match + query.length };
}
