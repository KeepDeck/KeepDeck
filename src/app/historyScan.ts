import {
  CONTENT_CAP,
  type AgentHistory,
  type AgentSessionFacts,
  type AgentSessionStub,
  errorMessage,
} from "@keepdeck/plugin-api";
import { readNothing } from "../domain/history/unread";
import {
  indexCarry,
  indexMergeStore,
  indexPrune,
  indexRefs,
  indexUpsert,
  type IndexRowInput,
  type PrunedKey,
} from "../ipc/history";
import { log } from "../ipc/log";

/** How many changed sessions are described/read per upsert batch — bounds
 * memory on a first-ever scan of a thousand-session store. */
const BATCH = 16;

export interface HistorySource {
  agentId: string;
  history: AgentHistory;
  aliases?: string[];
}

/**
 * Give the facts' mark a reader.
 *
 * The circle traded the index schema for this line: the mark deliberately does
 * NOT go into `index.sqlite`, because a stored mark outlives the reading that
 * produced it and starts lying after the first rescan. The price of that
 * refusal was saying it here — and until now the price went unpaid, so the
 * field was produced and buried in one commit.
 *
 * A RARE LINE ABOUT A RARE READING, NOT A COMPLETENESS GAUGE. It can only
 * speak on the slow branch of claude's describe, where a missing index entry
 * forces the full read. codex describes from a 256 KB head and kimi from
 * `state.json`; neither ever touches a body, so neither will ever reach this.
 * Its ABSENCE therefore proves nothing about a session — do not build a
 * watchdog on the silence. It is worth having anyway: without it the scan's
 * vocabulary has no word at all for "describe under-read", and that event is
 * real. A rarely spoken truth and a mute one are different things.
 *
 * The verb is the differentiator. `describe read` names the reading that fell
 * short — the plugin's own — and never stands in for `indexed text capped`,
 * which belongs to the host trimming an honest full answer afterwards. Two
 * readings, two sentences; neither fits the other's place.
 */
function nameShortfall(
  agentId: string,
  sessionId: string,
  facts: AgentSessionFacts,
): void {
  for (const short of facts.shortfall ?? []) {
    if (short.kind !== "bytes") continue;
    log.warn(
      "web:history",
      `${agentId} ${sessionId}: describe read ${short.readBytes} of ${short.size} bytes` +
        ` — facts may be incomplete, indexing continued`,
    );
  }
}

/** Injected index ops (the ipc surface) — swapped in tests. */
export interface ScanIndexOps {
  merge?: typeof indexMergeStore;
  refs: typeof indexRefs;
  upsert: typeof indexUpsert;
  carry: typeof indexCarry;
  prune: typeof indexPrune;
}
export const defaultScanOps: ScanIndexOps = {
  refs: indexRefs,
  upsert: indexUpsert,
  carry: indexCarry,
  prune: indexPrune,
};

/** A changed session the scan has read: indexed from what it said, or
 * nothing at all said, and indexed from what was known of it. */
type Scanned =
  | { kind: "read"; row: IndexRowInput }
  | { kind: "unread"; stub: AgentSessionStub; facts: AgentSessionFacts };

/**
 * Index sessions the plugin could not read a byte of (task-417). One the
 * index already holds keeps everything read of it before, and only moves to
 * its new ref. One it has never held gets what its stub says and nothing
 * more: listed, resumable, untitled until it reads again. Refusing it
 * instead would stop the prune for as long as the file stays unreadable.
 */
async function indexUnread(
  agentId: string,
  unread: { stub: AgentSessionStub; facts: AgentSessionFacts }[],
  ops: ScanIndexOps,
): Promise<IndexRowInput[]> {
  if (unread.length === 0) return [];
  const indexed = await ops.carry(
    agentId,
    unread.map(({ stub, facts }) => ({
      sessionId: stub.sessionId,
      reference: stub.ref,
      transcriptPath: facts.transcriptPath ?? null,
      mtime: stub.mtime,
      size: stub.size,
    })),
  );
  const newcomers = unread.filter((_, at) => indexed[at] !== true);
  log.info(
    "web:history",
    `${agentId}: ${unread.length} sessions not readable — ${unread.length - newcomers.length} kept what was indexed, ${newcomers.length} indexed by name only`,
  );
  return newcomers.map(({ stub, facts }) => ({
    sessionId: stub.sessionId,
    reference: stub.ref,
    cwd: facts.cwd,
    title: facts.title ?? null,
    transcriptPath: facts.transcriptPath ?? null,
    mtime: stub.mtime,
    size: stub.size,
    content: "",
  }));
}

/** What one enumeration returned: the stubs read, whether the walk saw
 * the WHOLE store (prune asks `complete`), and whether the stubs came
 * from the legacy `list()` — whose degraded empty answer must keep a
 * guard the `listing()` contract makes unnecessary. */
interface Enumeration {
  stubs: AgentSessionStub[];
  complete: boolean;
  legacy: boolean;
}

/** One scan pass's report: which sessions the index LOST (pruned) —
 * the per-key invalidation signal for answer caches. */
export interface ScanReport {
  dropped: PrunedKey[];
}

/** Enumerate one agent's store: `listing()` when the plugin can report
 * its own partial state, else the legacy `list()` whose successful read
 * has always meant "complete enough to prune".
 *
 * A `listing()` REFUSAL falls back to `list()` rather than failing the
 * agent. A slow external guest hitting the realm's call timeout is the
 * ordinary route to that refusal, it can be PERMANENT — and without the
 * fallback the agent's history would never update again, silently,
 * which is exactly the freeze this scan exists to end. The retry is
 * cheap: enumeration walks directories and never reads file contents,
 * so the second pass costs milliseconds, not the megabytes the heavy
 * describe/content phase would. */
async function enumerate(
  agentId: string,
  history: AgentHistory,
): Promise<Enumeration> {
  if (typeof history.listing === "function") {
    try {
      const { stubs, complete } = await history.listing();
      return { stubs, complete: complete === true, legacy: false };
    } catch (e) {
      log.warn(
        "web:history",
        `${agentId}: listing() failed (${errorMessage(e)}) — falling back to list()`,
      );
    }
  }
  return { stubs: await history.list(), complete: true, legacy: true };
}

async function readRow(
  history: AgentHistory,
  stub: AgentSessionStub,
  facts: AgentSessionFacts,
): Promise<IndexRowInput> {
  return {
    sessionId: stub.sessionId,
    reference: stub.ref,
    cwd: facts.cwd,
    title: facts.title ?? null,
    transcriptPath: facts.transcriptPath ?? null,
    mtime: stub.mtime,
    size: stub.size,
    content: (await history.content(stub.ref)).slice(0, CONTENT_CAP),
  };
}

/** Resolve divergent cached versions from the live store only. A refusal
 * must exit the entire store pass before ordinary upserts or pruning. */
async function mergeAliases(
  source: HistorySource,
  listing: Enumeration,
  merge: typeof indexMergeStore,
): Promise<boolean> {
  const { agentId, history } = source;
  let moved = false;
  for (const alias of source.aliases ?? []) {
    let result = await merge(agentId, alias, []);
    if (result.status === "conflicts") {
      if (!listing.complete || listing.legacy) throw new Error("incomplete history, merge deferred");
      const stubs = new Map(listing.stubs.map((stub) => [stub.sessionId, stub]));
      const fresh: IndexRowInput[] = [];
      for (const id of result.ids) {
        const stub = stubs.get(id);
        if (!stub) throw new Error(`missing session ${id}, merge deferred`);
        const facts = await history.describe(stub.ref);
        if (facts.shortfall?.length) throw new Error(`partial session ${id}, merge deferred`);
        fresh.push(await readRow(history, stub, facts));
      }
      result = await merge(agentId, alias, fresh);
      if (result.status === "conflicts") throw new Error("history changed, merge deferred");
    }
    if (result.status === "merged") {
      moved = true;
      log.info("web:history", `Merged ${alias} into ${agentId}, backup at ${result.backup}`);
    }
  }
  return moved;
}

/**
 * One incremental scan pass ([F8] browser): per agent, diff the plugin's
 * stat-level enumeration against the index by (ref, mtime, size), open
 * ONLY the new/changed sessions (`describe` + `content`), upsert, then
 * prune refs that vanished from the store — but only when the
 * enumeration claims to have seen the WHOLE store; a partial pass
 * indexes what it read and deletes nothing. A failing agent logs and
 * skips — one broken store must not hide the other three.
 */
export async function scanAgentHistories(
  sources: HistorySource[],
  ops: ScanIndexOps = defaultScanOps,
  /** Fires after every landed batch — lets the browser refresh its listing
   * while a long first-ever scan is still filling the index. A PARTIAL
   * pass still fires it: a picker refreshed with some sessions beats one
   * frozen on stale data. */
  onProgress?: () => void,
): Promise<ScanReport> {
  const dropped: PrunedKey[] = [];
  for (const source of sources) {
    const { agentId, history } = source;
    try {
      const listing = await enumerate(agentId, history);
      const { stubs, complete, legacy } = listing;
      const moved = source.aliases?.length
        ? await mergeAliases(source, listing, ops.merge ?? indexMergeStore)
        : false;
      if (moved) onProgress?.();
      const stored = new Map(
        (await ops.refs(agentId)).map((r) => [r.reference, r]),
      );
      const changed = stubs.filter((stub) => {
        const seen = stored.get(stub.ref);
        return !seen || seen.mtime !== stub.mtime || seen.size !== stub.size;
      });
      let refusedSessions = 0;
      for (let at = 0; at < changed.length; at += BATCH) {
        const batch = changed.slice(at, at + BATCH);
        const scanned = await Promise.all(
          batch.map(async (stub): Promise<Scanned | null> => {
            try {
              const facts = await history.describe(stub.ref);
              if (readNothing(facts)) return { kind: "unread", stub, facts };
              nameShortfall(agentId, stub.sessionId, facts);
              return { kind: "read", row: await readRow(history, stub, facts) };
            } catch (e) {
              refusedSessions += 1;
              log.warn(
                "web:history",
                `${agentId} ${stub.sessionId}: skipped — ${errorMessage(e)}`,
              );
              return null;
            }
          }),
        );
        const usable = [
          ...scanned.flatMap((s) => (s?.kind === "read" ? [s.row] : [])),
          ...(await indexUnread(
            agentId,
            scanned.flatMap((s) => (s?.kind === "unread" ? [s] : [])),
            ops,
          )),
        ];
        if (usable.length > 0) {
          await ops.upsert(agentId, usable);
          onProgress?.();
        }
      }
      // Retain every migrated key for at least the first complete pass.
      if (moved) continue;
      // An empty LEGACY listing over a NON-empty index is ambiguous: a
      // legacy `list()` degrades a read failure (permissions, a detached
      // volume, a moved store) to [], which reads exactly like "the CLI
      // deleted every session". Pruning on that would wipe the agent's
      // whole history from the browser until a full re-scan rebuilds it
      // session by session. Skip — a real store this size going to zero
      // is rare enough that one stale listing until the next scan is
      // the cheaper wrong answer. A `listing()` answer carries its own
      // integrity signal — [] with complete:true there means the store
      // really did go to zero — so the guard narrows to the legacy path.
      if (legacy && stubs.length === 0 && stored.size > 0) {
        log.warn(
          "web:history",
          `${agentId}: empty listing over ${stored.size} indexed sessions — prune skipped (unreadable store?)`,
        );
        continue;
      }
      // A partial pass deletes nothing, and never silently: whatever the
      // plugin's per-directory warnings didn't already name, this line
      // keeps visible for plugins that skip their own logging.
      if (!complete) {
        log.warn("web:history", `${agentId}: partial listing — nothing pruned`);
        continue;
      }
      // A per-session refusal makes ingestion incomplete. Conservatively
      // do not authorize destructive prune from that pass; retry on a
      // later scan.
      if (refusedSessions > 0) {
        log.warn(
          "web:history",
          `${agentId}: ${refusedSessions} sessions refused — nothing pruned`,
        );
        continue;
      }
      const droppedKeys = await ops.prune(
        agentId,
        stubs.map((stub) => stub.ref),
      );
      if (droppedKeys.length > 0) onProgress?.();
      dropped.push(...droppedKeys);
    } catch (e) {
      log.warn(
        "web:history",
        `${agentId} history scan failed: ${errorMessage(e)}`,
      );
    }
  }
  return { dropped };
}
