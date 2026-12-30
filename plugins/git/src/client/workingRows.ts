import type { GitChange, GitName } from "@keepdeck/plugin-api";

const groups = ["conflict", "resolved", "unstaged", "staged"] as const;
export type Group = typeof groups[number];
export type Row = { key: string; group: Group } & (
  | { kind: "heading"; count: number }
  | { kind: "unchanged"; path: GitName }
  | { kind: "file"; change: GitChange; index: number; code: string }
);

// Rendering and following the open file use the exact same row identity.
const grouped = new WeakMap<readonly GitChange[], Row[]>();

// Staged is the last group. Reuse the list's classification, including
// the distinction between unmerged rows and regular index changes.
export function hasStaged(changes: readonly GitChange[]) {
  const rows = workingRows(changes);
  return rows[rows.length - 1]?.group === "staged";
}

export function workingRows(changes: readonly GitChange[], resolved?: readonly GitName[]): Row[] {
  // The shared cache is for the original status rows. Resolution evidence
  // can change independently and is memoized with the snapshot in the view.
  const existing = !resolved?.length && grouped.get(changes);
  if (existing) return existing;
  const remaining = resolved?.length ? new Map(resolved.map(path => [JSON.stringify(path), path])) : undefined;
  const files: Record<Group, Row[]> = { conflict: [], resolved: [], unstaged: [], staged: [] };
  changes.forEach((change, index) => {
    const { staged, unstaged, detail } = change;
    // The service addresses a row by its original index. The virtual list
    // needs a separate identity that survives insertions and distinguishes MM.
    const path = JSON.stringify(change.path);
    const id = detail.kind + ":" + path;
    function add(side: Group, code: string) {
      const key = side + ":" + id;
      let group = side;
      // A rename includes the deletion of its source. A copy leaves it intact.
      // Keep the staged key so an open diff follows the row across refreshes.
      if (side === "staged" && remaining) {
        const renamed = code === "R" && detail.kind === "tracked" && detail.movement?.code === "R"
          && remaining.delete(JSON.stringify(detail.movement.from));
        if (remaining.delete(path) || renamed) group = "resolved";
      }
      files[group].push({ kind: "file", key, group, code, index, change });
    }
    if (detail.kind === "unmerged") {
      remaining?.delete(path);
      add("conflict", staged + unstaged);
    } else if (detail.kind === "untracked") {
      add("unstaged", "?");
    } else {
      if (unstaged !== ".") add("unstaged", unstaged);
      if (staged !== ".") add("staged", staged);
    }
  });

  // Keeping our version can remove a path from status altogether. There
  // is no snapshot index or staged diff to open for such a resolution.
  if (remaining) for (const [id, path] of remaining) {
    files.resolved.push({ key: "resolved:" + id, kind: "unchanged", group: "resolved", path });
  }

  const rows: Row[] = [];
  for (const group of groups) {
    const count = files[group].length;
    if (!count) continue;
    rows.push({ kind: "heading", key: group, group, count });
    for (const file of files[group]) rows.push(file);
  }
  if (!remaining) grouped.set(changes, rows);
  return rows;
}
