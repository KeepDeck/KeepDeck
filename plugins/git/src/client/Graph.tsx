import { memo, useContext, useLayoutEffect, useRef, useSyncExternalStore, type SyntheticEvent } from "react";
import type { GitGraphRow, GitName, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, CloseIcon, noAutoCorrect } from "@keepdeck/ui-kit";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import type { OpenMenu } from "./objectMenu";
import { Commit } from "./Commit";
import { ColumnTable, GraphColumnWidth } from "./ColumnTable";
import { BranchBoundary, BranchRangeBar } from "./BranchRange";
import { TagRangeBar } from "./TagRangeBar";
import type { GraphModel } from "./graphModel";
import { commitHeight } from "./graphWalk";
import { useGraphMotion } from "./useGraphMotion";
import { gitName, submoduleNotice } from "./names";
import { laneX, nodeReach } from "./lanes";

export { commitDate } from "./Commit";

const keyOf = (row: GitGraphRow) => row.oid;
const branchName = (name: GitName) => gitName(name).replace(/^refs\/(heads|remotes)\//, "");

function SearchBox({ graph }: { graph: GraphModel }) {
  const results = useSyncExternalStore(graph.subscribe, graph.getSnapshot);
  const { text, invalid } = useSyncExternalStore(graph.subscribe, graph.getInput);
  const composing = useRef(false);
  const field = useRef<HTMLInputElement>(null);
  const count = results?.rows.length ?? 0;
  const branch = results?.mode === "branchRange";
  const status = invalid ? "Invalid query" : !results || (branch && !text) ? "" : results.loading && results.revision === undefined ? "Searching…"
    : results.failure ? "Search failed" : results.mode === "tip" || results.mode === "sha" ? results.text.slice(0, 10)
      : String(count) + (results.more || results.loading ? "+" : "") + (count === 1 && !results.more && !results.loading ? " match" : " matches");
  return (
    <div className="kdg-find" role="search" aria-label="Search history">
      <input {...noAutoCorrect} ref={field} value={text} placeholder={branch ? "Find a commit, author or SHA" : "Find a commit, author, SHA or path"} aria-label="Search history"
        aria-invalid={invalid} title={invalid ? "Enter one line or a path relative to the repository root" : undefined}
        onCompositionStart={() => {
          composing.current = true;
          graph.find(text, "composing");
        }}
        onCompositionEnd={event => {
          composing.current = false;
          graph.find(event.currentTarget.value, "typing");
        }}
        onChange={event => {
          const ime = composing.current || ("isComposing" in event.nativeEvent && event.nativeEvent.isComposing);
          graph.find(event.currentTarget.value, ime ? "composing" : "typing");
        }}
        onKeyDown={event => {
          if (composing.current || event.nativeEvent.isComposing) return;
          if (event.key === "Enter" && text) graph.find(text);
          else if (event.key === "Escape" && (text || results)) {
            event.stopPropagation();
            if (branch && !text) graph.workingTree();
            else graph.find("");
          }
        }} />
      <span className="kdg-matches" role="status">{status}</span>
      <Button size="sm" variant="ghost" title="Clear search" disabled={(!results || branch) && !text}
        onClick={() => { graph.find(""); field.current?.focus({ preventScroll: true }); }}><CloseIcon /></Button>
    </div>
  );
}

function block(event: SyntheticEvent) {
  event.preventDefault();
  event.stopPropagation();
}

function Commits({ graph, onMenu }: { graph: GraphModel; onMenu: OpenMenu }) {
  const { history } = graph;
  const walk = useSyncExternalStore(history.subscribe, history.getSnapshot);
  const results = useSyncExternalStore(graph.subscribe, graph.getSnapshot);
  const input = useSyncExternalStore(graph.subscribe, graph.getInput);
  const shown = graph.displayed();
  const matches = !!shown;
  const rows = shown?.rows ?? walk.rows;
  const tags = results?.mode === "tagRange";
  const branch = results?.query.kind === "branchRange" && !results.query.filter;
  const solo = results?.mode === "branchSolo";
  const { loading, failure } = results ?? walk;
  const held = input.invalid || input.composing || (results ? results.revision === undefined || !!results.revalidating : !!walk.replacing);
  const more = results ? graph.more : history.more;
  const revision = shown?.revision ?? walk.rowsVersion;
  const list = useGraphMotion(revision, matches, walk.prepend);
  const refs = graph.rowRefs();
  const resultsBox = useRef<HTMLDivElement>(null);
  const laneScroll = useRef<HTMLDivElement>(null);
  const revealed = useRef<string | null>(null);
  const columnWidth = useContext(GraphColumnWidth);
  const previousWindow = useRef<{ width: number; oid: string | null } | null>(null);
  const selectedOid = walk.selected?.oid ?? walk.selectedOid;

  useLayoutEffect(() => {
    if (!selectedOid) { revealed.current = null; return; }
    if (revealed.current === selectedOid) return;
    const index = rows.locate(selectedOid);
    const row = index === undefined ? undefined : rows.at(index);
    const line = row && graph.line(row);
    const scroller = laneScroll.current;
    if (!line || !scroller) return;
    const x = laneX(line.column);
    if (x - 6 < scroller.scrollLeft) scroller.scrollLeft = Math.max(0, x - 6);
    else if (x + 6 > scroller.scrollLeft + scroller.clientWidth) scroller.scrollLeft = x + 6 - scroller.clientWidth;
    revealed.current = selectedOid;
  }, [selectedOid, rows, graph]);

  useLayoutEffect(() => {
    const scroller = laneScroll.current;
    const previous = previousWindow.current;
    previousWindow.current = { width: scroller?.clientWidth ?? 0, oid: selectedOid ?? null };
    const index = selectedOid ? rows.locate(selectedOid) : undefined;
    const row = index === undefined ? undefined : rows.at(index);
    const line = row && graph.line(row);
    if (!scroller || !line || !previous || previous.oid !== selectedOid) return;
    const x = laneX(line.column);
    const width = scroller.clientWidth;
    const left = scroller.scrollLeft;
    const reach = nodeReach(line);
    // Only preserve a node that was already wholly visible. A reader who has
    // scrolled away from the selection keeps their chosen lane window.
    if (width < previous.width && x - reach >= left && x + reach <= left + previous.width && x + reach > left + width) {
      scroller.scrollLeft = x + 6 - width;
    }
  }, [columnWidth, selectedOid, rows, graph]);

  useLayoutEffect(() => {
    const box = resultsBox.current;
    if (!box) return;
    function wheel(event: WheelEvent) {
      if (!event.deltaX || !(event.target instanceof Element) || !event.target.closest(".kdg-lines")) return;
      const scroller = laneScroll.current;
      if (!scroller) return;
      const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? scroller.clientWidth : 1;
      const before = scroller.scrollLeft;
      scroller.scrollLeft += event.deltaX * unit;
      if (scroller.scrollLeft === before) return;
      event.preventDefault();
      const viewport = list.current?.parentElement;
      if (viewport) viewport.scrollTop += event.deltaY * unit;
    }
    box.addEventListener("wheel", wheel, { passive: false });
    return () => box.removeEventListener("wheel", wheel);
  }, [list]);

  return (
    <>
      <div ref={resultsBox} className="kdg-results" inert={held} aria-busy={loading}
        onClickCapture={held ? block : undefined} onContextMenuCapture={held ? block : undefined}
        onKeyDownCapture={held ? block : undefined}>
        <div ref={laneScroll} className="kdg-lane-scroll" role="region" aria-label="Scroll graph lanes" tabIndex={0}
          onScroll={event => resultsBox.current?.style.setProperty("--kdg-lane-offset", `${event.currentTarget.scrollLeft}px`)}>
          <div style={{ width: rows.width }} />
        </div>
        {rows.length > 0 ? (
          <FixedList
            className="kdg-commits"
            ariaLabel={solo ? "Solo branch history" : tags ? "Commits between tags" : branch ? "Branch commits" : matches ? "Matching commits" : "Commit history"}
            items={rows}
            itemKey={keyOf}
            listRef={list}
            revision={revision}
            rowHeight={commitHeight}
            onReachEnd={held || loading || failure ? undefined : more}
            initialTop={graph.place(matches)}
            revealIndex={matches ? undefined : walk.revealIndex}
            onScrollTop={held ? undefined : (top, height) => graph.remember(matches, top, height)}
            render={(row, _index, tabIndex) => {
              const line = matches && !tags && !branch && !solo ? undefined : graph.line(row);
              return (
                <Commit row={row} selected={row.oid === (walk.selected?.oid ?? walk.selectedOid)} tabIndex={tabIndex}
                  disabled={held} refs={refs.labels.get(row.oid)} tips={refs.tips.get(row.oid)} line={line}
                  width={rows.width} select={history.select} onMenu={onMenu} />
              );
            }}
          />
        ) : !failure && (loading && !shown?.revision ? <p className="kdg-loading" role="status">{results && !solo ? "Searching…" : "Reading commits…"}</p>
          : results?.more || (!results && walk.more) ? <Button size="sm" onClick={more}>Load more</Button>
          : <p className="kdg-clean" role="status">{results?.mode === "tip" ? "This reference does not point to a commit."
            : branch ? "No commits unique to this branch" : tags ? "No commits in this range" : matches ? "No matches" : "No commits yet"}</p>)}
      </div>
      {failure === "limit" ? <p className="kdg-note" role="status">This history is too wide to display.</p> : failure && (
        <div className="kdg-note" role="status">
          {failure === "stale" ? "History expired." : "Couldn’t read commits."}{" "}
          <Button size="sm" onClick={() => results ? graph.retry() : history.retry()}>Retry</Button>
        </div>
      )}
    </>
  );
}

export const Graph = memo(function Graph({ graph, snapshot, onMenu, onTip }: {
  graph: GraphModel; snapshot: GitSnapshot; onMenu: OpenMenu; onTip(oid: string): void;
}) {
  const walk = useSyncExternalStore(graph.history.subscribe, graph.history.getSnapshot);
  const { selected, selectedOid } = walk;
  const results = useSyncExternalStore(graph.subscribe, graph.getSnapshot);
  const unavailable = useSyncExternalStore(graph.subscribe, graph.getSoloUnavailable);
  const query = results?.query;
  const tags = results?.tagComparison;
  const commits = results?.rows.length ?? 0;
  const more = results?.more;
  const defaultLaneWidth = useRef<number | null>(null);
  const laneWidth = (graph.displayed()?.rows ?? walk.rows).width;
  if (query?.kind !== "branchSolo" && defaultLaneWidth.current === null && laneWidth > 0) defaultLaneWidth.current = laneWidth;
  const count = snapshot.changes.length;
  const files = count + (count === 1 ? " file" : " files");
  const summary = !snapshot.submodulesUnchecked ? files : count ? files + " · " + submoduleNotice : submoduleNotice;
  return (
    <div className="kdg-graph">
      {unavailable && <p className="kdg-note" role="status">Branch <bdi>{branchName(unavailable)}</bdi> is no longer available. Showing all branches.</p>}
      {query?.kind === "branchSolo" ? (
        <div className="kdg-solo">
          <strong title={gitName(query.name)}>Solo <bdi>{branchName(query.name)}</bdi></strong>
          <span>Follows the first parent of each commit.</span>
          <Button size="sm" onClick={graph.workingTree}>Show all branches</Button>
        </div>
      ) : query?.kind === "tagRange" ? (
        <TagRangeBar tags={graph.referenceGroups().tags} to={query.to} from={query.from}
          range={tags?.range} loading={!!results?.loading && !tags} selected={!!selected || !!selectedOid}
          status={!tags ? results?.failure ? "Comparison unavailable" : "Comparing tags…"
            : String(commits) + (more ? "+" : "") + (commits === 1 && !more ? " commit" : " commits")}
          onBack={graph.workingTree} onFrom={from => graph.openTags(query.to, from)}
          onSummary={() => graph.history.select(null)} onTip={tags ? () => onTip(tags.target) : undefined} />
      ) : (
        <>
          <SearchBox graph={graph} />
          {query?.kind === "branchRange" ? (
            <BranchRangeBar graph={graph} snapshot={snapshot} selected={!!selected || !!selectedOid} />
          ) : <button type="button" className="kdg-wip" aria-pressed={!selected && !selectedOid} onClick={graph.workingTree}>
            Working tree <span>{summary}</span>
          </button>}
        </>
      )}
      <ColumnTable graph={graph} laneWidth={query?.kind === "branchSolo" ? laneWidth : defaultLaneWidth.current ?? 0}>
        <Commits graph={graph} onMenu={onMenu} />
      </ColumnTable>
      {query?.kind === "branchRange" && <BranchBoundary graph={graph} />}
    </div>
  );
});
