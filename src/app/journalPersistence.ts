import {
  foldJournal,
  lastRan,
  sameSession,
  snapshotJournal,
  type JournalRecords,
  type JournalSlice,
} from "../domain/journal";
import {
  decodeJournalLines,
  encodeJournalEvent,
  shouldCompactJournal,
} from "../domain/journal/persist";
import { appendJournal, compactJournal, loadJournal, pruneJournal } from "../ipc/journal";
import { log } from "../ipc/log";
import { bindSession, findWorkspace, paneResumeSessionId, type Workspace } from "../domain/deck";
import type { MissingBinding } from "../ipc/generated/lifecycle/MissingBinding";
import { createDeckActions } from "./deckActions";
import type { DeckPersistence } from "./deckPersistence";
import type { DeckStore } from "./deckStore";
import type { AgentType } from "../domain/agents";
import { errorMessage, type ModelChoice } from "@keepdeck/plugin-api";

interface LoadedJournal {
  records: JournalRecords;
  compaction?: { source: string[]; workspaces: Set<string> };
  closeMarkers: Set<string>;
  complete: boolean;
  lines: number | null;
  incomplete?: StoredJournal["incomplete"];
}

/** What the journal's file held when the app started. */
export interface StoredJournal {
  records: JournalRecords;
  /** It has lines of a newer build, which this one cannot read. */
  foreign: boolean;
  /** Present if any line could not be decoded or uniquely addressed. */
  incomplete?: {
    garbage: number;
    foreign: number;
    ambiguous: { wsId: string; sessionId: string }[];
  };
}

function readLines(lines: string[]) {
  const { events, cleanupLines, garbage, foreign } = decodeJournalLines(lines);
  const { records, ambiguous } = foldJournal(events);
  const incomplete = garbage || foreign || ambiguous.length ? { garbage, foreign, ambiguous } : undefined;
  return { records, cleanupLines, incomplete, foreign: foreign > 0 };
}

function sameLines(first: string[], second: string[]): boolean {
  return first.length === second.length && first.every((line, index) => line === second[index]);
}

/** Folder checks rely on these durable bindings, including the absence of
 * any additional binding. The file may also hold rows of absent projects. */
function sameBindings(workspaces: readonly Workspace[], first: JournalRecords, second: JournalRecords): boolean {
  return workspaces.every(({ id }) => {
    const expected = first[id] ?? [];
    const actual = second[id] ?? [];
    return expected.length === actual.length && expected.every((binding, index) => {
      const other = actual[index];
      return sameSession(binding, other) && binding.cwd === other.cwd && binding.boundAt === other.boundAt &&
        binding.teamId === other.teamId && binding.branch === other.branch;
    });
  });
}

/** What a conversation last ran on, or undefined when nobody knows. */
export type LastModel = (agent: AgentType, sessionId: string) => Promise<ModelChoice | undefined>;

export interface JournalPersistence {
  /** The file as it was read; null when it could not be. */
  read: Promise<StoredJournal | null>;
  /** The live index, including unflushed changes. The line count is a
   * receipt for the index only once the entire outbox has landed. */
  current(): Pick<StoredJournal, "records" | "incomplete"> & { journalLines: number | null };
  /** The model and the effort a conversation last ran on. It waits for the
   * file; one that cannot be read tells nothing. */
  lastModel: LastModel;
  dispose(): void;
}

/** App-lifetime owner of journal load, hydrate, compaction and append order. */
export function createJournalPersistence(
  deck: DeckStore,
  persistence: DeckPersistence,
  missingBindings?: () => readonly MissingBinding[] | undefined,
): JournalPersistence {
  const actions = createDeckActions(deck);
  let loaded: LoadedJournal | null = null;
  let hydrateStarted = false;
  let hydrated = false;
  let writing = false;
  let disposed = false;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  let pruneRetry: ReturnType<typeof setTimeout> | null = null;
  let recountAfterAppend = false;
  const pendingCloses = new Set<string>();

  function clearRetry(): void {
    if (retryTimer === null) return;
    globalThis.clearTimeout(retryTimer);
    retryTimer = null;
  }

  function drain(): void {
    if (disposed) return;
    void hydrateIfReady();
    const { frozen, savedWorkspaces } = persistence.getSnapshot();
    const { journal: { records, tail }, workspaces } = deck.getSnapshot();
    if (!hydrated || frozen !== null || writing) return;
    if (tail.length === 0) {
      if (pendingCloses.size === 0 || !savedWorkspaces || pruneRetry !== null) return;
      const live = deck.lifecycleRoots();
      const closed: string[] = [];
      for (const id of pendingCloses) {
        if (!savedWorkspaces.has(id) && !live.has(id)) closed.push(id);
      }
      if (closed.length > 0) void prune(closed, workspaces, records);
      return;
    }
    writing = true;
    const count = tail.length;
    void appendJournal(tail.map(encodeJournalEvent)).then(
      async () => {
        if (disposed) return;
        if (loaded && loaded.lines !== null) loaded.lines += count;
        // A failed append can reach disk before its error, or can tear a
        // line. Read back the successful retry before issuing another count.
        if (recountAfterAppend && loaded) {
          try {
            const physical = await loadJournal();
            if (disposed) return;
            const recovered = readLines(physical);
            loaded.lines = sameBindings(workspaces, records, recovered.records) ? physical.length : null;
            loaded.incomplete = recovered.incomplete;
            recountAfterAppend = false;
          } catch (error) {
            log.warn("web:journal", `journal recount failed: ${errorMessage(error)}`);
          }
        }
        if (disposed) return;
        writing = false;
        for (const event of tail) {
          if (event.e === "wsClosing") pendingCloses.add(event.wsId);
        }
        actions.journalFlushed(count);
        drain();
      },
      (error) => {
        if (disposed) return;
        writing = false;
        if (loaded && loaded.lines !== null) {
          loaded.lines = null;
          recountAfterAppend = true;
        }
        log.warn(
          "web:journal",
          `journal append failed: ${errorMessage(error)}`,
        );
        clearRetry();
        retryTimer = globalThis.setTimeout(() => {
          retryTimer = null;
          drain();
        }, 2000);
      },
    );
  }

  async function prune(closed: string[], workspaces: readonly Workspace[], records: JournalRecords): Promise<void> {
    writing = true;
    try {
      const expected = await loadJournal();
      const { frozen, savedWorkspaces } = persistence.getSnapshot();
      if (disposed || frozen !== null || !savedWorkspaces) return;
      const { records: stored, cleanupLines, incomplete } = readLines(expected);
      const live = deck.lifecycleRoots();
      const eligible = new Set<string>();
      for (const id of closed) {
        if (!savedWorkspaces.has(id) && !live.has(id)) eligible.add(id);
      }
      for (const { wsId } of incomplete?.ambiguous ?? []) eligible.delete(wsId);
      const verified = sameBindings(workspaces, records, stored);
      const count = await pruneJournal(expected, cleanupLines, [...eligible]);
      if (loaded && !disposed) {
        loaded.lines = verified ? count : null;
        loaded.incomplete = incomplete;
        recountAfterAppend = false;
      }
      for (const id of closed) pendingCloses.delete(id);
    } catch (error) {
      if (disposed) return;
      if (loaded) loaded.lines = null;
      log.warn("web:journal", `journal cleanup failed: ${errorMessage(error)}`);
      pruneRetry = globalThis.setTimeout(() => {
        pruneRetry = null;
        drain();
      }, 2000);
    } finally {
      writing = false;
      drain();
    }
  }

  async function hydrateIfReady(): Promise<void> {
    const state = persistence.getSnapshot();
    if (
      hydrateStarted ||
      state.restoring ||
      state.waitingForHost ||
      state.frozen !== null ||
      loaded === null
    ) {
      return;
    }
    hydrateStarted = true;
    const { compaction, closeMarkers } = loaded;
    const savedWorkspaces = state.load === "loaded" ? state.savedWorkspaces : undefined;
    if (savedWorkspaces) {
      const live = deck.lifecycleRoots();
      for (const id of closeMarkers) {
        if (!savedWorkspaces.has(id) && !live.has(id)) pendingCloses.add(id);
      }
    }
    // The host's cold read may predate this page or a reporter's binding.
    // Recheck the exact key against both indexes before replaying a gap.
    let restored: JournalSlice = { records: loaded.records, tail: [] };
    const { workspaces, journal } = deck.getSnapshot();
    const gaps = loaded.complete ? missingBindings?.() : undefined;
    for (const { workspace, pane: id, conversation } of gaps ?? []) {
      const ws = findWorkspace(workspaces, workspace);
      const pane = ws?.panes.find(p => p.id === id);
      if (!ws || pane?.start?.kind !== "fixed" || !pane.session || pane.agentType !== conversation.agent ||
          paneResumeSessionId(pane) !== conversation.session) continue;
      const key = { agent: conversation.agent, sessionId: conversation.session };
      if (restored.records[workspace]?.some(r => sameSession(r, key)) ||
          journal.records[workspace]?.some(r => sameSession(r, key))) continue;
      restored = bindSession(restored, ws, pane, pane.session);
    }
    // Install the outbox before yielding to compaction. Even a close during
    // that write must wait for the missing bound to reach disk.
    actions.hydrateJournal(restored, loaded.complete);
    // Size-based snapshots must leave unconfirmed projects and uninterpreted
    // fields alone. The targeted rewrite copies survivors byte-for-byte.
    if (compaction && savedWorkspaces && [...compaction.workspaces].every((id) => savedWorkspaces.has(id))) {
      const { source } = compaction;
      const lines = snapshotJournal(loaded.records).map(encodeJournalEvent);
      try {
        await compactJournal(lines, source);
        loaded.lines = lines.length;
      } catch (error) {
        loaded.lines = null;
        log.warn(
          "web:journal",
          `journal compact failed: ${errorMessage(error)}`,
        );
        // A failed atomic write leaves the old file in place. A lost reply
        // can also mean the new snapshot landed. Verify before either count.
        try {
          const physical = await loadJournal();
          if (sameLines(physical, source) || sameLines(physical, lines)) loaded.lines = physical.length;
        } catch (readError) {
          log.warn("web:journal", `journal recount failed: ${errorMessage(readError)}`);
        }
      }
    }
    if (disposed) return;
    loaded.compaction = undefined;
    loaded.closeMarkers.clear();
    hydrated = true;
    drain();
  }

  const unsubscribeDeck = deck.subscribe(drain);
  const unsubscribePersistence = persistence.subscribe(drain);

  const read = loadJournal()
    .then((lines) => {
      if (disposed) return null;
      const { records, cleanupLines, incomplete, foreign } = readLines(lines);
      const recordCount = Object.values(records).reduce((count, list) => count + list.length, 0);
      const closeMarkers = new Set<string>();
      let workspaces = shouldCompactJournal(lines.length, recordCount, incomplete !== undefined)
        ? new Set<string>() : undefined;
      for (const line of cleanupLines) {
        if (line.kind === "close") closeMarkers.add(line.workspace);
        if (line.kind === "history") workspaces?.add(line.workspace);
        else workspaces = undefined;
      }
      if (incomplete) {
        log.warn(
          "web:journal",
          `journal.jsonl: ${incomplete.garbage} garbage / ${incomplete.foreign} foreign / ${incomplete.ambiguous.length} ambiguous line(s) skipped`,
        );
      }
      loaded = {
        records,
        ...(workspaces && { compaction: { source: lines, workspaces } }),
        closeMarkers,
        lines: lines.length,
        incomplete,
        complete: incomplete === undefined,
      };
      drain();
      return { records, foreign, incomplete };
    })
    .catch((error) => {
      if (disposed) return null;
      log.warn(
        "web:journal",
        `journal load failed: ${errorMessage(error)}`,
      );
      loaded = { records: {}, closeMarkers: new Set(), complete: false, lines: null };
      drain();
      return null;
    });

  return {
    read,
    current() {
      const { records, tail } = deck.getSnapshot().journal;
      return {
        records,
        incomplete: loaded?.incomplete,
        journalLines: hydrated && loaded && !disposed && !writing && tail.length === 0 ? loaded.lines : null,
      };
    },
    async lastModel(agent, sessionId) {
      const stored = await read;
      const { records } = deck.getSnapshot().journal;
      // Once the file is in the deck, only the deck is current.
      return lastRan(hydrated || !stored ? [records] : [records, stored.records], agent, sessionId);
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      clearRetry();
      if (pruneRetry !== null) globalThis.clearTimeout(pruneRetry);
      unsubscribeDeck();
      unsubscribePersistence();
    },
  };
}
