import { memo, useRef, useSyncExternalStore } from "react";
import type { GitGraphRow, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, CloseIcon, Dropdown, noAutoCorrect } from "@keepdeck/ui-kit";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import type { OpenMenu } from "./objectMenu";
import type { LaneRow } from "./lanes";
import { ColumnTable } from "./ColumnTable";
import { Lane } from "./Lane";
import type { GraphModel } from "./graphModel";
import { commitHeight } from "./graphWalk";
import { submoduleNotice } from "./names";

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

function SearchBox({ graph }: { graph: GraphModel }) {
  const results = useSyncExternalStore(graph.subscribe, graph.getSnapshot);
  const { mode, text, invalid } = useSyncExternalStore(graph.subscribe, graph.getInput);
  const composing = useRef(false);
  const hint = mode === "sha" ? "Enter a hexadecimal commit ID or prefix"
    : mode === "path" ? "Enter a path relative to the repository root" : "Enter one line of up to 4096 bytes";
  return (
    <div className="kdg-find" role="search" aria-label="Search history">
      <Dropdown ariaLabel="Search by" size="sm" options={[...modes]} value={mode} onChange={value => {
        const option = modes.find(item => item.value === value);
        if (option && option.value !== mode) graph.find(option.value, text, "typing");
      }} />
      <input {...noAutoCorrect} value={text} placeholder={placeholders[mode]} aria-label="Search history"
        aria-invalid={invalid} title={invalid ? hint : undefined}
        onCompositionStart={() => {
          composing.current = true;
          graph.find(mode, text, "composing");
        }}
        onCompositionEnd={event => {
          composing.current = false;
          graph.find(mode, event.currentTarget.value, "typing");
        }}
        onChange={event => {
          const ime = composing.current || ("isComposing" in event.nativeEvent && event.nativeEvent.isComposing);
          graph.find(mode, event.currentTarget.value, ime ? "composing" : "typing");
        }}
        onKeyDown={event => {
          if (composing.current || event.nativeEvent.isComposing) return;
          if (event.key === "Enter" && text) graph.find(mode, text);
          else if (event.key === "Escape" && (text || results)) {
            event.stopPropagation();
            graph.clear();
          }
        }} />
      {(results || text) && <Button size="sm" variant="ghost" title="Clear search" onClick={graph.clear}><CloseIcon /></Button>}
    </div>
  );
}

const Commit = memo(function Commit({ row, selected, tabIndex, refs, line, width, select, onMenu }: {
  onMenu: OpenMenu;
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
      onContextMenu={event => {
        event.preventDefault();
        event.stopPropagation();
        event.currentTarget.focus({ preventScroll: true });
        onMenu({ x: event.clientX, y: event.clientY }, row);
      }}
      onKeyDown={event => {
        if (event.key !== "ContextMenu" && !(event.key === "F10" && event.shiftKey)) return;
        event.preventDefault();
        event.stopPropagation();
        const rect = event.currentTarget.getBoundingClientRect();
        onMenu({ x: rect.left + 12, y: rect.bottom }, row);
      }}
      onClick={event => {
        event.currentTarget.focus({ preventScroll: true });
        select(selected ? null : row);
      }}>
      <span className="kdg-lines">{line ? <Lane row={line} width={width} /> : <span aria-hidden="true" />}</span>
      <span className="kdg-message">
        <span className="kdg-refs" data-head={refs?.[0] === "HEAD"}>{refs?.join(" · ")}</span>
        <bdi className="kdg-subject">{subject}</bdi>
      </span>
      <bdi className="kdg-author">{author}</bdi>
      <span className="kdg-date">{date}</span>
      <code>{row.oid.slice(0, 8)}</code>
    </button>
  );
});

function Commits({ graph, matches, onMenu }: { graph: GraphModel; matches: boolean; onMenu: OpenMenu }) {
  const { history } = graph;
  const walk = useSyncExternalStore(history.subscribe, history.getSnapshot);
  const results = useSyncExternalStore(graph.subscribe, graph.getSnapshot);
  const { rows, loading, failure } = results ?? walk;
  const more = results ? graph.more : history.more;
  return (
    <>
      {results?.mode === "tip" ? (
        <div className="kdg-matches" role="status">{graph.labels(results.text)?.join(" · ")} · {results.text.slice(0, 10)}</div>
      ) : results && <div className="kdg-matches" role="status">{rows.length}{results.next || loading ? "+" : ""} {rows.length === 1 && !results.next && !loading ? "match" : "matches"} for “{results.text}”</div>}
      {rows.length > 0 && (
        <FixedList
          className="kdg-commits"
          ariaLabel={matches ? "Matching commits" : "Commit history"}
          items={rows}
          itemKey={keyOf}
          rowHeight={commitHeight}
          onReachEnd={loading || failure ? undefined : more}
          initialTop={graph.place(matches)}
          revealIndex={matches ? undefined : walk.revealIndex}
          onScrollTop={position => graph.remember(matches, position)}
          render={(row, _index, tabIndex) => {
            const line = matches ? undefined : graph.line(row);
            return (
              <Commit row={row} selected={row.oid === walk.selected?.oid} tabIndex={tabIndex}
                refs={graph.labels(row.oid)} line={line} width={graph.width()} select={history.select} onMenu={onMenu} />
            );
          }}
        />
      )}
      {failure === "limit" ? <p className="kdg-note" role="status">This history is too wide to display.</p> : failure ? (
        <div className="kdg-note" role="status">
          {failure === "stale" ? "History expired." : "Couldn’t read commits."}{" "}
          <Button size="sm" onClick={() => results ? graph.retry() : history.retry()}>Retry</Button>
        </div>
      ) : loading ? <p className="kdg-loading" role="status">Reading commits…</p>
        : !rows.length && (results?.next || (!results && walk.more)
          ? <Button size="sm" onClick={more}>Load more</Button>
          : <p className="kdg-clean" role="status">{results?.mode === "tip" ? "This reference does not point to a commit." : matches ? "No matches" : "No commits yet"}</p>)}
    </>
  );
}

export const Graph = memo(function Graph({ graph, snapshot, onMenu }: { graph: GraphModel; snapshot: GitSnapshot; onMenu: OpenMenu }) {
  const { history } = graph;
  const { selected } = useSyncExternalStore(history.subscribe, history.getSnapshot);
  const results = useSyncExternalStore(graph.subscribe, graph.getSnapshot);
  const count = snapshot.changes.length;
  const files = count + (count === 1 ? " file" : " files");
  const summary = !snapshot.submodulesUnchecked ? files : count ? files + " · " + submoduleNotice : submoduleNotice;
  return (
    <div className="kdg-graph">
      <SearchBox key={graph.jump()} graph={graph} />
      <button type="button" className="kdg-wip" aria-pressed={!selected} onClick={graph.workingTree}>
        Working tree <span>{summary}</span>
      </button>
      <ColumnTable graph={graph}>
        <Commits key={results ? results.mode + ":" + results.text : "graph"} graph={graph} matches={!!results} onMenu={onMenu} />
      </ColumnTable>
    </div>
  );
});
