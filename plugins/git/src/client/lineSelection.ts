import type { GitComparison, GitIndexAction, GitLineRange, GitSnapshot } from "@keepdeck/plugin-api";
import type { FileSource } from "./filePreview";

type Side = GitLineRange["side"];
const sides = ["before", "after"] as const;

export interface LineDraft {
  comparison: GitComparison;
  before: ReadonlySet<number>;
  after: ReadonlySet<number>;
  anchor?: { side: Side; line: number };
}

export type PickLines =
  | { kind: "line"; side: Side; line: number; extend: boolean }
  | { kind: "hunk"; start: number; end: number };

export function lineAction(snapshot: GitSnapshot, source: FileSource, comparison: GitComparison): GitIndexAction | undefined {
  if (!snapshot.repository || source.kind !== "local" || source.view.kind === "conflict" ||
      comparison.scope !== snapshot.scope || comparison.version !== snapshot.version) return;
  const row = snapshot.changes[source.index];
  if (!row || row.detail.kind !== "tracked" || row.detail.movement) return;
  const staged = source.view.kind === "staged";
  if ((staged ? row.staged : row.unstaged) !== "M") return;
  const { head, index, worktreeMode } = row.detail;
  const { before, after, edits } = comparison;
  if ((head.mode !== 0o100644 && head.mode !== 0o100755) || head.mode !== index.mode || head.mode !== worktreeMode ||
      before?.mode !== head.mode || after?.mode !== head.mode || !edits?.length ||
      before.content.kind !== "text" || after.content.kind !== "text") return;
  return staged ? "unstage" : "stage";
}

// Only an explicit review can restore coordinates. Even an EOL change or
// a different edit boundary requires choosing lines on the fresh pair.
export function sameLines(a: GitComparison, b: GitComparison) {
  return sides.every(side => {
    const left = a[side]?.content;
    const right = b[side]?.content;
    return left?.kind === "text" && right?.kind === "text" && left.text === right.text;
  }) && JSON.stringify(a.edits) === JSON.stringify(b.edits);
}

export function pickLines(comparison: GitComparison, draft: LineDraft | undefined, pick: PickLines): LineDraft | undefined {
  const edits = comparison.edits;
  if (!edits) return;
  const next = { before: new Set(draft?.before), after: new Set(draft?.after) };
  let anchor;
  if (pick.kind === "line") {
    const { side, line } = pick;
    const selected = next[side];
    if (pick.extend && draft?.anchor?.side === side) {
      anchor = draft.anchor;
      const start = Math.min(line, anchor.line);
      const end = Math.max(line, anchor.line) + 1;
      for (const edit of edits) {
        const stop = Math.min(end, edit[side] + (side === "before" ? edit.removed : edit.added));
        for (let i = Math.max(start, edit[side]); i < stop; i++) selected.add(i);
      }
    } else if (selected.has(line)) selected.delete(line);
    else {
      selected.add(line);
      anchor = { side, line };
    }
  } else {
    // A partially selected hunk is completed first. A second click clears it.
    const hunk = edits.slice(pick.start, pick.end);
    function visit(change: (side: Side, line: number) => void) {
      for (const edit of hunk) {
        for (const side of sides) {
          const count = side === "before" ? edit.removed : edit.added;
          for (let i = 0; i < count; i++) change(side, edit[side] + i);
        }
      }
    }
    let full = true;
    visit((side, line) => { if (!next[side].has(line)) full = false; });
    visit((side, line) => { if (full) next[side].delete(line); else next[side].add(line); });
  }
  if (next.before.size || next.after.size) return { comparison, ...next, anchor };
}

export function lineRanges(draft: LineDraft) {
  const ranges: GitLineRange[] = [];
  draft.comparison.edits?.forEach((change, edit) => {
    for (const side of sides) {
      const count = side === "before" ? change.removed : change.added;
      const has = (i: number) => draft[side].has(change[side] + i);
      for (let i = 0; i < count;) {
        const start = i++;
        if (!has(start)) continue;
        while (i < count && has(i)) i++;
        ranges.push({ edit, side, start, end: i });
      }
    }
  });
  return ranges;
}
