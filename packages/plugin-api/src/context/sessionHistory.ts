/** Shared session discovery and page reading for agent stores. */
import { errorMessage } from "./authoring.ts";
import type {
  AgentHistory,
  AgentSessionFacts,
  AgentSessionStub,
  TranscriptPage,
} from "./agents.ts";
import type { FsEntry, PluginFs } from "./services.ts";
import type { PluginLogger } from "./log.ts";
import type { WalkedSession } from "./sessionWalk.ts";

/** One agent's store, as only that agent can read it. */
export interface SessionStore {
  /**
   * Every session the store holds, stat-level — no content read.
   *
   * Throw if the store itself cannot be read. An unreadable part is
   * reported through `unreadable` and the walk goes on; a stub the store can
   * still name for it may be returned, which keeps it in the index.
   */
  enumerate(
    unreadable: (part: string, error?: unknown) => void,
  ): Promise<AgentSessionStub[]>;
  describe(ref: string): Promise<AgentSessionFacts>;
  content(ref: string): Promise<string>;
  readPage(ref: string, page: { offset: number; limit: number }): Promise<TranscriptPage>;
}

/** The whole history contract over one agent's store. `agent` names the
 * agent in the log lines a partial store owes its reader. */
export function sessionHistory(
  agent: string,
  log: PluginLogger,
  store: SessionStore,
): AgentHistory {
  return {
    // Partial reads keep the sessions found so far. A failed root read
    // must never look like a complete, empty store and authorize pruning.
    async listing() {
      let complete = true;
      try {
        const stubs = await store.enumerate((part, error) => {
          complete = false;
          log.warn(
            `${agent}: partial listing — ${part} unreadable${
              error === undefined ? "" : ` (${errorMessage(error)})`
            }`,
          );
        });
        return { stubs, complete };
      } catch (error) {
        log.warn(`${agent}: store root unreadable (${errorMessage(error)}) — nothing enumerated`);
        return { stubs: [], complete: false };
      }
    },
    describe: (ref) => store.describe(ref),
    content: (ref) => store.content(ref),
    transcriptPage: (ref, page) => store.readPage(ref, page),
  };
}

/** A walked page as the contract carries it. */
export function pageOfWalk(walked: WalkedSession<unknown>): TranscriptPage {
  return {
    entries: walked.turns,
    ...(walked.shortfall ? { shortfall: walked.shortfall } : {}),
  };
}

/** One directory's children for an enumeration: the entries, or null after
 * reporting the directory as an unreadable part. */
export async function readStoreDir(
  fs: Pick<PluginFs, "readDir">,
  path: string,
  unreadable: (part: string, error?: unknown) => void,
): Promise<FsEntry[] | null> {
  try {
    return await fs.readDir(path);
  } catch (error) {
    unreadable(path, error);
    return null;
  }
}

/** A session stub for one store file: the file is the ref, and its stat is
 * the change fingerprint. */
export function fileStub(sessionId: string, file: FsEntry): AgentSessionStub {
  return {
    sessionId,
    ref: file.path,
    mtime: file.mtime ?? 0,
    size: file.size ?? 0,
  };
}
