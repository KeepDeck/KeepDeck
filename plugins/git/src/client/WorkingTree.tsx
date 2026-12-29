import type { GitChange, GitSnapshot } from "@keepdeck/plugin-api";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { useMemo, useState } from "react";
import { ChangeRow } from "./ChangeRow";
import { gitName } from "./names";

const groups = ["conflict", "unstaged", "staged"] as const;
type Group = typeof groups[number];
const titles = { conflict: "Conflicts", unstaged: "Unstaged", staged: "Staged" };
type Row = { key: string; group: Group } & (
  | { kind: "heading"; count: number }
  | { kind: "file"; change: GitChange; index: number; code: string }
);

function workingRows(changes: readonly GitChange[]): Row[] {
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
  return rows;
}

function displayPath({ path, detail }: GitChange, code: string): string {
  const name = gitName(path);
  const movement = detail.kind === "tracked" ? detail.movement : null;
  return movement?.code === code ? gitName(movement.from) + " → " + name : name;
}

const itemKey = (row: Row) => row.key;
const estimate = (row: Row) => row.kind === "heading" ? 30 : 28;

function renderRow(row: Row, tabIndex: number | undefined) {
  const group = titles[row.group];
  if (row.kind === "heading") {
    return (
      <h3 className="kdg-working-group" tabIndex={tabIndex}>
        {group} <span className="kdg-working-count">{row.count}</span>
      </h3>
    );
  }
  const path = displayPath(row.change, row.code);
  return (
    <ChangeRow group={row.group} label={group} index={row.index} code={row.code} path={path} tabIndex={tabIndex} />
  );
}

export function WorkingTree({ snapshot }: { snapshot: GitSnapshot }) {
  const rows = useMemo(() => workingRows(snapshot.changes), [snapshot.changes]);
  // One Tab stop at the current reading position, even after scrolling
  // far enough for the first row to leave the mounted window.
  const [top, setTop] = useState<string | null>(null);
  if (!rows.length) {
    return <p className="kdg-clean" role="status">{snapshot.repository ? "Working tree clean" : "No changes in this folder"}</p>;
  }
  return (
    <VirtualList
      className="kdg-working"
      role="list"
      ariaLabel={snapshot.repository ? "Working tree" : "Folder changes"}
      spacer={{ as: "ul", className: "kdg-working-list" }}
      item={{ as: "li" }}
      items={rows}
      itemKey={itemKey}
      estimate={estimate}
      onPlace={({ key }) => setTop(key)}
      render={(row) => renderRow(row, row.key === top ? 0 : undefined)}
    />
  );
}
