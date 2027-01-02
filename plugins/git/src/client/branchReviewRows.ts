import { langFor, sourceFile, type SourceFile } from "@keepdeck/code-kit";
import type { GitComparison, GitFailure } from "@keepdeck/plugin-api";
import { diffKey, diffRows, type DiffRow } from "@keepdeck/ui-kit/DiffView";
import type { ReviewFile } from "./branchReviewFiles";
import { sameLocation, type ReviewLocation } from "./branchReviewModel";
import { estimateThreadPart, type ThreadPart } from "./branchReviewThreadRows";

export type ReviewMode = "inline" | "split";
type Side = ReviewLocation["side"];
type TextDiff = {
  sources: Record<Side, SourceFile>;
  lang: string | null;
  rows: DiffRow[];
};
type FileData = { comparison?: GitComparison; failure?: GitFailure };
/** `parts` are the rows an open thread has under its first comment. */
export type InlineNote = { key: string; location: ReviewLocation; parts?: readonly ThreadPart[] };
type Range = { first: number; end: number };
type OpenContext = ReadonlyMap<number, readonly Range[]>;
export type ReviewContext = ReadonlyMap<string, OpenContext>;

type FileRow =
  | { kind: "line"; line: Extract<DiffRow, { kind: "context" | "change" }>; text: TextDiff }
  | { kind: "note"; note: InlineNote }
  | { kind: "part"; note: InlineNote; part: ThreadPart }
  | { kind: "gap"; gap: number; before: number; after: number; count: number; total: number;
      up: boolean; down: boolean; reset: boolean };
export type StreamRow = { key: string; file: ReviewFile } & (
  | FileRow
  | { kind: "header" }
  | { kind: "placeholder"; height: number; failure?: GitFailure }
  | { kind: "info"; comparison: GitComparison }
);
export type ContextRow = Extract<StreamRow, { kind: "gap" }>;
export type ContextAction = "up" | "down" | "all" | "less";
export const contextStep = 20;
const noNotes: readonly InlineNote[] = [];

// Message bodies and thread status can change without moving any notes.
// Keep the row layout stable as long as its keys and anchors are the same.
export function rememberInlineNotes() {
  let latest: ReadonlyMap<string, readonly InlineNote[]> | undefined;
  let retained: ReadonlyMap<string, readonly InlineNote[]> = new Map();
  return (notes: ReadonlyMap<string, readonly InlineNote[]>) => {
    if (notes === latest) return retained;
    latest = notes;
    const next = new Map<string, readonly InlineNote[]>();
    let unchanged = notes.size === retained.size;
    for (const [file, entries] of notes) {
      const old = retained.get(file);
      if (old && old.length === entries.length && (old === entries || entries.every((note, i) =>
        note.key === old[i].key && note.parts === old[i].parts && sameLocation(note.location, old[i].location)))) next.set(file, old);
      else {
        unchanged = false;
        next.set(file, entries);
      }
    }
    if (!unchanged) retained = next;
    return retained;
  };
}

export const headingKey = (file: string) => file + "/header";
export const streamRowKey = (row: StreamRow) => row.key;
export const estimateStreamRow = (row: StreamRow) => {
  switch (row.kind) {
    case "header": return 36;
    case "info": return 76;
    case "placeholder": return row.height;
    case "line": return 20;
    case "gap": return 30;
    case "note": return 92;
    case "part": return estimateThreadPart(row.part);
  }
};

function mergeRanges(left: readonly Range[], right: readonly Range[]) {
  const ranges: Range[] = [];
  let i = 0;
  let j = 0;
  while (i < left.length || j < right.length) {
    const next = j === right.length || (i < left.length && left[i].first <= right[j].first) ? left[i++] : right[j++];
    const last = ranges[ranges.length - 1];
    if (last && last.end >= next.first) last.end = Math.max(last.end, next.end);
    else ranges.push({ ...next });
  }
  return ranges;
}

export function changeContext(previous: ReviewContext, row: ContextRow, action: ContextAction): ReviewContext {
  const file = row.file.key;
  const opened = new Map(previous.get(file));
  if (action === "less") opened.delete(row.gap);
  else {
    const end = row.after + row.count;
    const range = {
      first: action === "up" ? Math.max(row.after, end - contextStep) : row.after,
      end: action === "down" ? Math.min(end, row.after + contextStep) : end,
    };
    opened.set(row.gap, mergeRanges(opened.get(row.gap) ?? [], [range]));
  }
  const next = new Map(previous);
  if (opened.size) next.set(file, opened);
  else next.delete(file);
  return next;
}

// Build the union of note ranges on a side in source order using line
// numbers as buckets. Overlapping ranges visit each source line at most once.
function noteCoverage(notes: readonly InlineNote[], side: Side, length: number) {
  const starts = new Map<number, number>();
  let first = length;
  let end = 0;
  for (const { location } of notes) {
    if (location.side !== side || location.first < 0 || location.first >= location.end || location.end > length) continue;
    first = Math.min(first, location.first);
    end = Math.max(end, location.end);
    starts.set(location.first, Math.max(starts.get(location.first) ?? 0, location.end));
  }
  const ranges: Range[] = [];
  for (let line = first; line < end; line++) {
    let edge = starts.get(line);
    if (edge === undefined) continue;
    const start = line;
    while (++line <= edge) edge = Math.max(edge, starts.get(line) ?? 0);
    ranges.push({ first: start, end: edge });
    line--;
  }
  return ranges;
}

function contextPins(text: TextDiff, notes: readonly InlineNote[]) {
  const pins = new Map<number, Range[]>();
  if (!notes.length) return pins;
  const coverage = {
    before: noteCoverage(notes, "before", text.sources.before.starts.length),
    after: noteCoverage(notes, "after", text.sources.after.starts.length),
  };
  const cursors = { before: 0, after: 0 };
  function intersect(side: Side, first: number, count: number, after: number) {
    const ranges = coverage[side];
    const end = first + count;
    while (cursors[side] < ranges.length && ranges[cursors[side]].end <= first) cursors[side]++;
    const result: Range[] = [];
    for (let i = cursors[side]; i < ranges.length && ranges[i].first < end; i++) {
      result.push({
        first: after + Math.max(first, ranges[i].first) - first,
        end: after + Math.min(end, ranges[i].end) - first,
      });
    }
    return result;
  }
  for (const row of text.rows) if (row.kind === "hidden") {
    const ranges = mergeRanges(intersect("before", row.before, row.count, row.after),
      intersect("after", row.after, row.count, row.after));
    if (ranges.length) pins.set(row.after, ranges);
  }
  return pins;
}

type Span = Range & { index: number; hidden: boolean };
type FileLayout = ReturnType<typeof fileRows>;

function spanAt(spans: readonly Span[], line: number) {
  let lo = 0;
  let hi = spans.length;
  while (lo < hi) {
    const middle = lo + Math.floor((hi - lo) / 2);
    const span = spans[middle];
    if (line < span.first) hi = middle;
    else if (line >= span.end) lo = middle + 1;
    else return span.index + (span.hidden ? 0 : line - span.first);
  }
}

function fileRows(file: ReviewFile, text: TextDiff, notes: readonly InlineNote[],
  pins: ReadonlyMap<number, readonly Range[]>, opened?: OpenContext) {
  const code: (Extract<StreamRow, { kind: "line" | "gap" }>)[] = [];
  const endpoints: Record<Side, Map<number, number>> = { before: new Map(), after: new Map() };
  for (const { location } of notes) endpoints[location.side].set(location.end - 1, -1);

  function addLine(line: Extract<DiffRow, { kind: "context" | "change" }>) {
    const { before, after } = line;
    if (before !== undefined && endpoints.before.has(before)) endpoints.before.set(before, code.length);
    if (after !== undefined && endpoints.after.has(after)) endpoints.after.set(after, code.length);
    code.push({ kind: "line", file, line, text, key: file.key + "/line/" + diffKey(line) });
  }

  for (const [index, row] of text.rows.entries()) {
    if (row.kind !== "hidden") {
      addLine(row);
      continue;
    }
    const expanded = opened?.get(row.after) ?? [];
    const ranges = mergeRanges(pins.get(row.after) ?? [], expanded);
    const gapEnd = row.after + row.count;
    let next = row.after;
    let part = 0;
    const addGap = (end: number) => {
      const count = end - next;
      code.push({ kind: "gap", file, key: file.key + "/gap/" + row.after + "/" + part,
        before: row.before + next - row.after, after: next, count, total: row.count, gap: row.after,
        up: count > contextStep && (end < gapEnd || index < text.rows.length - 1),
        down: count > contextStep && (next > row.after || index > 0),
        reset: part === 0 && expanded.length > 0 });
      part++;
    };
    for (const { first, end } of ranges) {
      if (first > next) addGap(first);
      for (let line = first; line < end; line++) addLine({ kind: "context", before: row.before + line - row.after, after: line });
      next = end;
    }
    if (next < gapEnd || (part === 0 && expanded.length > 0)) addGap(gapEnd);
  }

  const below = new Map<number, InlineNote[]>();
  for (const note of notes) {
    const { location } = note;
    const at = endpoints[location.side].get(location.end - 1);
    if (at === undefined || at < 0) continue;
    const list = below.get(at);
    if (list) list.push(note);
    else below.set(at, [note]);
  }

  const rows: StreamRow[] = [];
  const spots: Record<Side, Span[]> = { before: [], after: [] };
  const noteAt = new Map<string, number>();
  function addSpot(side: Side, first: number | undefined, hidden: boolean, count: number) {
    if (first === undefined || count === 0) return;
    const spans = spots[side];
    const last = spans[spans.length - 1];
    if (!hidden && last && !last.hidden && last.end === first && last.index + last.end - last.first === rows.length) {
      last.end++;
    } else spans.push({ first, end: first + count, index: rows.length, hidden });
  }

  code.forEach((row, i) => {
    const line = row.kind === "line" ? row.line : row;
    const hidden = row.kind === "gap";
    addSpot("before", line.before, hidden, hidden ? row.count : 1);
    addSpot("after", line.after, hidden, hidden ? row.count : 1);
    rows.push(row);
    for (const note of below.get(i) ?? []) {
      noteAt.set(note.key, rows.length);
      rows.push({ kind: "note", key: note.key, file, note });
      for (const part of note.parts ?? []) {
        noteAt.set(part.key, rows.length);
        rows.push({ kind: "part", key: part.key, file, note, part });
      }
    }
  });
  return { rows, noteAt, spots };
}

function textDiff(comparison: GitComparison, mode: ReviewMode): TextDiff | undefined {
  const { before, after, edits } = comparison;
  const left = !before ? "" : before.content.kind === "text" ? before.content.text : undefined;
  const right = !after ? "" : after.content.kind === "text" ? after.content.text : undefined;
  if (!edits || left === undefined || right === undefined || (!left && !right)) return;
  const sources = { before: sourceFile(left), after: sourceFile(right) };
  const rows = diffRows(sources.before, sources.after, edits, mode, new Set(), true);
  if (!rows) return;
  const original = typeof before?.path === "string" ? langFor(before.path) : null;
  const updated = typeof after?.path === "string" ? langFor(after.path) : null;
  const lang = left && right && original !== updated ? null : left ? original : updated;
  return { sources, lang, rows };
}

export function fileDiffs() {
  const models = new WeakMap<GitComparison, {
    mode: ReviewMode; text?: TextDiff;
    view?: { file: ReviewFile; notes: readonly InlineNote[]; opened?: OpenContext;
      pins: ReturnType<typeof contextPins>; layout: FileLayout };
  }>();
  return function prepare(file: ReviewFile, comparison: GitComparison, mode: ReviewMode, notes: readonly InlineNote[], opened?: OpenContext) {
    let cached = models.get(comparison);
    if (!cached || cached.mode !== mode) {
      cached = { mode, text: textDiff(comparison, mode) };
      models.set(comparison, cached);
    }
    if (!cached.text) return;
    const view = cached.view;
    const sameNotes = view && notes === view.notes;
    if (sameNotes && view.file === file && view.opened === opened) return view.layout;
    const pins = sameNotes ? view.pins : contextPins(cached.text, notes);
    const layout = fileRows(file, cached.text, notes, pins, opened);
    cached.view = { file, notes, opened, pins, layout };
    return layout;
  };
}

export function streamRows(
  files: readonly ReviewFile[], data: ReadonlyMap<string, FileData>,
  closed: (key: string) => boolean, notes: ReadonlyMap<string, readonly InlineNote[]>, estimates: ReadonlyMap<string, number>,
  prepare: (file: ReviewFile, comparison: GitComparison, notes: readonly InlineNote[]) => FileLayout | undefined,
) {
  const rows: StreamRow[] = [];
  const fileAt = new Map<string, Range>();
  const noteAt = new Map<string, number>();
  const gapAt = new Map<string, number>();
  const lineStart = new Map<string, { first: number; spots: Record<Side, Span[]> }>();
  let previous: Range | undefined;
  for (const file of files) {
    const { key } = file;
    if (previous) previous.end = rows.length;
    previous = { first: rows.length, end: rows.length };
    fileAt.set(key, previous);
    rows.push({ kind: "header", key: headingKey(key), file });
    if (closed(key)) continue;
    const value = data.get(key);
    const comparison = value?.comparison;
    if (!comparison) {
      const height = estimates.get(key) ?? 128;
      rows.push({ kind: "placeholder", key: key + "/body/" + height, height, file, failure: value?.failure });
      continue;
    }
    const layout = prepare(file, comparison, notes.get(key) ?? noNotes);
    if (!layout) {
      rows.push({ kind: "info", key: key + "/body", file, comparison });
      continue;
    }
    const first = rows.length;
    lineStart.set(key, { first, spots: layout.spots });
    for (const [note, offset] of layout.noteAt) noteAt.set(note, first + offset);
    for (const row of layout.rows) {
      if (row.kind === "gap") gapAt.set(row.key, rows.length);
      rows.push(row);
    }
  }
  if (previous) previous.end = rows.length;
  function lineAt(location: ReviewLocation) {
    const start = lineStart.get(location.file);
    if (!start) return;
    const index = spanAt(start.spots[location.side], location.end - 1);
    if (index !== undefined) return start.first + index;
  }
  return { rows, fileAt, noteAt, gapAt, lineAt };
}
