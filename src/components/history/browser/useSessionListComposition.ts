import { useMemo, useRef } from "react";
import type { AgentInfo } from "../../../domain/agents";
import {
  composeSessionList,
  rowKeyOf,
  rowOfHit,
  type SessionRecord,
  type UnifiedSessionRow,
} from "../../../domain/journal";
import type { SessionsBrowserApi } from "../../../app/useSessionsBrowser";

interface SessionListCompositionInput {
  api: SessionsBrowserApi;
  agents: AgentInfo[];
  rows: SessionRecord[];
  /** Journal records for the other lane ([`composeSessionList`]). */
  otherRecords: SessionRecord[];
}

/** Compose the browser's two ordered lanes and keep unchanged row objects
 * stable across unrelated renders. The list counter comes from the same
 * composed snapshot as the rows, so the field and the virtual queue cannot
 * describe different populations. */
export function useSessionListComposition({
  api,
  agents,
  rows,
  otherRecords,
}: SessionListCompositionInput) {
  // Unbound hits carry a store key. Choose an installed reader for the
  // UI and continuation, keeping the original binding on content matches.
  const hits = useMemo(() => {
    const storeId = api.storeId ?? ((id: string) => id);
    const readers = new Map<string, string>();
    for (const { id, installed } of agents) {
      if (!installed) continue;
      const store = storeId(id);
      if (id === store || !readers.has(store)) readers.set(store, id);
    }
    const bindings = new Map<string, string>();
    for (const { agent, sessionId } of [...rows, ...otherRecords]) {
      const key = rowKeyOf({ agent: storeId(agent), sessionId });
      if (!bindings.has(key)) bindings.set(key, agent);
    }
    const project = (hit: SessionsBrowserApi["workspace"]["hits"][number]) => {
      const agent = bindings.get(rowKeyOf(hit)) ?? readers.get(hit.agent) ?? hit.agent;
      return agent === hit.agent ? hit : { ...hit, agent };
    };
    return { workspace: api.workspace.hits.map(project), other: api.other.hits.map(project) };
  }, [agents, rows, otherRecords, api.storeId, api.workspace.hits, api.other.hits]);

  // The list's composition lives in the domain (`composeSessionList`)
  // — one entry point owning the query predicate, the union, the dedup,
  // the time axis AND the counters (numerator the drawn rows,
  // denominator what the list can draw, twins out): the view feeds it
  // and draws what it returns, counters included. MEMOIZED on its
  // inputs: the row OBJECTS it builds are what every SessionRowView
  // receives as props — rebuilding them per render would re-render the
  // whole list for nothing. A landed page changes the hits arrays and
  // re-builds (correctly); an unrelated re-render (a transcript page
  // landing, a viewer open) reuses the SAME row objects.
  const composed = useMemo(
    () =>
      composeSessionList({
        storeId: api.storeId,
        records: rows,
        otherRecords,
        query: api.query.trim(),
        entries: api.enrichment.entries,
        agentLabel: (agentId) => agents.find((a) => a.id === agentId)?.label,
        answerMayChange: api.scanning || api.enrichment.pending,
        workspaceHits: hits.workspace.map(rowOfHit),
        otherHits: hits.other.map(rowOfHit),
        workspaceTotal: api.workspace.total,
        otherTotal: api.other.total,
      }),
    // The hits arrays ride by LENGTH + first/last identity is not
    // enough (a page may replace contents at the same length); the
    // arrays themselves are the engines' state — new page, new array.
    [
      rows,
      otherRecords,
      api.query,
      api.enrichment.entries,
      api.enrichment.pending,
      api.scanning,
      hits,
      api.storeId,
      api.workspace.total,
      api.other.total,
      agents,
    ],
  );
  const workspaceRowsAll = composed.workspaceLane.rows;
  const otherRowsAll = composed.otherLane.rows;

  // ROW-OBJECT STABILITY: the composition rebuilds every row object on
  // every recomputation (pure and stateless — correct for the domain),
  // but a rebuilt OBJECT invalidates the memoized row even when nothing
  // in it changed. This cache re-issues the PREVIOUS object when the
  // row's SOURCES are the same references — the journal record + its
  // enrichment entry for a bound row, the index hit for an index row —
  // so a landed page re-renders exactly its new rows, and an enrichment
  // landing re-renders exactly the rows whose answers changed. Bounded
  // by the distinct keys the list ever showed.
  const rowCacheRef = useRef(new Map<string, UnifiedSessionRow>());
  const stabilize = (row: UnifiedSessionRow, source: unknown): UnifiedSessionRow => {
    const key = rowKeyOf(row);
    const cached = rowCacheRef.current.get(key) as
      | (UnifiedSessionRow & { __src?: unknown })
      | undefined;
    if (cached !== undefined && cached.__src === source) return cached;
    const stamped = row as UnifiedSessionRow & { __src?: unknown };
    stamped.__src = source;
    rowCacheRef.current.set(key, stamped);
    return stamped;
  };
  // A row's SOURCE PAIR: for a bound row the journal record + its
  // enrichment entry + the answer's mutability (an answer flips
  // indexing→settled verdicts; caching across THAT would freeze the
  // status chip); for an index row the hit object itself. MEMOIZED on
  // the REAL sources — an unrelated state change (the clock's own tick
  // included) must not
  // rebuild these maps or the stabilized arrays below, or "the tick
  // only touches the visible rows" would be a promise, not a fact.
  const answerMutable = api.scanning || api.enrichment.pending;
  const sources = useMemo(() => {
    const hitByKey = new Map<string, unknown>();
    for (const h of hits.workspace) hitByKey.set(rowKeyOf(h), h);
    for (const h of hits.other) hitByKey.set(rowKeyOf(h), h);
    const recordByKey = new Map([...rows, ...otherRecords].map((r) => [rowKeyOf(r), r]));
    const entries = api.enrichment.entries;
    const sourceOfKey = (key: string): unknown =>
      recordByKey.has(key)
        ? `${String(answerMutable)}:${String(
            entries.get(key) === undefined,
          )}:${String(recordByKey.get(key))}:${String(entries.get(key))}`
        : hitByKey.get(key);
    return { sourceOfKey };
    // The hits arrays and entries are the engines'/table's own state:
    // a new page or a landed answer is a new reference — exactly when
    // the source map SHOULD rebuild.
  }, [rows, otherRecords, hits, api.enrichment.entries, answerMutable]);
  const workspaceRows = useMemo(
    () => workspaceRowsAll.map((row) => stabilize(row, sources.sourceOfKey(rowKeyOf(row)))),
    [workspaceRowsAll, sources],
  );
  const otherRows = useMemo(
    () => otherRowsAll.map((row) => stabilize(row, sources.sourceOfKey(rowKeyOf(row)))),
    [otherRowsAll, sources],
  );

  return {
    workspaceRows,
    otherRows,
    listCount: composed.listCount,
    emptyList: workspaceRows.length === 0 && otherRows.length === 0,
  };
}
