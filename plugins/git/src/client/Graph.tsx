import { memo, useRef, useSyncExternalStore } from "react";
import type { GitGraphRow, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, CloseIcon, Dropdown, noAutoCorrect } from "@keepdeck/ui-kit";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import type { OpenMenu } from "./objectMenu";
import { Commit } from "./Commit";
import { ColumnTable } from "./ColumnTable";
import type { GraphModel } from "./graphModel";
import { commitHeight } from "./graphWalk";
import { submoduleNotice } from "./names";

export { commitDate } from "./Commit";

const modes = [
  { value: "message", label: "Message" }, { value: "author", label: "Author" },
  { value: "sha", label: "SHA" }, { value: "path", label: "Path" },
] as const;
const placeholders = {
  message: "Find a commit message", author: "Name or email", sha: "Full ID or prefix", path: "Path from repository root",
};
const keyOf = (row: GitGraphRow) => row.oid;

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
                refs={graph.labels(row.oid)} tips={graph.tips(row.oid)} line={line} width={graph.width()} select={history.select} onMenu={onMenu} />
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
