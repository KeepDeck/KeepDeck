import type { GitChange } from "@keepdeck/plugin-api";

const groups = ["conflict", "unstaged", "staged"] as const;
export type Group = typeof groups[number];
export type Row = { key: string; group: Group } & (
  | { kind: "heading"; count: number }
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

export function workingRows(changes: readonly GitChange[]): Row[] {
  const existing = grouped.get(changes);
  if (existing) return existing;
  const files: Record<Group, Row[]> = { conflict: [], unstaged: [], staged: [] };
  changes.forEach((change, index) => {
    const { staged, unstaged, detail } = change;
    // The service addresses a row by its original index. The virtual list
    // needs a separate identity that survives insertions and distinguishes MM.
    const id = detail.kind + ":" + JSON.stringify(change.path);
    function add(group: Group, code: string) {
      files[group].push({ kind: "file", key: group + ":" + id, group, code, index, change });
    }
    if (detail.kind === "unmerged") {
      add("conflict", staged + unstaged);
    } else if (detail.kind === "untracked") {
      add("unstaged", "?");
    } else {
      if (unstaged !== ".") add("unstaged", unstaged);
      if (staged !== ".") add("staged", staged);
    }
  });

  const rows: Row[] = [];
  for (const group of groups) {
    const count = files[group].length;
    if (!count) continue;
    rows.push({ kind: "heading", key: group, group, count });
    for (const file of files[group]) rows.push(file);
  }
  grouped.set(changes, rows);
  return rows;
}
