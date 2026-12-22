import { errorMessage } from "@keepdeck/plugin-api";
import type { UsageRepairOffer } from "../ipc/generated/usage/UsageRepairOffer";
import type { UsageRepairOutcome } from "../ipc/generated/usage/UsageRepairOutcome";
import type { UsageRepairPick } from "../ipc/generated/usage/UsageRepairPick";
import type { UsageRepairs } from "../ipc/generated/usage/UsageRepairs";
import type { UsageSession } from "../ipc/generated/usage/UsageSession";
import type { UsageSessionFile } from "../ipc/generated/usage/UsageSessionFile";
import type { UsageSessionFiles } from "../ipc/generated/usage/UsageSessionFiles";
import { log } from "../ipc/log";
import type { UsageAsk } from "../ipc/usageStatus";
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
  /** Hear what the core tells, and read what it asks for. */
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
  /** The page can read files, and answers whenever it is asked for some. */
  pageReads(): Promise<void>;
  filesRead(attempt: number, files: readonly UsageSessionFile[]): Promise<void>;
  apply(picks: readonly UsageRepairPick[], files: readonly UsageSessionFiles[]): Promise<UsageRepairOutcome>;
  keep(offers: readonly UsageRepairOffer[]): Promise<UsageRepairOutcome>;
  undo(ids: readonly number[]): Promise<UsageRepairOutcome>;
}

export interface UsageRepairPorts {
  ledger: {
    repairs(): UsageRepairs | null;
    subscribe(listener: () => void): () => void;
    onAsk(listener: (ask: UsageAsk) => void): () => void;
  };
  /** Settles once every agent there is said how its files are read: before
   * that, a session would pass for one without a file. */
  agentsLoaded(): Promise<void>;
  files(session: UsageSession): Promise<UsageSessionFile[]>;
  doors: UsageRepairDoors;
}

/**
 * What an older build counted twice, as the core tells it. Which sessions are
 * looked through, and when, is the core's to say: it asks for the files of one
 * after the other, and they are read here, with or without a screen that shows
 * what comes of it. What to do about a line is the reader's; the core carries
 * it out, and tells the lines as they are then.
 */
export function createUsageRepairFeed({ ledger, agentsLoaded, files, doors }: UsageRepairPorts): UsageRepairFeed {
  let snapshot: UsageRepairSnapshot = { repairs: null, busy: false, last: null, copy: null };
  const listeners = new Set<() => void>();
  let stops: (() => void)[] = [];
  let started = false;
  let disposed = false;
  /** One thing after the other: the files of a session can be tens of thousands
   * of rows. */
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

  /** The core waits for the answer before it asks for another session, so there
   * is one whatever happens. */
  async function answer(attempt: number, session: UsageSession): Promise<void> {
    const found = await read(session);
    if (disposed) return;
    try {
      await doors.filesRead(attempt, found);
    } catch (error) {
      log.warn("web:usage", `the files of a session could not be handed over: ${errorMessage(error)}`);
      await doors.filesRead(attempt, []);
    }
  }

  async function listen(): Promise<void> {
    await agentsLoaded();
    if (disposed) return;
    stops.push(
      ledger.onAsk((ask) => {
        if (ask.kind === "readFiles") void inTurn(() => answer(ask.attempt, ask.session));
      }),
    );
    await doors.pageReads();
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
      stops.push(ledger.subscribe(heard));
      // It may have been told before anybody was here.
      heard();
      void listen().catch((error: unknown) => log.warn("web:usage", `no session can be looked through for double counts: ${errorMessage(error)}`));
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
      for (const stop of stops) stop();
      stops = [];
      listeners.clear();
    },
  };
}

function distinct(sessions: readonly UsageSession[]): UsageSession[] {
  return [...new Map(sessions.map((session) => [JSON.stringify([session.agent, session.id]), session])).values()];
}
