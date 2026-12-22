import { errorMessage } from "@keepdeck/plugin-api";
import type { UsageRepairOffer } from "../ipc/generated/usage/UsageRepairOffer";
import type { UsageRepairOutcome } from "../ipc/generated/usage/UsageRepairOutcome";
import type { UsageRepairPick } from "../ipc/generated/usage/UsageRepairPick";
import type { UsageRepairs } from "../ipc/generated/usage/UsageRepairs";
import type { UsageSession } from "../ipc/generated/usage/UsageSession";
import type { UsageSessionFile } from "../ipc/generated/usage/UsageSessionFile";
import type { UsageSessionFiles } from "../ipc/generated/usage/UsageSessionFiles";
import { log } from "../ipc/log";
import type { RepairAttempt } from "../presentation/stats/repairView";

export interface UsageRepairSnapshot {
  /** Null until the core told. */
  repairs: UsageRepairs | null;
  /** A decision is being carried out. */
  busy: boolean;
  last: RepairAttempt | null;
  /** The copy of the history that was made last. */
  copy: string | null;
}

export interface UsageRepairFeed {
  /** Hear what the core tells. */
  start(): void;
  apply(picks: readonly UsageRepairPick[]): Promise<void>;
  keep(offers: readonly UsageRepairOffer[]): Promise<void>;
  undo(ids: readonly number[]): Promise<void>;
  /** What became of the last decision was read. */
  forget(): void;
  getSnapshot(): UsageRepairSnapshot;
  subscribe(listener: () => void): () => void;
  dispose(): void;
}

export interface UsageRepairDoors {
  apply(picks: readonly UsageRepairPick[], files: readonly UsageSessionFiles[]): Promise<UsageRepairOutcome>;
  keep(offers: readonly UsageRepairOffer[]): Promise<UsageRepairOutcome>;
  undo(ids: readonly number[]): Promise<UsageRepairOutcome>;
}

export interface UsageRepairPorts {
  ledger: {
    repairs(): UsageRepairs | null;
    subscribe(listener: () => void): () => void;
  };
  /** What a session's files say now; none where they cannot be read. */
  files(session: UsageSession): Promise<UsageSessionFile[]>;
  doors: UsageRepairDoors;
}

/**
 * What an older build counted twice, as the core tells it, and what the reader
 * does about a line. The core carries it out, and tells the lines as they are
 * then.
 */
export function createUsageRepairFeed({ ledger, files, doors }: UsageRepairPorts): UsageRepairFeed {
  let snapshot: UsageRepairSnapshot = { repairs: null, busy: false, last: null, copy: null };
  const listeners = new Set<() => void>();
  let stop: (() => void) | null = null;
  let started = false;
  let disposed = false;
  /** One decision after the other. */
  let queue: Promise<void> = Promise.resolve();

  function publish(next: Partial<UsageRepairSnapshot>): void {
    snapshot = { ...snapshot, ...next };
    for (const listener of [...listeners]) listener();
  }

  function inTurn(work: () => Promise<void>): Promise<void> {
    queue = queue.then(async () => {
      if (disposed) return;
      await work().catch((error: unknown) => log.warn("web:usage", `double counts: ${errorMessage(error)}`));
    });
    return queue;
  }

  /** Files that cannot be read prove nothing, and stop nothing else. */
  async function read(session: UsageSession): Promise<UsageSessionFile[]> {
    try {
      return await files(session);
    } catch (error) {
      log.warn("web:usage", `no files of a session to look through for double counts: ${errorMessage(error)}`);
      return [];
    }
  }

  function heard(): void {
    const repairs = ledger.repairs();
    if (repairs !== snapshot.repairs) publish({ repairs });
  }

  function decide(did: RepairAttempt["did"], carryOut: () => Promise<UsageRepairOutcome>): Promise<void> {
    publish({ busy: true, last: null });
    return inTurn(async () => {
      let outcome: UsageRepairOutcome | null = null;
      try {
        outcome = await carryOut();
      } catch (error) {
        log.warn("web:usage", `a decision on double counts failed: ${errorMessage(error)}`);
      }
      const copy = outcome?.kind === "decided" ? outcome.copy : null;
      publish({ busy: false, last: { did, outcome }, ...(copy !== null && { copy }) });
    });
  }

  return {
    start() {
      if (started) return;
      started = true;
      stop = ledger.subscribe(heard);
      // It may have been told before anybody was here.
      heard();
    },
    apply(picks) {
      const offered = distinct(picks.flatMap((pick) => (pick.kind === "offered" ? [pick.session] : [])));
      return decide("apply", async () => {
        const anew: UsageSessionFiles[] = [];
        for (const session of offered) anew.push({ session, files: await read(session) });
        return doors.apply(picks, anew);
      });
    },
    keep: (offers) => decide("keep", () => doors.keep(offers)),
    undo: (ids) => decide("undo", () => doors.undo(ids)),
    forget: () => publish({ last: null }),
    getSnapshot: () => snapshot,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    dispose() {
      disposed = true;
      stop?.();
      stop = null;
      listeners.clear();
    },
  };
}

function distinct(sessions: readonly UsageSession[]): UsageSession[] {
  return [...new Map(sessions.map((session) => [JSON.stringify([session.agent, session.id]), session])).values()];
}
