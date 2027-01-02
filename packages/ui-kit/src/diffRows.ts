import type { SourceFile } from "@keepdeck/code-kit";

export type DiffMode = "hunks" | "inline" | "split" | "file";

/** Ordered edits, in zero-based logical lines. Unchanged context is not
 * included. Either count can be zero (insertion or deletion). */
export interface LineChange {
  before: number;
  removed: number;
  after: number;
  added: number;
}

export interface DiffLine {
  kind: "context" | "change";
  before?: number;
  after?: number;
}

export interface HiddenLines {
  kind: "hidden";
  before: number;
  after: number;
  count: number;
}

export type DiffRow = DiffLine | HiddenLines;

export function diffKey(row: DiffRow) {
  return row.kind === "hidden" ? "gap-" + row.after
    : row.after !== undefined ? "new-" + row.after : "old-" + row.before;
}

function lineCount(source: SourceFile) {
  // A trailing newline ends a Git line, whereas a file viewer also shows
  // a final empty editing line.
  return source.starts.length - Number(source.starts[source.starts.length - 1] === source.text.length);
}

const CONTEXT = 3;

/** Half-open edit ranges whose context touches, independent of folding. */
export function diffHunks(changes: readonly LineChange[]) {
  const hunks: { start: number; end: number }[] = [];
  for (let i = 0; i < changes.length; i++) {
    const previous = changes[i - 1];
    if (!previous || changes[i].before - previous.before - previous.removed > 2 * CONTEXT) {
      hunks.push({ start: i, end: i + 1 });
    } else hunks[hunks.length - 1].end = i + 1;
  }
  return hunks;
}

export function diffRows(
  before: SourceFile, after: SourceFile, changes: readonly LineChange[],
  mode: DiffMode, expanded: ReadonlySet<number>, compact = mode === "hunks",
): DiffRow[] | null {
  const rows: DiffRow[] = [];
  const left = lineCount(before);
  const right = lineCount(after);
  const foldContext = compact && (mode !== "hunks" || changes.length > 0);
  let a = 0;
  let b = 0;
  const context = (length: number, last: boolean) => {
    // Equal line counts alone cannot prove a patch belongs to this pair.
    // Check whole unchanged spans, including omitted context and EOLs.
    if (length && before.text.slice(before.starts[a], before.starts[a + length])
      !== after.text.slice(after.starts[b], after.starts[b + length])) return false;
    const lead = foldContext ? (a || b ? CONTEXT : 0) : length;
    const tail = last ? 0 : CONTEXT;
    const skip = length - lead - tail;
    for (let n = 0; n < length;) {
      if (n === lead && skip > 0 && !expanded.has(b)) {
        rows.push({ kind: "hidden", before: a, after: b, count: skip });
        n += skip;
        a += skip;
        b += skip;
      } else {
        rows.push({ kind: "context", before: a++, after: b++ });
        n++;
      }
    }
    return true;
  };
  for (const change of changes) {
    const { before, after, removed, added } = change;
    if (![before, after, removed, added].every((n) => Number.isSafeInteger(n) && n >= 0)
      || before < a || before - a !== after - b || removed + added === 0
      || before + removed > left || after + added > right) return null;
    if (!context(before - a, false)) return null;
    if (mode === "split") {
      for (let i = 0; i < Math.max(removed, added); i++) {
        rows.push({ kind: "change", before: i < removed ? a++ : undefined, after: i < added ? b++ : undefined });
      }
    } else {
      for (let i = 0; i < removed; i++) {
        if (mode !== "file") rows.push({ kind: "change", before: a });
        a++;
      }
      for (let i = 0; i < added; i++) rows.push({ kind: "change", after: b++ });
    }
  }
  if (left - a !== right - b) return null;
  if (!context(left - a, true)) return null;
  return rows;
}

/** Find even a line inside a collapsed region. The caller reveals that
 * region first, then scrolls to the line in the new layout. */
export function diffIndex(rows: readonly DiffRow[], side: "before" | "after", line: number) {
  return rows.findIndex((row) => {
    const first = row[side];
    return first !== undefined && (row.kind === "hidden" ? line >= first && line < first + row.count : line === first);
  });
}
