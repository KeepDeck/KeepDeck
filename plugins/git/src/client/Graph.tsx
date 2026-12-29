import { memo, useMemo, useState, useSyncExternalStore } from "react";
import type { GitGraphRow, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, CloseIcon, Dropdown, noAutoCorrect } from "@keepdeck/ui-kit";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import type { LaneRow } from "./lanes";
import { Lane } from "./Lane";
import { gitName } from "./names";
import type { GraphModel, SearchMode } from "./graphModel";

const modes = [
  { value: "message", label: "Message" }, { value: "author", label: "Author" },
  { value: "sha", label: "SHA" }, { value: "path", label: "Path" },
] as const;
const placeholders = {
  message: "Find a commit message", author: "Name or email", sha: "Full ID or prefix", path: "Path from repository root",
};
const dates = new Intl.DateTimeFormat(undefined, { year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
const keyOf = (row: GitGraphRow) => row.oid;

export function commitDate(seconds: number) {
  const date = new Date(seconds * 1000);
  return Number.isNaN(date.getTime()) ? "Unknown date" : dates.format(date);
}

function references({ repository, head }: GitSnapshot) {
  const refs = new Map<string, string[]>();
  function add(oid: string, label: string) {
    const labels = refs.get(oid);
    if (labels) labels.push(label);
    else refs.set(oid, [label]);
  }
  if (head.kind !== "unborn") add(head.oid, "HEAD");
  const upstream = repository?.upstream && "refs/remotes/" + gitName(repository.upstream);
  for (const ref of repository?.refs ?? []) {
    const full = gitName(ref.name);
    const label = full.replace(/^refs\/(heads|remotes)\//, "").replace(/^refs\/tags\//, "tag ");
    add(ref.oid, full === upstream ? "↑ " + label : label);
  }
  return refs;
}

function SearchBox({ graph }: { graph: GraphModel }) {
  const results = useSyncExternalStore(graph.subscribe, graph.getSnapshot);
  const [mode, setMode] = useState<SearchMode>(results?.mode ?? "message");
  const [text, setText] = useState(results?.text ?? "");
  function clear() {
    setText("");
    graph.clear();
  }
  const invalid = mode === "sha" && !!text && !/^[\da-f]{1,64}$/i.test(text);
  function submit() {
    if (!invalid && text) graph.find(mode, text);
  }
  return (
    <div className="kdg-find" role="search" aria-label="Search history">
      <Dropdown ariaLabel="Search by" size="sm" options={[...modes]} value={mode} onChange={value => {
        const option = modes.find(item => item.value === value);
        if (option) setMode(option.value);
        graph.clear();
      }} />
      <input {...noAutoCorrect} value={text} placeholder={placeholders[mode]} aria-label="Search history"
        aria-invalid={invalid} title={invalid ? "Enter a hexadecimal commit ID or prefix" : undefined}
        onChange={event => {
          setText(event.currentTarget.value);
          if (!event.currentTarget.value) graph.clear();
        }}
        onKeyDown={event => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Enter") submit();
          else if (event.key === "Escape" && (text || results)) {
            event.stopPropagation();
            clear();
          }
        }} />
      <Button size="sm" disabled={!text || invalid} onClick={submit}>Find</Button>
      {(results || text) && <Button size="sm" variant="ghost" title="Clear search" onClick={clear}><CloseIcon /></Button>}
    </div>
  );
}

const Commit = memo(function Commit({ row, selected, tabIndex, refs, line, width, select }: {
  row: GitGraphRow;
  selected: boolean;
  tabIndex: number;
  refs?: string[];
  line?: LaneRow;
  width: number;
  select(row: GitGraphRow | null): void;
}) {
  const author = row.author + (row.authorTruncated ? "…" : "");
  const subject = (row.subject || "(no subject)") + (row.subjectTruncated ? "…" : "");
  const date = commitDate(row.timestamp);
  return (
    <button type="button" className="kdg-commit" aria-pressed={selected}
      tabIndex={tabIndex}
      title={[subject, refs?.join(" · "), author + " · " + date, row.oid].filter(Boolean).join("\n")}
      onClick={event => {
        event.currentTarget.focus({ preventScroll: true });
        select(selected ? null : row);
      }}>
      {line && <span className="kdg-lines" style={{ width: Math.max(line.width, Math.min(width, 90)) }}><Lane row={line} /></span>}
      {refs && <span className="kdg-refs" data-head={refs[0] === "HEAD"}>{refs.join(" · ")}</span>}
      <bdi className="kdg-subject">{subject}</bdi>
      <bdi className="kdg-author">{author}</bdi>
      <span className="kdg-date">{date}</span>
      <code>{row.oid.slice(0, 8)}</code>
    </button>
  );
});

function Commits({ graph, snapshot, matches }: { graph: GraphModel; snapshot: GitSnapshot; matches: boolean }) {
  const { history } = graph;
  const walk = useSyncExternalStore(history.subscribe, history.getSnapshot);
  const results = useSyncExternalStore(graph.subscribe, graph.getSnapshot);
  const { rows, loading, failure } = results ?? walk;
  const labels = useMemo(() => references(snapshot), [snapshot]);
  const more = results ? graph.more : history.more;
  return (
    <>
      {results && <div className="kdg-matches" role="status">{rows.length}{results.next || loading ? "+" : ""} {rows.length === 1 && !results.next && !loading ? "match" : "matches"} for “{results.text}”</div>}
      {rows.length > 0 && (
        <FixedList
          className="kdg-commits"
          ariaLabel={matches ? "Matching commits" : "Commit history"}
          items={rows}
          itemKey={keyOf}
          rowHeight={34}
          onReachEnd={more}
          initialTop={graph.place(matches)}
          onScrollTop={position => graph.remember(matches, position)}
          render={(row, _index, tabIndex) => {
            const line = matches ? undefined : graph.line(row);
            return (
              <Commit row={row} selected={row.oid === walk.selected?.oid} tabIndex={tabIndex}
                refs={labels.get(row.oid)} line={line} width={graph.width()} select={history.select} />
            );
          }}
        />
      )}
      {failure ? (
        <div className="kdg-note" role="status">
          {failure === "stale" ? "History expired." : "Couldn’t read commits."}{" "}
          <Button size="sm" onClick={() => results ? graph.find(results.mode, results.text) : history.retry()}>Retry</Button>
        </div>
      ) : loading ? <p className="kdg-loading" role="status">Reading commits…</p>
        : !rows.length && (results?.next || (!results && walk.more)
          ? <Button size="sm" onClick={more}>Load more</Button>
          : <p className="kdg-clean" role="status">{matches ? "No matches" : "No commits yet"}</p>)}
    </>
  );
}

export const Graph = memo(function Graph({ graph, snapshot }: { graph: GraphModel; snapshot: GitSnapshot }) {
  const { history } = graph;
  const { selected } = useSyncExternalStore(history.subscribe, history.getSnapshot);
  const results = useSyncExternalStore(graph.subscribe, graph.getSnapshot);
  return (
    <div className="kdg-graph">
      <SearchBox graph={graph} />
      <button type="button" className="kdg-wip" aria-pressed={!selected} onClick={() => history.select(null)}>
        Working tree <span>{snapshot.changes.length} {snapshot.changes.length === 1 ? "file" : "files"}</span>
      </button>
      <Commits key={results ? results.mode + ":" + results.text : "graph"} graph={graph} snapshot={snapshot} matches={!!results} />
    </div>
  );
});
