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
import { appendJournal, compactJournal, loadJournal } from "../ipc/journal";
import { log } from "../ipc/log";
import { bindSession, findWorkspace, paneResumeSessionId } from "../domain/deck";
import type { MissingBinding } from "../ipc/generated/lifecycle/MissingBinding";
import { createDeckActions } from "./deckActions";
import type { DeckPersistence } from "./deckPersistence";
import type { DeckStore } from "./deckStore";
import type { AgentType } from "../domain/agents";
import { errorMessage, type ModelChoice } from "@keepdeck/plugin-api";

interface LoadedJournal {
  records: JournalRecords;
  compact: boolean;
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
  let appending = false;
  let disposed = false;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;

  function clearRetry(): void {
    if (retryTimer === null) return;
    globalThis.clearTimeout(retryTimer);
    retryTimer = null;
  }

  function drain(): void {
    if (disposed) return;
    void hydrateIfReady();
    const { frozen } = persistence.getSnapshot();
    const tail = deck.getSnapshot().journal.tail;
    if (!hydrated || frozen !== null || appending || tail.length === 0) return;
    appending = true;
    const count = tail.length;
    void appendJournal(tail.map(encodeJournalEvent)).then(
      () => {
        if (disposed) return;
        appending = false;
        if (loaded && loaded.lines !== null) loaded.lines += count;
        actions.journalFlushed(count);
        drain();
      },
      (error) => {
        if (disposed) return;
        appending = false;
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
    if (loaded.compact) {
      try {
        const lines = snapshotJournal(loaded.records).map(encodeJournalEvent);
        await compactJournal(lines);
        loaded.lines = lines.length;
      } catch (error) {
        log.warn(
          "web:journal",
          `journal compact failed: ${errorMessage(error)}`,
        );
      }
    }
    if (disposed) return;
    hydrated = true;
    drain();
  }

  const unsubscribeDeck = deck.subscribe(drain);
  const unsubscribePersistence = persistence.subscribe(drain);

  const read = loadJournal()
    .then((lines) => {
      if (disposed) return null;
      const { events, garbage, foreign } = decodeJournalLines(lines);
      const { records, ambiguous } = foldJournal(events);
      const incomplete = garbage || foreign || ambiguous.length ? { garbage, foreign, ambiguous } : undefined;
      if (incomplete) {
        log.warn(
          "web:journal",
          `journal.jsonl: ${garbage} garbage / ${foreign} foreign / ${ambiguous.length} ambiguous line(s) skipped`,
        );
      }
      const recordCount = Object.values(records).reduce(
        (count, list) => count + list.length,
        0,
      );
      loaded = {
        records,
        lines: lines.length,
        incomplete,
        complete: incomplete === undefined,
        compact: shouldCompactJournal(lines.length, recordCount, incomplete !== undefined),
      };
      drain();
      return { records, foreign: foreign > 0, incomplete };
    })
    .catch((error) => {
      if (disposed) return null;
      log.warn(
        "web:journal",
        `journal load failed: ${errorMessage(error)}`,
      );
      loaded = { records: {}, compact: false, complete: false, lines: null };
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
        journalLines: hydrated && loaded && !disposed && tail.length === 0 ? loaded.lines : null,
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
      unsubscribeDeck();
      unsubscribePersistence();
    },
  };
}
