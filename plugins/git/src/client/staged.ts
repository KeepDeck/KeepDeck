import type { GitChange, GitIndexChange, GitStage } from "@keepdeck/plugin-api";
import { workingRows } from "./workingRows";

type Staged = Map<string, { head: string; index: string }>;

function entry(stage: GitStage | null) {
  return stage?.mode ? stage.mode + ":" + stage.oid : "";
}

// Compare the staged delta only. A rename is a deletion and an addition,
// regardless of how Git pairs the paths after a partial edit.
export function stagedEntries(changes: readonly GitChange[]) {
  const entries: Staged = new Map();
  for (const row of workingRows(changes)) {
    if (row.group !== "staged" || row.kind !== "file") continue;
    const { path, detail } = row.change;
    if (detail.kind !== "tracked") continue;
    const movement = row.code === "R" || row.code === "C" ? detail.movement : null;
    if (movement?.code === "R") {
      entries.set(JSON.stringify(movement.from), { head: entry(detail.head), index: "" });
    }
    entries.set(JSON.stringify(path), { head: movement ? "" : entry(detail.head), index: entry(detail.index) });
  }
  return entries;
}

export function sameStaged(expected: Staged, current: Staged) {
  if (expected.size !== current.size) return false;
  for (const [path, { head, index }] of expected) {
    const actual = current.get(path);
    if (actual?.head !== head || actual.index !== index) return false;
  }
  return true;
}

export function afterIndexChange(expected: Staged, changes: readonly GitIndexChange[]) {
  const next = new Map(expected);
  for (const { path, before, after } of changes) {
    const key = JSON.stringify(path);
    const previous = next.get(key);
    if (previous && previous.index !== entry(before)) return expected;
    const head = previous?.head ?? entry(before);
    const index = entry(after);
    if (head === index) next.delete(key);
    else next.set(key, { head, index });
  }
  return next;
}
