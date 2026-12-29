import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type {
  GitFailure, GitGraphRow, GitName, GitOperations, GitResult, GitTraceMode, GitTreeEntry,
} from "@keepdeck/plugin-api";
import { langFor, sourceFile } from "@keepdeck/code-kit";
import { BackIcon, Button, CloseIcon } from "@keepdeck/ui-kit";
import { CodeView } from "@keepdeck/ui-kit/CodeView";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import { traceProblems } from "./activity";
import { describeFile } from "./Comparison";
import { commitDate } from "./Graph";
import { gitName } from "./names";
import { createRows, emptyRows, type Rows } from "./rows";
import type { Session } from "./session";
import "./revision.css";

export interface RevisionFile {
  path: GitName;
  /** Only a deletion reads content and line attribution at the selected parent. */
  before?: string;
  mergeDeletion?: boolean;
}

interface Props {
  git: GitOperations;
  scope: string;
  version: string;
  commit: string;
  invalidate: Session["invalidate"];
  visit(row: GitGraphRow, source: HTMLButtonElement): void;
}

function Failure({ error, retry }: { error: GitFailure; retry(): void }) {
  if (error === "traceTooLarge" || error === "traceUnsupported") {
    return <p role="status" className="kdg-note">{traceProblems[error]}</p>;
  }
  return <div role="status" className="kdg-note">
    Couldn’t read this revision. <Button size="sm" onClick={retry}>Retry</Button>
  </div>;
}

// The owner keys each reader by its immutable input. A late reply cannot
// invalidate a new checkout or replace another page.
function useRead<T>({ scope, invalidate }: Props, read: () => Promise<GitResult<T>>) {
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<GitResult<T>>();
  useEffect(() => {
    let current = true;
    void read().catch(() => ({ ok: false, error: "unavailable" } as const)).then(answer => {
      if (!current) return;
      if (!answer.ok && (answer.error === "revoked" || answer.error === "changed")) invalidate(scope, answer.error);
      else setResult(answer);
    });
    return () => { current = false; };
  }, [scope, invalidate, read, attempt]);
  return {
    pending: !result,
    value: result?.ok ? result.value : undefined,
    status: !result ? <p role="status" className="kdg-clean">Reading revision…</p>
      : result.ok ? null : <Failure error={result.error} retry={() => { setResult(undefined); setAttempt(n => n + 1); }} />,
  };
}

function TracePage(props: Props & {
  file: RevisionFile; mode: GitTraceMode; offset: number; line(index: number): string;
  previous?(): void; next(offset: number): void;
}) {
  const { git, scope, version, commit, file, mode, offset, visit, previous, next, line } = props;
  // --follow from a merge can omit the deletion or follow a different
  // parent. Keep the deletion in the header and trace the chosen side.
  const target = file.before && (mode === "blame" || file.mergeDeletion) ? file.before : commit;
  const read = useCallback(() => git.fileTrace(scope, version, target, file.path, mode, offset),
    [git, scope, version, target, file.path, mode, offset]);
  const { value, status } = useRead(props, read);
  const blame = mode === "blame";
  const rows = value && (blame ? value.lines.map(index => value.rows[index]) : value.rows);
  const more = value?.nextOffset;
  return (
    <>
      <div className="kdg-toolbar">
        <Button size="sm" disabled={!previous} onClick={() => previous?.()}>Previous page</Button>
        <span>{blame ? "Lines" : "Commits"} {rows?.length ? (offset + 1) + "–" + (offset + rows.length) : "…"}</span>
        <Button size="sm" disabled={more == null} onClick={() => { if (more != null) next(more); }}>Next page</Button>
      </div>
      {status}
      {value?.limited && <p role="status" className="kdg-note">File history limit reached. Older commits aren’t shown.</p>}
      {rows && (rows.length ? (
        <FixedList className="kdg-working kdg-trace" ariaLabel={blame ? "Line authors" : "File history"}
          items={{ length: rows.length, at: i => ({ row: rows[i], index: offset + i }) }}
          itemKey={item => String(item.index)} rowHeight={28}
          render={({ row, index }, _i, tabIndex) => (
            <button type="button" className="kdg-change" tabIndex={tabIndex}
              title={[row.oid, row.author, commitDate(row.timestamp), row.subject].join("\n")}
              onClick={event => {
                event.currentTarget.focus({ preventScroll: true });
                visit(row, event.currentTarget);
              }}>
              {blame && <span className="kdg-number">{index + 1}</span>}
              <code>{row.oid.slice(0, 9)}</code>
              <bdi className="kdg-target">{row.author}{row.authorTruncated && "…"}</bdi>
              {blame ? <code className="kdg-source" dir="ltr">{line(index)}</code> :
                <><span>{commitDate(row.timestamp)}</span>
                  <bdi className="kdg-path">{row.subject || "(no subject)"}{row.subjectTruncated && "…"}</bdi></>}
            </button>
          )} />
      ) : <p className="kdg-clean" role="status">No entries</p>)}
    </>
  );
}

function Trace(props: Props & { file: RevisionFile; mode: GitTraceMode; text: string }) {
  const [pages, setPages] = useState([0]);
  const source = useMemo(() => sourceFile(props.text), [props.text]);
  const offset = pages[pages.length - 1];
  return <TracePage {...props} key={offset} offset={offset} line={source.line}
    previous={pages.length > 1 ? () => setPages(pages.slice(0, -1)) : undefined}
    next={next => setPages([...pages, next])} />;
}

function FileView(props: Props & { file: RevisionFile }) {
  const { git, scope, version, commit, file } = props;
  const target = file.before ?? commit;
  const [mode, setMode] = useState<"file" | GitTraceMode>("file");
  const scroll = useRef<HTMLDivElement>(null);
  const read = useCallback(() => git.file(scope, version, target, file.path), [git, scope, version, target, file.path]);
  const { value, status, pending } = useRead(props, read);
  const content = value?.file.content;
  const text = content?.kind === "text" ? content.text : undefined;
  return (
    <>
      <div className="kdg-toolbar">
        <Segmented<"file" | GitTraceMode> size="sm" ariaLabel="Revision view" value={mode} onChange={setMode} options={[
          { value: "file", label: "File" }, { value: "history", label: "History", disabled: pending },
          { value: "blame", label: "Blame", disabled: !text },
        ]} />
        {file.before && <span>{mode === "history"
          ? "Deleted at " + commit.slice(0, 9) + (file.mergeDeletion ? " · History from " + target.slice(0, 9) : "")
          : "Before deletion · " + target.slice(0, 9)}</span>}
      </div>
      {mode === "file" ? status ?? (text ? (
        <div className="kdg-comparison-scroll" role="region" aria-label="File content" tabIndex={0} ref={scroll}>
          <CodeView text={text} scrollRef={scroll} lang={typeof file.path === "string" ? langFor(file.path) : null} wrap />
        </div>
      ) : <p className="kdg-clean" role="status">{text === "" ? "Empty file" : describeFile(value?.file ?? null)}</p>)
        : <Trace key={mode} {...props} mode={mode} text={text ?? ""} />}
    </>
  );
}

interface Listing {
  entries: Rows<GitTreeEntry>;
  next?: string;
  failure?: GitFailure;
  loading: boolean;
}

function Directory({ git, scope, version, commit, invalidate, path, choose, retry }: Props & {
  path: GitName; choose(entry: GitTreeEntry): void; retry(): void;
}) {
  const [table] = useState(createRows<GitTreeEntry>);
  const [cursor, setCursor] = useState<string>();
  const [list, setList] = useState<Listing>({ entries: emptyRows(), loading: true });
  useEffect(() => {
    let current = true;
    void git.tree(scope, version, { commit, path }, cursor)
      .catch(() => ({ ok: false, error: "unavailable" } as const)).then(result => {
        if (!current) return;
        if (!result.ok) {
          if (result.error === "revoked" || result.error === "changed") invalidate(scope, result.error);
          else setList(old => ({ ...old, failure: result.error, loading: false }));
          return;
        }
        const { entries, next } = result.value;
        setList({ entries: table.append(entries), next: next ?? undefined, loading: false });
      });
    return () => { current = false; };
  }, [git, scope, version, commit, path, invalidate, cursor, table]);
  function more() {
    if (!list.next || list.loading || list.failure) return;
    setList({ entries: list.entries, loading: true });
    setCursor(list.next);
  }
  return (
    <>
      {list.entries.length > 0 && (
        <FixedList className="kdg-working" ariaLabel="Revision files" items={list.entries}
          rowHeight={28} itemKey={entry => JSON.stringify(entry.path)} onReachEnd={list.next ? more : undefined}
          render={(entry, _index, tabIndex) => {
            const name = gitName(entry.path);
            const folder = entry.kind === "tree";
            return (
              <button type="button" className="kdg-change" tabIndex={tabIndex} title={name}
                aria-label={(folder ? "Folder " : "File ") + name} onClick={() => choose(entry)}>
                <span className="kdg-status" aria-hidden>{folder ? "›" : "·"}</span>
                <bdi className="kdg-path" dir="ltr">{name.slice(name.lastIndexOf("/") + 1)}{folder && "/"}</bdi>
                <span className="kdg-size">{entry.kind === "commit" ? "Submodule"
                  : entry.size != null && !folder ? entry.size.toLocaleString() + " B" : ""}</span>
              </button>
            );
          }} />
      )}
      {list.failure ? <Failure error={list.failure} retry={retry} /> : list.loading ? <p role="status">Reading folder…</p>
        : !list.entries.length && (list.next ? <Button size="sm" onClick={more}>Load more</Button>
          : <p className="kdg-clean" role="status">Empty folder</p>)}
    </>
  );
}

export function RevisionBrowser(props: Props & {
  initial?: RevisionFile; visiting: boolean; close(): void;
}) {
  const [folders, setFolders] = useState<GitName[]>([""]);
  const [attempt, setAttempt] = useState(0);
  const [file, setFile] = useState(props.initial);
  const directory = folders[folders.length - 1];
  const title = gitName(file?.path ?? directory) || "Repository files";
  const canGoBack = (file && !props.initial) || folders.length > 1;
  const close = useRef<HTMLButtonElement>(null);
  const origin = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (props.visiting) return;
    const target = origin.current?.isConnected ? origin.current : close.current;
    target?.focus({ preventScroll: true });
    origin.current = null;
  }, [props.visiting, file, directory]);
  function back() {
    if (file && !props.initial) setFile(undefined);
    else if (folders.length > 1) setFolders(folders.slice(0, -1));
    else props.close();
  }
  return (
    <section className="kdg-revision" aria-label="Revision browser" inert={props.visiting}
      onKeyDown={event => {
        if (event.key === "Escape" && !event.defaultPrevented) {
          event.stopPropagation();
          back();
        }
      }}>
      <div className="kdg-toolbar">
        {canGoBack && <Button size="sm" variant="ghost" label="Back to folder" onClick={back}><BackIcon /></Button>}
        <bdi className="kdg-target" dir="ltr" title={title}>{title}</bdi>
        <code title={props.commit}>{props.commit.slice(0, 9)}</code>
        <Button size="sm" variant="ghost" label="Close revision browser" onClick={props.close} ref={close}><CloseIcon /></Button>
      </div>
      {!props.initial && <div className="kdg-directory" inert={!!file}>
        <Directory key={JSON.stringify([directory, attempt])} {...props} path={directory}
          retry={() => setAttempt(n => n + 1)}
          choose={entry => {
            if (entry.kind === "tree") setFolders([...folders, entry.path]);
            else setFile({ path: entry.path });
          }} />
      </div>}
      {file && <FileView {...props} file={file} visit={(row, source) => {
        origin.current = source;
        props.visit(row, source);
      }} />}
    </section>
  );
}
