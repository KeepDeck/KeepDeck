import { errorMessage } from "@keepdeck/plugin-api";
import type { LedgerStatus } from "../ipc/generated/usage/LedgerStatus";
import type { UsageRepairNotNow } from "../ipc/generated/usage/UsageRepairNotNow";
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
  list(): Promise<UsageRepairs | null>;
  suspects(): Promise<UsageSession[] | null>;
  /** False where the ledger turned the session away. */
  check(session: UsageSession, files: readonly UsageSessionFile[]): Promise<boolean>;
  apply(picks: readonly UsageRepairPick[], files: readonly UsageSessionFiles[]): Promise<UsageRepairOutcome>;
  keep(offers: readonly UsageRepairOffer[]): Promise<UsageRepairOutcome>;
  undo(ids: readonly number[]): Promise<UsageRepairOutcome>;
}

export interface UsageRepairPorts {
  ledger: { status(): LedgerStatus | null; subscribe(listener: () => void): () => void };
  /** Settles once every agent there is said how its files are read: before
   * that, a session would pass for one without a file. */
  agentsLoaded(): Promise<void>;
  files(session: UsageSession): Promise<UsageSessionFile[]>;
  doors: UsageRepairDoors;
}

/**
 * What an older build counted twice, as the core knows it: it asks after each
 * start which sessions to look through, reads their files and hands over what
 * they say, with or without a screen that shows it. The core waits for all of
 * them before it deletes old calls. A session a line was decided in is looked
 * through once more, for another line can show. What counts twice is the
 * core's to say, and what to do about it the reader's.
 */
export function createUsageRepairFeed({ ledger, agentsLoaded, files, doors }: UsageRepairPorts): UsageRepairFeed {
  let snapshot: UsageRepairSnapshot = { repairs: null, busy: false, last: null, copy: null };
  const listeners = new Set<() => void>();
  let stopHearing: (() => void) | null = null;
  let disposed = false;
  let loaded = false;
  /** Under way, or done. */
  let lookedThrough = false;
  let listing = false;
  /** One thing after the other: a session is not read while a line in it is
   * decided. */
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

  /** A check that breaks stops none of the others. */
  async function check(session: UsageSession): Promise<boolean> {
    const found = await read(session);
    try {
      return await doors.check(session, found);
    } catch (error) {
      log.warn("web:usage", `a session was not looked through for double counts: ${errorMessage(error)}`);
      return true;
    }
  }

  async function lookThrough(sessions: readonly UsageSession[]): Promise<void> {
    for (const session of sessions) {
      if (disposed) return;
      if (await check(session)) continue;
      // The ledger takes nothing now: its next news asks for all of them again.
      lookedThrough = false;
      break;
    }
    publish({ repairs: await doors.list() });
  }

  /** Once per start, as soon as the ledger takes changes; and once more after
   * it turned a session away or was in trouble over a decision. */
  function lookIfDue(): void {
    const status = ledger.status();
    const usable = status !== null && !status.loading && status.trouble === null && status.limited === null;
    if (lookedThrough || !loaded || !usable) return;
    lookedThrough = true;
    void inTurn(async () => {
      const sessions = await doors.suspects();
      // Not to be told now: the next news of the ledger asks again.
      if (sessions === null) lookedThrough = false;
      else await lookThrough(sessions);
    });
  }

  /** The figures of the lines move with the ledger. A session can come to
   * need another look without a decision made here: another KeepDeck may have
   * made one. Where that look does not come about, it is not tried without end. */
  function heard(): void {
    lookIfDue();
    if (snapshot.repairs === null || listing) return;
    listing = true;
    void inTurn(async () => {
      listing = false;
      const before = snapshot.repairs;
      const repairs = await doors.list();
      publish({ repairs });
      if (repairs?.checking && before?.checking === false) {
        lookedThrough = false;
        lookIfDue();
      }
    });
  }

  function decide(did: RepairAttempt["did"], sessions: readonly UsageSession[], carryOut: () => Promise<UsageRepairOutcome>): Promise<void> {
    publish({ busy: true, last: null });
    return inTurn(async () => {
      let outcome: UsageRepairOutcome | null = null;
      try {
        outcome = await carryOut();
      } catch (error) {
        log.warn("web:usage", `a decision on double counts failed: ${errorMessage(error)}`);
      }
      const copy = outcome?.kind === "decided" ? outcome.copy : null;
      const repairs = await doors.list().catch(() => snapshot.repairs);
      publish({ repairs, busy: false, last: { did, outcome }, ...(copy !== null && { copy }) });
      if (outcome?.kind === "decided") return lookThrough(sessions);
      if (outcome !== null && AS_BEFORE.has(outcome.why.code)) return;
      lookedThrough = false;
      lookIfDue();
    });
  }

  /** Those the decisions of these numbers were made in. */
  const decidedIn = (ids: readonly number[]) =>
    (snapshot.repairs?.decided ?? []).filter(({ id }) => ids.includes(id)).map(({ row }) => row.session);

  return {
    start() {
      if (stopHearing !== null) return;
      stopHearing = ledger.subscribe(heard);
      void agentsLoaded().then(() => {
        loaded = true;
        if (!disposed) lookIfDue();
      });
    },
    apply(picks) {
      const offered = distinct(picks.flatMap((pick) => (pick.kind === "offered" ? [pick.session] : [])));
      const decided = decidedIn(picks.flatMap((pick) => (pick.kind === "decided" ? [pick.id] : [])));
      return decide("apply", distinct([...offered, ...decided]), async () => {
        const anew: UsageSessionFiles[] = [];
        for (const session of offered) anew.push({ session, files: await read(session) });
        return doors.apply(picks, anew);
      });
    },
    keep: (offers) => decide("keep", distinct(offers.map((offer) => offer.session)), () => doors.keep(offers)),
    undo: (ids) => decide("undo", distinct(decidedIn(ids)), () => doors.undo(ids)),
    forget: () => publish({ last: null }),
    getSnapshot: () => snapshot,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    dispose() {
      disposed = true;
      stopHearing?.();
      listeners.clear();
    },
  };
}

/** What keeps a decision from being carried out and leaves all that was found
 * as it was. */
const AS_BEFORE: ReadonlySet<UsageRepairNotNow["code"]> = new Set(["noCopy", "limited"]);

function distinct(sessions: readonly UsageSession[]): UsageSession[] {
  return [...new Map(sessions.map((session) => [JSON.stringify([session.agent, session.id]), session])).values()];
}
