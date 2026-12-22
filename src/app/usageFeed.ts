import { errorMessage } from "@keepdeck/plugin-api";
import type { StatsTab } from "../domain/usage/statsTabs";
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

/** What one tab has of its figures. */
export interface UsageFeedSnapshot {
  /** Its last answer; null while there is none. */
  reply: UsageReply | null;
  /** Whether it answers what is asked now, or still what was asked before. */
  current: boolean;
  /** When the figures could last not be read; null once they were. */
  failedAt: number | null;
}

export interface UsageFeed {
  /** What the open tab shows, whole: asked together, at once, and again
   * whenever the answer may have changed. None when it shows no figures, or
   * is left: then nothing is asked. */
  look(tab: StatsTab, questions: readonly UsageQuestion[]): void;
  /** What a tab was answered last stays, so that it is there at once when the
   * tab is opened again. */
  getSnapshot(tab: StatsTab): UsageFeedSnapshot;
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

/** The figures of the open tab, kept up to date. It decides when to ask and
 * nothing else: what the figures are is the core's, what they say
 * presentation's. */
export function createUsageFeed({ ask, ledger }: UsageFeedDoors): UsageFeed {
  /** The tab on screen, while it shows figures. `asked` is its questions in
   * one text. */
  let open: { tab: StatsTab; questions: readonly UsageQuestion[]; asked: string } | null = null;
  const snapshots = new Map<StatsTab, UsageFeedSnapshot>();
  /** What each tab's reply answers, as `asked` has it. */
  const answered = new Map<StatsTab, string>();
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

  const getSnapshot = (tab: StatsTab) => snapshots.get(tab) ?? NOTHING;

  function publish(tab: StatsTab, next: UsageFeedSnapshot): void {
    snapshots.set(tab, next);
    for (const listener of [...listeners]) listener();
  }

  function askNow(): void {
    clearTimeout(timer);
    if (open === null) return;
    const { tab, questions, asked } = open;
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
        answered.set(tab, asked);
        publish(tab, { reply: reply && withKeptAnswers(reply, getSnapshot(tab).reply), current: true, failedAt: null });
        plan();
      },
      (error: unknown) => {
        if (underway !== mine) return;
        underway = null;
        failures += 1;
        last = performance.now();
        log.warn("web:usage", `the usage figures cannot be read: ${errorMessage(error)}`);
        publish(tab, { ...getSnapshot(tab), failedAt: Date.now() });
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
    const ms = wait(getSnapshot(open.tab).reply);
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
    look(tab, questions) {
      const asked = JSON.stringify(questions);
      if (open?.tab === tab && open.asked === asked) return;
      stopHearing();
      clearTimeout(timer);
      [underway, failures] = [null, 0];
      open = questions.length === 0 ? null : { tab, questions, asked };
      if (open === null) return;
      hear();
      publish(tab, { ...getSnapshot(tab), current: answered.get(tab) === asked, failedAt: null });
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
