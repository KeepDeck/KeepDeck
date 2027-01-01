/**
 * The "Start from" picker's mind: which of the selected agent's recorded
 * sessions the new pane would continue, and whether it may.
 *
 * Its own hook because it is its own feature — a paged search over the
 * session index, a live index subscription, a directory-presence probe and an
 * outside-process query, four collaborators nothing else in the dialog
 * touches. What it does NOT own is the Name field: a pick suggests a title,
 * and the dialog decides what to do with it (`onPrefill`).
 */
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import {
  type AgentType,
  type SessionPickRow,
  type SessionStartMode,
} from "../../domain/agents";
import { useSessionOffers, type ResumeTeam } from "../../app/useSessionOffers";
import type { SessionRecord } from "../../domain/journal";
import type { SessionClaimKey } from "../../domain/deck";
import { presetPick, type SessionPreset } from "../../presentation/sessionPickView";
import { dirPresent, useDirPresence } from "../history/useDirPresence";
import { usePagedSessionSearch, type Page } from "../../app/usePagedSessionSearch";
import { useRuntimePart } from "../../app/runtimeContext";

export function useSessionPicker(deps: {
  /** The selected agent — null while none is there to pick (the catalog
   * loading, or no agent installed): nothing to list, scan or ask. */
  agentType: AgentType | null;
  startMode: SessionStartMode;
  /** The team a member would join, when the dialog is for one. */
  member: ResumeTeam | null;
  records: readonly SessionRecord[] | undefined;
  supportsResume: boolean;
  /** A session the picker opens on, already picked. */
  preset: SessionPreset | null;
  searchSessions(
    agent: AgentType,
    query: string,
    limit: number,
    offset: number,
  ): Promise<Page<SessionPickRow>>;
  sessionClaim(session: SessionClaimKey): "running" | "stopped" | null;
  liveOutside(
    agent: AgentType,
  ): Promise<{ ok: true; ids: ReadonlySet<string> } | { ok: false }>;
  /** A pick's title, offered to the Name field. */
  onPrefill(title: string): void;
}) {
  const {
    agentType,
    startMode,
    member,
    records,
    supportsResume,
    preset,
    searchSessions,
    sessionClaim,
    liveOutside,
    onPrefill,
  } = deps;
  const [sessionQuery, setSessionQuery] = useState("");
  const [picked, setPicked] = useState<SessionPickRow | null>(
    preset ? presetPick(preset) : null,
  );

  // The picker's options, paged through the SAME engine as the global browser
  // ([[usePagedSessionSearch]]) — the fetcher is scoped to the selected agent
  // and re-scopes when the user switches. Virtualization/paging were missing
  // here before: the list was capped at one page.
  const pagedSessions = usePagedSessionSearch<SessionPickRow>(
    useCallback(
      (query, limit, offset) =>
        agentType === null
          ? Promise.resolve({ rows: [], total: 0 })
          : searchSessions(agentType, query, limit, offset),
      [searchSessions, agentType],
    ),
  );
  const sessions = pagedSessions.rows;

  // Re-query as the user types, switches agent, or opens resume/fork. Skipped
  // for "new" (no picker shown); the shared engine debounces and pages.
  const { search: searchSessionsPage } = pagedSessions;
  // The engine's callback is rebuilt with the fetcher (and the fetcher with
  // the dialog's `searchSessions` prop, which the caller recreates). The
  // re-query trigger is the mode/agent/query, not the callback identity:
  // reading the latest one through a ref avoids a search on every render.
  const searchRef = useRef(searchSessionsPage);
  searchRef.current = searchSessionsPage;
  useEffect(() => {
    if (startMode === "new") return;
    searchRef.current(sessionQuery);
  }, [startMode, agentType, sessionQuery]);

  // The picker reads the INDEX, which nothing refreshed unless the history
  // browser was visited. DECLARE the need for the selected agent's store —
  // when the scan runs is the sessionIndexManager's call (it waits for
  // plugin registration on its own). Fires on open and on every agent
  // switch; typing never rescans.
  const sessionIndex = useRuntimePart("sessionIndex");
  useEffect(() => {
    if (agentType !== null) sessionIndex.ensureFresh(agentType);
  }, [sessionIndex, agentType]);

  // The declared scan lands in BATCHES — the picker's listing re-reads its
  // page-zero span on every revision bump so a long first catch-up fills
  // the list while it runs (the browser's twin, same snapshot). The FIRST
  // observation only records the baseline: the mount query above already
  // lists, and a re-fetch before any rows landed would be a duplicate.
  const index = useSyncExternalStore(sessionIndex.subscribe, sessionIndex.snapshot);
  const lastRevision = useRef<number | null>(null);
  const { refresh: refreshSessions } = pagedSessions;
  // The revision is the trigger; the mode and the refresh callback are read
  // from the current render so a mode switch does not re-fetch on its own.
  const refreshRef = useRef({ startMode, refreshSessions });
  refreshRef.current = { startMode, refreshSessions };
  useEffect(() => {
    const { startMode, refreshSessions } = refreshRef.current;
    const first = lastRevision.current === null;
    lastRevision.current = index.revision;
    if (first || startMode === "new") return;
    refreshSessions();
  }, [index.revision]);

  // A pick belongs to ONE agent's store — switching agents voids it (and the
  // typed filter; the fresh listing shouldn't open pre-narrowed). An
  // auto-filled (untouched) name came from that pick's title, so drop it too.
  // A SWITCH, not the first agent: a preset pick is the opening agent's.
  const pickedFor = useRef(agentType);
  // The prefill sink is the dialog's own function; read the current one.
  const prefillRef = useRef(onPrefill);
  prefillRef.current = onPrefill;
  useEffect(() => {
    if (pickedFor.current === agentType) return;
    pickedFor.current = agentType;
    setPicked(null);
    setSessionQuery("");
    prefillRef.current("");
  }, [agentType]);

  // Resume needs the session's directory alive — same gate as the browser.
  // The pick may be off the page, as a session the dialog opened on is.
  const pickedCwd = picked?.handle.cwd ?? null;
  const presenceCwds = useMemo(() => {
    if (startMode !== "resume") return [];
    const listed = sessions.map((s) => s.handle.cwd);
    return pickedCwd === null || listed.includes(pickedCwd) ? listed : [...listed, pickedCwd];
  }, [startMode, sessions, pickedCwd]);
  const presence = useDirPresence(presenceCwds);
  // Which sessions an OUTSIDE process holds, asked once per agent while a
  // resume picker is open — a second wave, never a delay to opening (the
  // registry costs a CLI spawn; the branch list arrives the same way).
  // `unknown` marks rows the registry could not speak to — blocked like a
  // busy row (resuming would just be refused), forkable like any other.
  const [liveOutsideIds, setLiveOutsideIds] = useState<ReadonlySet<string> | "unknown">("unknown");
  // The registry ask is injected; read the current one. Its trigger is the
  // resume mode and the agent, not the function's identity.
  const outsideRef = useRef(liveOutside);
  outsideRef.current = liveOutside;
  useEffect(() => {
    if (startMode !== "resume" || agentType === null) return;
    let cancelled = false;
    setLiveOutsideIds("unknown");
    outsideRef.current(agentType).then((answer) => {
      if (cancelled) return;
      setLiveOutsideIds(answer.ok ? answer.ids : "unknown");
    });
    return () => {
      cancelled = true;
    };
  }, [startMode, agentType]);

  const resumeFacts = useCallback((row: SessionPickRow) => ({
    claimed: sessionClaim(row.handle) !== null,
    supportsResume,
    busyOutside: liveOutsideIds !== "unknown" && liveOutsideIds.has(row.handle.sessionId),
    dirPresent: dirPresent(presence, row.handle.cwd),
  }), [sessionClaim, supportsResume, liveOutsideIds, presence]);
  const resumeBlockOf = useSessionOffers(
    startMode === "resume" ? member : null, records, sessions, picked, resumeFacts,
  );

  const pickSession = (row: SessionPickRow) => {
    // Ignore a click on a row from a DIFFERENT agent than the selected one —
    // reachable only on a row still rendered from the previous agent during the
    // search debounce window. `validPick` already blocks it downstream; this
    // also stops the Name from prefilling off a pick that can't be used.
    if (row.handle.agent !== agentType) return;
    setPicked(row);
    onPrefill(row.handle.title ?? "");
  };

  return {
    sessionQuery,
    setSessionQuery,
    picked,
    pagedSessions,
    sessions,
    resumeBlockOf,
    pickSession,
  };
}
