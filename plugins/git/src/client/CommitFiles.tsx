import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { GitCommitChange, GitCommitKind, GitFailure, GitGraphRow, GitOperations, GitRangeChoice } from "@keepdeck/plugin-api";
import { ExportPatch, rangeProblem } from "./Range";
import { Button, Dropdown } from "@keepdeck/ui-kit";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import { ChangeRow } from "./ChangeRow";
import { FileSteps, type FileNavigation } from "./FileSteps";
import { gitName } from "./names";
import { createRows, emptyRows, type Rows } from "./rows";
import type { CommitLocation, OpenFile } from "./filePreview";
import type { Session } from "./session";
import type { RevisionFile } from "./RevisionBrowser";

interface SharedProps {
  git: GitOperations;
  session?: Session;
  scope: string;
  version: string;
  invalidate: Session["invalidate"];
  open: OpenFile;
  navigation?: FileNavigation;
}

interface Props extends SharedProps {
  row: GitGraphRow;
  generation?: number;
  choice?: GitRangeChoice;
  resume?: CommitLocation;
  dismissResume?(): void;
  browser?: { parent: string | null };
  browse?(parent: string | null, file?: RevisionFile): void;
}

interface Files {
  base?: string;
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
const pathsOf = (change: GitCommitChange) => JSON.stringify([change.before?.path, change.after?.path]);

type ListProps = Omit<Props, "row"> & { oid: string; parent?: string | null; merge?: boolean };

function SelectionFiles(props: ListProps) {
  const [attempt, setAttempt] = useState(0);
  const { scope, version, oid, parent, choice, navigation, generation } = props;
  const key = JSON.stringify([scope, version, oid, parent, choice, generation, attempt]);
  return <FileList {...props} key={key} retry={() => {
    navigation?.close();
    setAttempt(n => n + 1);
  }} />;
}

function FileList({ git, session, scope, version, oid, merge, choice: initialChoice, parent = null, invalidate,
  open, browse, browser, navigation, retry, resume, dismissResume }: ListProps & { retry(): void }) {
  // The key changes with the endpoints. Re-rendering an equivalent choice
  // must not replace the host's selection while a file is open.
  const [choice] = useState(initialChoice);
  const [table] = useState(createRows<GitCommitChange>);
  const [cursor, setCursor] = useState<{ next: string; selection: string }>();
  const [files, setFiles] = useState<Files>({ rows: emptyRows(), loading: true });
  const pending = useRef<FileNavigation["source"] | null>(null);
  const restoring = useRef(!choice && resume?.oid === oid && resume.parent === parent ? resume : undefined);
  const scanned = useRef(0);
  const browseRef = useRef<HTMLButtonElement>(null);
  const browsing = useRef(false);
  useLayoutEffect(() => {
    if (browsing.current && !browser && !navigation) browseRef.current?.focus({ preventScroll: true });
    browsing.current = !!browser;
  }, [browser, navigation]);

  useEffect(() => {
    let current = true;
    // The inspector can still be painted, inert, while history validates
    // the selected commit. Never follow its old cursor or act on a late page.
    const live = () => {
      if (!session) return true;
      const { snapshot } = session.getSnapshot();
      return snapshot?.scope === scope && snapshot.repository?.graphVersion === version;
    };
    if (!live()) return;
    const range = { commit: oid, parent };
    const request = choice ? git.range(scope, version, choice, cursor?.next) : cursor === undefined
      ? git.changes(scope, version, range)
      : git.changes(scope, version, range, cursor.next);
    void request.catch(() => ({ ok: false, error: "unavailable" } as const)).then(result => {
      if (!current || !live()) return;
      if (!result.ok) {
        const failure = result.error;
        setFiles(previous => ({ ...previous, loading: false, failure }));
        if (failure === "changed" || failure === "revoked") invalidate(scope, failure);
        return;
      }
      const { selection, changes, next } = result.value;
      if (result.value.scope !== scope || result.value.version !== version ||
          (!choice && (result.value.range.commit !== oid || result.value.range.parent !== parent)) ||
          (choice?.kind === "direct" && (result.value.range.commit !== choice.right || result.value.range.parent !== choice.left)) ||
          (cursor && selection !== cursor.selection)) {
        setFiles(previous => ({ ...previous, loading: false, failure: "stale" }));
        return;
      }
      setFiles({ selection, base: result.value.range.parent ?? undefined,
        rows: table.append(changes), loading: false, next: next ?? undefined });
    });
    return () => { current = false; };
  }, [git, session, scope, version, oid, choice, parent, cursor, table, invalidate]);

  function more() {
    if (files.next === undefined || files.selection === undefined) return;
    setCursor({ next: files.next, selection: files.selection });
    setFiles({ ...files, next: undefined, loading: true });
  }

  const source = navigation?.source;
  const selected = source?.kind === "commit" && source.scope === scope && source.version === version
    && source.oid === oid && source.selection === files.selection && files.rows.at(source.index)?.index === source.index
    ? source : undefined;

  function show(change: GitCommitChange) {
    pending.current = null;
    restoring.current = undefined;
    const side = change.after ?? change.before;
    if (side && files.selection) open({ kind: "commit", scope, version, oid, selection: files.selection,
      ...(!choice && { location: { oid, parent, key: pathsOf(change) } }),
      index: change.index, path: gitName(side.path) });
  }

  // Only a freshly returned file ID can address the new comparison.
  // Follow the bounded change table once, including a merge's chosen parent.
  useLayoutEffect(() => {
    if (!restoring.current || restoring.current !== resume || files.loading) return;
    const start = scanned.current;
    while (scanned.current < files.rows.length) {
      const item = files.rows.at(scanned.current++);
      if (item && pathsOf(item) === restoring.current.key) return show(item);
    }
    if (!files.failure && files.next && scanned.current > start) return more();
    restoring.current = undefined;
    dismissResume?.();
  });

  // Next can arrive during the list's own prefetch. Only the file that
  // requested the step may consume it when the page arrives.
  useLayoutEffect(() => {
    if (!pending.current) return;
    if (pending.current !== selected || files.failure) {
      pending.current = null;
    } else if (!files.loading) {
      const next = files.rows.at(pending.current.index + 1);
      pending.current = null;
      if (next) show(next);
    }
  });

  const previous = selected && files.rows.at(selected.index - 1);
  const change = selected && files.rows.at(selected.index);
  const file = change?.after ? { path: change.after.path }
    : change?.before && parent ? { path: change.before.path, before: parent, mergeDeletion: merge } : undefined;
  const next = selected && files.rows.at(selected.index + 1);
  function advance() {
    if (next) show(next);
    else if (selected) {
      pending.current = selected;
      more();
    }
  }

  const base = choice?.kind === "mergeBase" && files.base
    ? <span title={files.base}>Common base · {files.base.slice(0, 10)}</span>
    : !choice && !merge && (parent
      ? <span title={parent}>Parent · {parent.slice(0, 10)}</span> : <span>No visible parent</span>);
  const browseFiles = !choice && browse;
  const patch = !navigation && files.rows.length && !files.failure ? files.selection : undefined;
  return (
    <>
      {(base || browseFiles || patch) && <div className="kdg-toolbar kdg-commit-tools">
        {base}
        {(browseFiles || patch) && <div className="kdg-commit-actions">
          {browseFiles && <Button ref={browseRef} size="sm" onClick={() => browseFiles(parent)}>Browse files</Button>}
          {patch && <ExportPatch git={git} scope={scope} version={version} selection={patch} />}
        </div>}
      </div>}
      {browse && file && <div className="kdg-toolbar">
        <Button size="sm" onClick={() => browse(parent, file)}>{file.before ? "Before deletion" : "Open file"}</Button>
      </div>}
      {navigation && selected && (
        <FileSteps navigation={navigation}
          previous={previous && (() => show(previous))}
          next={next || files.loading || files.next !== undefined ? advance : undefined} />
      )}
      {files.rows.length > 0 && (
        <FixedList key={files.selection} className="kdg-working" ariaLabel="Changed files" items={files.rows} itemKey={keyOf}
          rowHeight={28} revealIndex={selected?.index} focusOnClear={!navigation && !browser}
          onReachEnd={files.next === undefined ? undefined : more}
          render={(change, _index, tabIndex) => (
            <ChangeRow index={change.index} code={codes[change.kind]} path={pathOf(change)} tabIndex={tabIndex}
              current={selected?.index === change.index} onOpen={() => show(change)} />
          )}
        />
      )}
      {files.failure ? (
        <div className="kdg-note" role="status">
          {rangeProblem(files.failure) ?? (files.failure === "stale" ? "File list expired." : "Couldn’t read commit changes.")}{" "}
          <Button size="sm" onClick={retry}>Retry</Button>
        </div>
      ) : files.loading ? <div className="kdg-toolbar" role="status">Reading files…</div>
        : !files.rows.length && (files.next !== undefined
          ? <Button size="sm" onClick={more}>Load more</Button>
          : <p className="kdg-clean" role="status">No file changes</p>)}
    </>
  );
}

export function RangeFiles(props: SharedProps & { choice: Extract<GitRangeChoice, { kind: "direct" | "branch" }> }) {
  return <SelectionFiles {...props} oid={props.choice.right} />;
}

// The panel keeps the parent picker mounted across a confirmed Solo refresh.
// File lists still reopen for each graph generation.
export function CommitFiles({ row: { oid, parents }, ...props }: Props) {
  const saved = props.resume?.oid === oid && !props.choice ? props.resume.parent : undefined;
  const [parent, setParent] = useState<string | null>(props.browser?.parent ??
    (saved && parents.includes(saved) ? saved : parents[0] ?? null));
  return (
    <>
      {!props.choice && parents.length > 1 && <div className="kdg-toolbar">
        <Dropdown ariaLabel="Compare with" size="sm" className="kdg-target" value={parent ?? ""}
          options={parents.map((oid, i) => ({ value: oid, label: "Parent " + (i + 1) + " · " + oid.slice(0, 10) }))}
          onChange={value => {
            if (value === parent) return;
            props.navigation?.close();
            if (!props.navigation && props.resume) props.dismissResume?.();
            setParent(value);
          }} />
      </div>}
      <SelectionFiles {...props} oid={oid} parent={parent} merge={parents.length > 1} />
    </>
  );
}
