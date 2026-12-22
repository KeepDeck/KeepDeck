import { errorMessage, isJsonRecord, type AgentUsage, type JsonlRequest, type SessionFiles, type SessionTailDialect, type UsageCall, type UsageProof } from "@keepdeck/plugin-api";
import type { UsageEndRead } from "../ipc/generated/usage/UsageEndRead";
import { log } from "../ipc/log";
import { readSessionEnd, type EndRead } from "../ipc/usage";
import type { UsageAsk } from "../ipc/usageStatus";
import { sessionArming } from "./sessionArming";
import { foundFiles } from "./usageProof";
import { reportTimes } from "./usageProvenance";

export type EndAsk = Extract<UsageAsk, { kind: "readEnd" }>;

/** How an agent's files are read; null for one that is not there, its plugin
 * switched off for example. */
export type AgentReading = (agentId: string) => { usage: AgentUsage | undefined; status: SessionTailDialect<JsonlRequest, unknown> | undefined } | null;

/** Nothing is known of it, so it is to be asked for again another time. */
export const NOT_READ: UsageEndRead = { kind: "read", calls: [], whole: false };

/**
 * Reads what is at the end of a session's files, with no pane, plan or tail
 * of it: the ledger says which session, and from when.
 *
 * It says what it found, and decides nothing. A file that is gone is told
 * from one that cannot be read, for the ledger asks for the first no more.
 */
export function createEndReader(agents: AgentReading): (ask: EndAsk) => Promise<UsageEndRead> {
  /** The files of each agent's sessions, looked for once: an update asks for
   * the ends of hundreds of sessions, one after the other. */
  const looked = new Map<UsageProof, Promise<SessionFiles>>();
  const filesBy = (proof: UsageProof): Promise<SessionFiles> => {
    const known = looked.get(proof) ?? foundFiles(proof);
    looked.set(proof, known);
    return known;
  };

  return async ({ session, file, from }) => {
    const agent = agents(session.agent);
    if (agent === null) return NOT_READ;
    const { usage, status } = agent;
    let own: readonly string[] = file === null ? [] : [file];
    if (file === null) {
      if (!usage?.proof) return { kind: "noFile" };
      const { bySession, complete } = await filesBy(usage.proof);
      own = bySession.get(session.id) ?? [];
      if (own.length === 0) return complete ? { kind: "noFile" } : NOT_READ;
    }
    if (!usage?.tail) return NOT_READ;
    const { locate } = usage.tail;

    const calls: UsageCall[] = [];
    const linked = new Set<string>();
    let whole = true;
    /** Read one file, and say how that ended. The stores its records name are
     * left to be read after it. */
    const read = async (path: string): Promise<EndRead["ended"]> => {
      const { ended, reports } = await readSessionEnd(sessionArming(usage, status, { path, agent: session.agent, session: session.id, since: from }));
      const now = Date.now();
      for (const report of reports) {
        const said = isJsonRecord(report) ? usage.normalize(report, reportTimes(report, now).at) : null;
        calls.push(...(said?.calls ?? []));
        for (const id of said?.links ?? []) linked.add(id);
      }
      if (ended === "failed") whole = false;
      return ended;
    };

    let isThere = false;
    // One after the other: each can be hundreds of megabytes.
    for (const path of own) isThere = (await read(path)) !== "gone" || isThere;
    const seen = new Set(own);
    // A set hands over what is added while it is gone through, once each.
    for (const id of linked) {
      try {
        const path = (await locate?.(id)) ?? null;
        if (path === null || seen.has(path)) continue;
        seen.add(path);
        await read(path);
      } catch (error) {
        log.warn("web:usage", `a store that a session names cannot be read: ${errorMessage(error)}`);
        whole = false;
      }
    }
    return isThere || calls.length > 0 || !whole ? { kind: "read", calls, whole } : { kind: "noFile" };
  };
}
