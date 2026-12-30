import type { GitChange, GitLocalView, GitSnapshot } from "@keepdeck/plugin-api";
import { PlusIcon } from "@keepdeck/ui-kit";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { OpenFile } from "./filePreview";
import { ChangeRow } from "./ChangeRow";
import { FileSteps, type FileNavigation } from "./FileSteps";
import { gitName, submoduleNotice } from "./names";
import type { Session } from "./session";
import { workingRows, type Group, type Row } from "./workingRows";
import "./workingTree.css";

const titles = { conflict: "Conflicts", resolved: "Resolved", unstaged: "Unstaged", staged: "Staged" };

function displayPath({ path, detail }: GitChange, code: string): string {
  const name = gitName(path);
  const movement = detail.kind === "tracked" ? detail.movement : null;
  return movement?.code === code ? gitName(movement.from) + " → " + name : name;
}

const itemKey = (row: Row) => row.key;
const estimate = (row: Row) => row.kind === "heading" ? 30 : 28;

function localView(group: Group): GitLocalView {
  if (group === "conflict") return { kind: "conflict", before: "ours", after: "theirs" };
  return { kind: group === "staged" || group === "resolved" ? "staged" : "working" };
}

function adjacent(rows: Row[], index: number, step: 1 | -1, diffOnly = false) {
  for (let next = index + step; rows[next]; next += step) {
    const row = rows[next];
    if (row.kind === "file" || (!diffOnly && row.kind === "unchanged")) return row;
  }
}

type FileRow = Extract<Row, { kind: "file" }>;

export function firstStaged(snapshot: GitSnapshot) {
  const row = workingRows(snapshot.changes).find(item => item.kind === "file" && item.group === "staged");
  return row?.kind === "file" ? sourceFor(snapshot, row) : undefined;
}

function sourceFor(snapshot: GitSnapshot, row: FileRow) {
  return { kind: "local" as const, scope: snapshot.scope, version: snapshot.version,
    path: gitName(row.change.path), key: row.key, index: row.index, view: localView(row.group) };
}

interface Props {
  stagedOnly?: boolean;
  snapshot: GitSnapshot;
  open: OpenFile;
  navigation?: FileNavigation;
  tipJump: number;
  changeIndex: Session["changeIndex"];
  indexDisabled: boolean;
}

export function WorkingTree({ snapshot, open, navigation, tipJump, changeIndex, indexDisabled, stagedOnly }: Props) {
  const rows = useMemo(() => {
    const all = workingRows(snapshot.changes, snapshot.repository?.resolved);
    return stagedOnly ? all.filter(row => row.group === "staged") : all;
  }, [snapshot.changes, snapshot.repository?.resolved, stagedOnly]);
  const previewKey = navigation?.source.kind === "local" ? navigation.source.key : undefined;
  const selected = useMemo(() => previewKey ? rows.findIndex(row => row.key === previewKey) : -1, [rows, previewKey]);
  function show(row: FileRow) {
    open(sourceFor(snapshot, row));
  }
  const neighbors = useMemo(() => selected < 0 ? undefined : {
    previous: adjacent(rows, selected, -1, true), next: adjacent(rows, selected, 1, true),
  }, [rows, selected]);
  function step(file?: Row) {
    return file?.kind === "file" ? () => show(file) : undefined;
  }
  function renderRow(row: Row, current: boolean) {
    const tabIndex = row.key === top ? 0 : undefined;
    const group = titles[row.group];
    if (row.kind === "unchanged") {
      const path = gitName(row.path);
      return <div className="kdg-resolved" data-item-focus="" tabIndex={tabIndex ?? -1} title={path + " · No staged diff"}>
        <span aria-hidden="true">✓</span><bdi className="kdg-path" dir="ltr">{path}</bdi>
        <span>No staged diff</span>
      </div>;
    }
    const action = stagedOnly || !snapshot.repository || row.group === "conflict" || row.group === "resolved" ? undefined
      : row.group === "staged" ? "unstage" : "stage";
    const path = row.kind === "file" ? displayPath(row.change, row.code) : "all";
    const label = (action === "unstage" ? "Unstage " : "Stage ") + path;
    return (
      <>
        {row.kind === "heading" ? (
          <h3 className="kdg-working-group" tabIndex={action && !indexDisabled ? undefined : tabIndex}>
            {group} <span className="kdg-working-count">{row.count}</span>
          </h3>
        ) : (
          <ChangeRow group={row.group} label={group} index={row.index} code={row.code} path={path} tabIndex={tabIndex}
            current={current} onOpen={() => show(row)} />
        )}
        {action && (
          <button type="button" className="kdg-index-action" data-git-index={action}
            title={label} aria-label={label} disabled={indexDisabled}
            tabIndex={row.kind === "heading" && !indexDisabled ? tabIndex : undefined}
            onClick={event => {
              const indices: number[] = [];
              if (row.kind === "file") indices.push(row.index);
              else for (const item of rows) {
                if (item.kind === "file" && item.group === row.group) indices.push(item.index);
              }
              void changeIndex(snapshot, action, { kind: "files", indices }, event.nativeEvent);
            }}>
            {row.kind === "heading" ? label : action === "stage" ? <PlusIcon /> : (
              <svg width="13" height="13" viewBox="0 0 24 24" aria-hidden="true">
                <path d="M5 12h14" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
              </svg>
            )}
          </button>
        )}
      </>
    );
  }
  // Keep a keyboard entry at the reading position even when the first
  // group heading has scrolled out of the mounted window.
  const [top, setTop] = useState<string | null>(null);
  const [focus, setFocus] = useState<{ key: string; how: { focusVisible: true } } | null>(null);
  const previous = useRef({ previewKey, tipJump });
  useLayoutEffect(() => {
    const { previewKey: key, tipJump: jump } = previous.current;
    previous.current = { previewKey, tipJump };
    // A reference jump closes the diff too, but navigation owns focus
    // while the requested commit loads and replaces this list.
    if (jump !== tipJump) return;
    // An insertion can move the selected row outside the mounted window.
    if (key && !previewKey && rows.length) setFocus({ key, how: { focusVisible: true } });
  }, [previewKey, rows.length, tipJump]);
  if (!rows.length) {
    const empty = snapshot.repository ? "Working tree clean" : "No changes in this folder";
    return <p className="kdg-clean" role="status">{snapshot.submodulesUnchecked ? submoduleNotice : empty}</p>;
  }
  return (
    <>
      {snapshot.submodulesUnchecked && <p className="kdg-note" role="status">{submoduleNotice}</p>}
      {navigation && selected >= 0 && (
        <FileSteps navigation={navigation} previous={step(neighbors?.previous)} next={step(neighbors?.next)} />
      )}
      <VirtualList
        className="kdg-working"
        role="list"
        ariaLabel={stagedOnly ? "Staged files" : snapshot.repository ? "Working tree" : "Folder changes"}
        spacer={{ as: "ul", className: "kdg-working-list" }}
        item={{ as: "li" }}
        items={rows}
        itemKey={itemKey}
        estimate={estimate}
        onPlace={({ key }) => setTop(key)}
        revealKey={previewKey}
        focusItem={focus}
        onItemFocused={() => setFocus(null)}
        render={(row, index) => (
          <div className="kdg-working-row" onKeyDown={event => {
            if (event.defaultPrevented || event.nativeEvent.isComposing || event.altKey ||
                event.ctrlKey || event.metaKey || event.shiftKey) return;
            if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
            const next = adjacent(rows, index, event.key === "ArrowDown" ? 1 : -1);
            if (next) {
              event.preventDefault();
              setFocus({ key: next.key, how: { focusVisible: true } });
            }
          }}>
            {renderRow(row, index === selected)}
          </div>
        )}
      />
    </>
  );
}
