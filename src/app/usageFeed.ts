import { errorMessage } from "@keepdeck/plugin-api";
import type { UsageAnswer } from "../ipc/generated/usage/UsageAnswer";
import type { UsageQuestion } from "../ipc/generated/usage/UsageQuestion";
import type { UsageReply } from "../ipc/generated/usage/UsageReply";
import { log } from "../ipc/log";

/** While usage keeps coming in, the figures are asked for this often at most. */
const NEWS_EVERY_MS = 500;
/** How long after a failed ask the next one is made: the first, the second,
 * and every one from then on. */
const RETRY_AFTER_MS = [5_000, 30_000, 120_000] as const;
/** How long the clock goes unread at most. Timers stand still while the
 * computer sleeps, so one set for hours would come hours late. */
const CLOCK_READ_EVERY_MS = 60_000;

export interface UsageFeedSnapshot {
  /** The last answer; null while there is none. */
  reply: UsageReply | null;
  /** Whether it answers what is asked now, or still what was asked before. */
  current: boolean;
  /** When the figures could last not be read; null once they were. */
  failedAt: number | null;
}

export interface UsageFeed {
  /** What the open screen shows, whole: asked together, at once, and again
   * whenever the answer may have changed. None while it shows no figures. */
  look(questions: readonly UsageQuestion[]): void;
  getSnapshot(): UsageFeedSnapshot;
  subscribe(listener: () => void): () => void;
}

export interface UsageFeedDoors {
  /** Null while nothing is loaded. */
  ask(questions: readonly UsageQuestion[]): Promise<UsageReply | null>;
  /** The state of the ledger the page was told of last, a later one with a
   * higher number, and when it was told of another. */
  ledger: { rev(): number; subscribe(listener: () => void): () => void };
}

/** The figures of the open screen, kept up to date. It decides when to ask
 * and nothing else: what the figures are is the core's, what they say
 * presentation's. */
export function createUsageFeed({ ask, ledger }: UsageFeedDoors): UsageFeed {
  let questions: readonly UsageQuestion[] = [];
  let asked = "";
  /** What `snapshot.reply` answers. */
  let answered = "";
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
  let snapshot: UsageFeedSnapshot = { reply: null, current: false, failedAt: null };
  const listeners = new Set<() => void>();

  function publish(next: UsageFeedSnapshot): void {
    snapshot = next;
    for (const listener of [...listeners]) listener();
  }

  function askNow(): void {
    clearTimeout(timer);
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
        answered = asked;
        publish({ reply: reply && withKeptTimeline(reply, snapshot.reply), current: true, failedAt: null });
        plan();
      },
      (error: unknown) => {
        if (underway !== mine) return;
        underway = null;
        failures += 1;
        last = performance.now();
        log.warn("web:usage", `the usage figures cannot be read: ${errorMessage(error)}`);
        publish({ ...snapshot, failedAt: Date.now() });
        plan();
      },
    );
  }

  /** How long until the next ask; null when nothing calls for one. */
  function wait(): number | null {
    const since = performance.now() - last;
    const retry = RETRY_AFTER_MS[Math.min(failures, RETRY_AFTER_MS.length) - 1];
    if (retry !== undefined) return retry - since;
    const pause = NEWS_EVERY_MS - since;
    if (ledger.rev() > heard) return pause;
    return snapshot.reply && Math.max(pause, snapshot.reply.holdsUntil - Date.now());
  }

  /** Ask if it is time, or come back when it is. */
  function plan(): void {
    clearTimeout(timer);
    if (underway !== null || document.hidden) return;
    const ms = wait();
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
    look(next) {
      const wanted = JSON.stringify(next);
      if (wanted === asked) return;
      stopHearing();
      clearTimeout(timer);
      [questions, asked, underway, failures] = [next, wanted, null, 0];
      if (next.length === 0) return;
      hear();
      publish({ ...snapshot, current: answered === asked, failedAt: null });
      askNow();
    },
    getSnapshot: () => snapshot,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

/** `reply` with the timeline of the one before in place of its own when both
 * say the same in every field, so that a chart keyed on it is drawn only
 * when it changes. */
function withKeptTimeline(reply: UsageReply, before: UsageReply | null): UsageReply {
  const held = before?.answers.find(isTimeline);
  if (held === undefined) return reply;
  const same = JSON.stringify(held);
  return { ...reply, answers: reply.answers.map((answer) => (isTimeline(answer) && JSON.stringify(answer) === same ? held : answer)) };
}

function isTimeline(answer: UsageAnswer): boolean {
  return answer.found.kind === "timeline";
}
