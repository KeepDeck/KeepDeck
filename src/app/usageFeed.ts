import { errorMessage } from "@keepdeck/plugin-api";
import type { LedgerStatus } from "../ipc/generated/usage/LedgerStatus";
import type { UsageQuestion } from "../ipc/generated/usage/UsageQuestion";
import type { UsageRepairs } from "../ipc/generated/usage/UsageRepairs";
import type { UsageReply } from "../ipc/generated/usage/UsageReply";
import { log } from "../ipc/log";
import { usageSubscribe, type UsageAsk } from "../ipc/usageStatus";

/** While usage keeps coming in, the figures are asked for this often at most. */
const NEWS_EVERY_MS = 500;
/** How long after a failed ask the next one is made: the first, the second,
 * and every one from then on. */
const RETRY_AFTER_MS = [5_000, 30_000, 120_000] as const;
/** How long the clock goes unread at most. Timers stand still while the
 * computer sleeps, so one set for hours would come hours late. */
const CLOCK_READ_EVERY_MS = 60_000;

/** The ledger as it stands for a page that cannot hear it. */
const UNHEARD: LedgerStatus = { loading: true, trouble: { code: "stopped" }, limited: null, delayed: 0, heldBack: 0, files: { awards: null, digest: null, activity: null } };

/** What the page knows of the ledger without asking: how it stands, which
 * state its figures are answered from, and what was counted twice. Heard for as
 * long as the page runs, whether or not a view shows any of it. The channel is
 * injected. */
export function createUsageLedger(subscribeLedger: typeof usageSubscribe) {
  let status: LedgerStatus | null = null;
  let rev = 0;
  let repairs: UsageRepairs | null = null;
  let subscribed: Promise<void> | null = null;
  const listeners = new Set<() => void>();
  const askListeners = new Set<(ask: UsageAsk) => void>();

  function changed(): void {
    for (const listener of [...listeners]) listener();
  }

  function publish(told: LedgerStatus): void {
    if (JSON.stringify(told) !== JSON.stringify(status)) status = told;
    changed();
  }

  return {
    /** Hear the ledger from now on; once per page life. */
    init(): Promise<void> {
      subscribed ??= subscribeLedger((told) => {
        if (told.kind === "ledger") {
          rev = told.rev;
          publish(told.status);
          return;
        }
        if (told.kind === "repairs") {
          repairs = told;
          changed();
          return;
        }
        for (const listener of [...askListeners]) listener(told);
      }).catch((error: unknown) => {
        log.error("web:usage", `the usage ledger cannot be heard: ${errorMessage(error)}`);
        publish(UNHEARD);
      });
      return subscribed;
    },
    /** How the ledger stands; null until it said. The same object for as long
     * as it stands the same way. */
    status: () => status,
    /** The state of the ledger its figures are answered from now, a later one
     * with a higher number; 0 before there is any. */
    rev: () => rev,
    /** What an older build counted twice, as it was told last; null until it
     * was. */
    repairs: () => repairs,
    /** Called when any of them may have changed. */
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    /** Called with each thing the page is asked for. */
    onAsk(listener: (ask: UsageAsk) => void) {
      askListeners.add(listener);
      return () => askListeners.delete(listener);
    },
  };
}

/** The app's one ear for the ledger, on the real channel. */
export const usageLedger = createUsageLedger(usageSubscribe);

/** What one view has of its figures. */
export interface UsageFeedSnapshot {
  /** Its last answer; null while there is none. */
  reply: UsageReply | null;
  /** Whether it answers what is asked now, or still what was asked before. */
  current: boolean;
  /** When the figures could last not be read; null once they were. */
  failedAt: number | null;
}

/** A feed of one view at a time, each known by its `Key`: a tab of
 * Statistics, or what stands beside the tabs. */
export interface UsageFeed<Key extends string> {
  /** What the open view shows, whole: asked together, at once, and again
   * whenever the answer may have changed. None when it shows no figures, or
   * is left: then nothing is asked. */
  look(view: Key, questions: readonly UsageQuestion[]): void;
  /** What a view was answered last stays, so that it is there at once when it
   * is opened again. */
  getSnapshot(view: Key): UsageFeedSnapshot;
  subscribe(listener: () => void): () => void;
}

export interface UsageFeedDoors {
  /** Null while nothing is loaded. */
  ask(questions: readonly UsageQuestion[]): Promise<UsageReply | null>;
  /** The state of the ledger the page was told of last, a later one with a
   * higher number, and when it was told of another. */
  ledger: { rev(): number; subscribe(listener: () => void): () => void };
}

const NOTHING: UsageFeedSnapshot = { reply: null, current: false, failedAt: null };

/** The figures of the open view, kept up to date. It decides when to ask and
 * nothing else: what the figures are is the core's, what they say
 * presentation's. */
export function createUsageFeed<Key extends string>({ ask, ledger }: UsageFeedDoors): UsageFeed<Key> {
  /** The view on screen, while it shows figures. `asked` is its questions in
   * one text. */
  let open: { view: Key; questions: readonly UsageQuestion[]; asked: string } | null = null;
  const snapshots = new Map<Key, UsageFeedSnapshot>();
  /** What each view's reply answers, as `asked` has it. */
  const answered = new Map<Key, string>();
  /** The ask that is waited for; an earlier one that still comes back is
   * dropped. */
  let underway: object | null = null;
  /** When the last ask began, or failed. By the clock that is never set. */
  let last = -Infinity;
  /** The state of the ledger the last answer is from. */
  let heard = 0;
  let failures = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopHearing = () => {};
  const listeners = new Set<() => void>();

  const getSnapshot = (view: Key) => snapshots.get(view) ?? NOTHING;

  function publish(view: Key, next: UsageFeedSnapshot): void {
    snapshots.set(view, next);
    for (const listener of [...listeners]) listener();
  }

  function askNow(): void {
    clearTimeout(timer);
    if (open === null) return;
    const { view, questions, asked } = open;
    const mine = {};
    underway = mine;
    last = performance.now();
    const rev = ledger.rev();
    ask(questions).then(
      (reply) => {
        if (underway !== mine) return;
        underway = null;
        failures = 0;
        heard = reply?.rev ?? rev;
        answered.set(view, asked);
        publish(view, { reply: reply && withKeptAnswers(reply, getSnapshot(view).reply), current: true, failedAt: null });
        plan();
      },
      (error: unknown) => {
        if (underway !== mine) return;
        underway = null;
        failures += 1;
        last = performance.now();
        log.warn("web:usage", `the usage figures cannot be read: ${errorMessage(error)}`);
        publish(view, { ...getSnapshot(view), failedAt: Date.now() });
        plan();
      },
    );
  }

  /** How long until the next ask for what `reply` answered; null when nothing
   * calls for one. */
  function wait(reply: UsageReply | null): number | null {
    const since = performance.now() - last;
    const retry = RETRY_AFTER_MS[Math.min(failures, RETRY_AFTER_MS.length) - 1];
    if (retry !== undefined) return retry - since;
    const pause = NEWS_EVERY_MS - since;
    if (ledger.rev() > heard) return pause;
    return reply && Math.max(pause, reply.holdsUntil - Date.now());
  }

  /** Ask if it is time, or come back when it is. */
  function plan(): void {
    clearTimeout(timer);
    if (open === null || underway !== null || document.hidden) return;
    const ms = wait(getSnapshot(open.view).reply);
    if (ms === null) return;
    if (ms <= 0) askNow();
    else timer = setTimeout(plan, Math.min(ms, CLOCK_READ_EVERY_MS));
  }

  function windowChanged(): void {
    if (!document.hidden && underway === null) askNow();
  }

  function hear(): void {
    const stopLedger = ledger.subscribe(plan);
    document.addEventListener("visibilitychange", windowChanged);
    stopHearing = () => {
      stopLedger();
      document.removeEventListener("visibilitychange", windowChanged);
    };
  }

  return {
    look(view, questions) {
      const asked = JSON.stringify(questions);
      if (open?.view === view && open.asked === asked) return;
      stopHearing();
      clearTimeout(timer);
      [underway, failures] = [null, 0];
      open = questions.length === 0 ? null : { view, questions, asked };
      if (open === null) return;
      hear();
      publish(view, { ...getSnapshot(view), current: answered.get(view) === asked, failedAt: null });
      askNow();
    },
    getSnapshot,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

/** `reply` with the answers of the one before in place of those of its own
 * that say the same in every field, so that what is keyed on an answer is
 * drawn only when it changes. */
function withKeptAnswers(reply: UsageReply, before: UsageReply | null): UsageReply {
  const held = new Map(before?.answers.map((answer) => [JSON.stringify(answer), answer]));
  return { ...reply, answers: reply.answers.map((answer) => held.get(JSON.stringify(answer)) ?? answer) };
}
