import type { GitChange, GitLocalView, GitSnapshot } from "@keepdeck/plugin-api";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { useLayoutEffect, useRef, useState } from "react";
import type { OpenFile } from "./filePreview";
import { ChangeRow } from "./ChangeRow";
import { gitName } from "./names";

import { workingRows, type Group, type Row } from "./workingRows";

const titles = { conflict: "Conflicts", unstaged: "Unstaged", staged: "Staged" };

function displayPath({ path, detail }: GitChange, code: string): string {
  const name = gitName(path);
  const movement = detail.kind === "tracked" ? detail.movement : null;
  return movement?.code === code ? gitName(movement.from) + " → " + name : name;
}

const itemKey = (row: Row) => row.key;
const estimate = (row: Row) => row.kind === "heading" ? 30 : 28;

function localView(group: Group): GitLocalView {
  if (group === "conflict") return { kind: "conflict", before: "ours", after: "theirs" };
  return { kind: group === "staged" ? "staged" : "working" };
}

function renderRow(row: Row, tabIndex: number | undefined, snapshot: GitSnapshot, open: OpenFile) {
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
    <ChangeRow group={row.group} label={group} index={row.index} code={row.code} path={path} tabIndex={tabIndex}
      onOpen={() => open({ kind: "local", scope: snapshot.scope, version: snapshot.version,
        path: gitName(row.change.path), key: row.key, index: row.index, view: localView(row.group) })} />
  );
}

export function WorkingTree({ snapshot, open, previewKey }: { snapshot: GitSnapshot; open: OpenFile; previewKey?: string }) {
  const rows = workingRows(snapshot.changes);
  // One Tab stop at the current reading position, even after scrolling
  // far enough for the first row to leave the mounted window.
  const [top, setTop] = useState<string | null>(null);
  const [focus, setFocus] = useState<{ key: string; how: { focusVisible: true } } | null>(null);
  const previous = useRef(previewKey);
  useLayoutEffect(() => {
    const key = previous.current;
    previous.current = previewKey;
    // An insertion can move the selected row outside the mounted window.
    if (key && !previewKey && rows.length) setFocus({ key, how: { focusVisible: true } });
  }, [previewKey, rows.length]);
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
      focusItem={focus}
      onItemFocused={() => setFocus(null)}
      render={(row, index) => (
        <div onKeyDown={event => {
          if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
          const step = event.key === "ArrowDown" ? 1 : -1;
          let next = index + step;
          if (rows[next]?.kind === "heading") next += step;
          if (rows[next]) {
            event.preventDefault();
            setFocus({ key: rows[next].key, how: { focusVisible: true } });
          }
        }}>
          {renderRow(row, row.key === top ? 0 : undefined, snapshot, open)}
        </div>
      )}
    />
  );
}
