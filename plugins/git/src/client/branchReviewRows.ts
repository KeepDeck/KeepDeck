import { langFor, sourceFile, type SourceFile } from "@keepdeck/code-kit";
import type { GitComparison, GitFailure } from "@keepdeck/plugin-api";
import { diffIndex, diffKey, diffRows, type DiffRow } from "@keepdeck/ui-kit/DiffView";
import type { ReviewFile } from "./branchReviewFiles";
import type { ReviewLocation } from "./branchReviewModel";

export type ReviewMode = "inline" | "split";
export type TextDiff = {
  sources: Record<ReviewLocation["side"], SourceFile>;
  lang: string | null;
  rows: DiffRow[];
};
export type FileDiff = { file: ReviewFile; comparison?: GitComparison; failure?: GitFailure; text?: TextDiff };
export type InlineNote = { key: string; location: ReviewLocation };
export type StreamRow = { key: string; file: ReviewFile } & (
  | { kind: "header" }
  | { kind: "placeholder"; height: number; failure?: GitFailure }
  | { kind: "info"; comparison: GitComparison }
  | { kind: "line"; line: DiffRow; text: TextDiff }
  | { kind: "note"; note: InlineNote }
);

export const headingKey = (file: string) => file + "/header";
export const streamRowKey = (row: StreamRow) => row.key;
export const estimateStreamRow = (row: StreamRow) => {
  switch (row.kind) {
    case "header": return 36;
    case "info": return 76;
    case "placeholder": return row.height;
    case "line": return 20;
    case "note": return 92;
  }
};

export function fileDiffs() {
  const models = new WeakMap<GitComparison, { mode: ReviewMode; text?: TextDiff }>();
  return function prepare(comparison: GitComparison, mode: ReviewMode) {
    const cached = models.get(comparison);
    if (cached?.mode === mode) return cached.text;
    const { before, after, edits } = comparison;
    const left = !before ? "" : before.content.kind === "text" ? before.content.text : undefined;
    const right = !after ? "" : after.content.kind === "text" ? after.content.text : undefined;
    let text: TextDiff | undefined;
    if (edits && left !== undefined && right !== undefined && (left || right)) {
      const sources = { before: sourceFile(left), after: sourceFile(right) };
      const rows = diffRows(sources.before, sources.after, edits, mode, new Set());
      const original = typeof before?.path === "string" ? langFor(before.path) : null;
      const updated = typeof after?.path === "string" ? langFor(after.path) : null;
      const lang = left && right && original !== updated ? null : left ? original : updated;
      if (rows) text = { sources, lang, rows };
    }
    models.set(comparison, { mode, text });
    return text;
  };
}

export function streamRows(
  files: readonly ReviewFile[], data: ReadonlyMap<string, Omit<FileDiff, "file" | "text">>,
  closed: (key: string) => boolean, notes: ReadonlyMap<string, InlineNote[]>, estimates: ReadonlyMap<string, number>,
  prepare: (comparison: GitComparison) => TextDiff | undefined,
) {
  const rows: StreamRow[] = [];
  const fileAt = new Map<string, number>();
  const noteAt = new Map<string, number>();
  const lineStart = new Map<string, { first: number; text: TextDiff; withNotes: Map<number, number> }>();
  for (const file of files) {
    const { key } = file;
    fileAt.set(key, rows.length);
    rows.push({ kind: "header", key: headingKey(key), file });
    if (closed(key)) continue;
    const value = data.get(key);
    const comparison = value?.comparison;
    const text = comparison && prepare(comparison);
    if (!comparison) {
      const height = estimates.get(key) ?? 128;
      rows.push({ kind: "placeholder", key: key + "/body/" + height, height, file, failure: value?.failure });
      continue;
    }
    if (!text) {
      rows.push({ kind: "info", key: key + "/body", file, comparison });
      continue;
    }
    const below = new Map<number, InlineNote[]>();
    for (const note of notes.get(key) ?? []) {
      const at = diffIndex(text.rows, note.location.side, note.location.end - 1);
      if (at >= 0) below.set(at, [...(below.get(at) ?? []), note]);
    }
    const withNotes = new Map<number, number>();
    lineStart.set(key, { first: rows.length, text, withNotes });
    text.rows.forEach((line, index) => {
      rows.push({ kind: "line", file, line, text, key: key + "/line/" + diffKey(line) });
      const comments = below.get(index);
      if (!comments?.length) return;
      for (const note of comments) {
        noteAt.set(note.key, rows.length);
        rows.push({ kind: "note", file, note, key: note.key });
      }
      withNotes.set(index, comments.length);
    });
  }
  function lineAt(location: ReviewLocation) {
    const start = lineStart.get(location.file);
    if (!start) return;
    const index = diffIndex(start.text.rows, location.side, location.end - 1);
    if (index < 0) return;
    let displacement = 0;
    for (const [at, count] of start.withNotes) {
      if (at >= index) break;
      displacement += count;
    }
    return start.first + index + displacement;
  }
  return { rows, fileAt, noteAt, lineAt };
}
