import { useEffect, useState } from "react";
import type { GitCommitChange, GitCommitKind, GitFailure, GitGraphRow, GitOperations } from "@keepdeck/plugin-api";
import { Button, Dropdown } from "@keepdeck/ui-kit";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import { ChangeRow } from "./ChangeRow";
import { gitName } from "./names";
import { createRows, emptyRows, type Rows } from "./rows";
import type { OpenFile } from "./filePreview";
import type { Session } from "./session";

interface Props {
  git: GitOperations;
  scope: string;
  version: string;
  row: GitGraphRow;
  invalidate: Session["invalidate"];
  open: OpenFile;
}

interface Files {
  rows: Rows<GitCommitChange>;
  selection?: string;
  loading: boolean;
  next?: string;
  failure?: GitFailure;
}

const codes: Record<GitCommitKind, string> = {
  added: "A", deleted: "D", modified: "M", typeChanged: "T", renamed: "R", copied: "C",
};

function pathOf({ kind, before, after }: GitCommitChange) {
  if ((kind === "renamed" || kind === "copied") && before && after) {
    return gitName(before.path) + " → " + gitName(after.path);
  }
  const side = after ?? before;
  return side ? gitName(side.path) : "";
}

// The index is the host's immutable file ID within this comparison.
const keyOf = (change: GitCommitChange) => String(change.index);

function FileList({ git, scope, version, row: { oid }, parent, invalidate, open, retry }: Props & {
  parent: string | null;
  retry(): void;
}) {
  const [table] = useState(createRows<GitCommitChange>);
  const [cursor, setCursor] = useState<string>();
  const [files, setFiles] = useState<Files>({ rows: emptyRows(), loading: true });

  useEffect(() => {
    let current = true;
    const range = { commit: oid, parent };
    const request = cursor === undefined
      ? git.changes(scope, version, range)
      : git.changes(scope, version, range, cursor);
    void request.catch(() => ({ ok: false, error: "unavailable" } as const)).then(result => {
      if (!current) return;
      if (!result.ok) {
        const failure = result.error;
        setFiles(previous => ({ ...previous, loading: false, failure }));
        if (failure === "changed" || failure === "revoked") invalidate(scope, failure);
        return;
      }
      const { changes, next } = result.value;
      setFiles({ selection: result.value.selection, rows: table.append(changes), loading: false, next: next ?? undefined });
    });
    return () => { current = false; };
  }, [git, scope, version, oid, parent, cursor, table, invalidate]);

  function more() {
    if (files.next === undefined) return;
    setCursor(files.next);
    setFiles({ ...files, next: undefined, loading: true });
  }

  return (
    <>
      {files.rows.length > 0 && (
        <FixedList className="kdg-working" ariaLabel="Changed files" items={files.rows} itemKey={keyOf}
          rowHeight={28} onReachEnd={files.next === undefined ? undefined : more}
          render={(change, _index, tabIndex) => (
            <ChangeRow index={change.index} code={codes[change.kind]} path={pathOf(change)} tabIndex={tabIndex}
              onOpen={() => {
                const side = change.after ?? change.before;
                if (side && files.selection) open({ kind: "commit", scope, version, oid, selection: files.selection,
                  index: change.index, path: gitName(side.path) });
              }} />
          )}
        />
      )}
      {files.failure ? (
        <div className="kdg-note" role="status">
          {files.failure === "stale" ? "File list expired." : "Couldn’t read commit changes."}{" "}
          <Button size="sm" onClick={retry}>Retry</Button>
        </div>
      ) : files.loading ? <div className="kdg-toolbar" role="status">Reading files…</div>
        : !files.rows.length && (files.next !== undefined
          ? <Button size="sm" onClick={more}>Load more</Button>
          : <p className="kdg-clean" role="status">No file changes</p>)}
    </>
  );
}

// The panel keys this component by scope, graph version and commit. A WIP
// refresh keeps the chosen parent, while a new range starts at the top.
export function CommitFiles(props: Props) {
  const { parents } = props.row;
  const [parent, setParent] = useState<string | null>(parents[0] ?? null);
  const [attempt, setAttempt] = useState(0);
  return (
    <>
      <div className="kdg-toolbar">
        {parents.length > 1 ? (
          <Dropdown ariaLabel="Compare with" size="sm" className="kdg-target" value={parent ?? ""}
            options={parents.map((oid, i) => ({ value: oid, label: "Parent " + (i + 1) + " · " + oid.slice(0, 10) }))}
            onChange={setParent} />
        ) : parent ? <span title={parent}>Parent · {parent.slice(0, 10)}</span> : <span>No visible parent</span>}
      </div>
      <FileList {...props} key={parent + ":" + attempt} parent={parent} retry={() => setAttempt(n => n + 1)} />
    </>
  );
}
