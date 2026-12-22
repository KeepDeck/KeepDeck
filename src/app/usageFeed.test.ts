// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StatsTab } from "../domain/usage/statsTabs";
import type { UsageAnswer } from "../ipc/generated/usage/UsageAnswer";
import type { UsageQuestion } from "../ipc/generated/usage/UsageQuestion";
import type { UsageReply } from "../ipc/generated/usage/UsageReply";
import type { UsageTold } from "../ipc/generated/usage/UsageTold";
import type { UsageAsk } from "../ipc/usageStatus";
import { present } from "@keepdeck/plugin-api/testing";

vi.mock("../ipc/log", () => ({ log: { warn: vi.fn(), error: vi.fn() } }));
import { createUsageFeed, createUsageLedger } from "./usageFeed";
import { statusOf } from "../presentation/stats/ledgerStatus.testSupport";
import { repairRow, repairsOf } from "../presentation/stats/repairView.testSupport";
import { answerOf, replyOf, sumOf } from "../presentation/stats/usageReply.testSupport";

const NOW = Date.UTC(2026, 11, 22, 12);
const HOUR = 3_600_000;
const WEEK: UsageQuestion = { kind: "totals", span: { kind: "last", days: 7 }, scope: null, measure: "tokens", compare: true };
const MONTH: UsageQuestion = { ...WEEK, span: { kind: "last", days: 30 } };
const DAYS: UsageQuestion = { kind: "timeline", step: "day", span: { kind: "last", days: 7 }, scope: null, measure: "tokens" };

/** One ask, and how the case has it end. */
interface Ask {
  questions: readonly UsageQuestion[];
  answer(over?: Partial<UsageReply>): Promise<unknown>;
  none(): Promise<unknown>;
  fail(): Promise<unknown>;
}

/** The feed over a core that answers when the case says so, from the state of
 * the ledger as it was when it was asked. */
function harness() {
  let rev = 1;
  const heard = new Set<() => void>();
  const asks: Ask[] = [];
  const settled = () => vi.advanceTimersByTimeAsync(0);
  const feed = createUsageFeed({
    ask: (questions) =>
      new Promise((resolve, reject) => {
        const state = rev;
        asks.push({
          questions,
          answer(over) {
            resolve(replyOf(questions.map((question) => answerTo(question)), { rev: state, holdsUntil: Date.now() + 10 * HOUR, ...over }));
            return settled();
          },
          none() {
            resolve(null);
            return settled();
          },
          fail() {
            reject(new Error("no door"));
            return settled();
          },
        });
      }),
    ledger: {
      rev: () => rev,
      subscribe: (listener) => {
        heard.add(listener);
        return () => heard.delete(listener);
      },
    },
  });
  return {
    feed,
    asks,
    last: () => present(asks[asks.length - 1], "an ask"),
    books: () => {
      rev += 1;
      for (const listener of [...heard]) listener();
    },
    asked: (tab: StatsTab = "overview") => feed.getSnapshot(tab).reply?.answers.map((answer) => answer.question),
  };
}

function answerTo(question: UsageQuestion, tokens = 1, cacheReads = 0): UsageAnswer {
  const sum = sumOf({ input: tokens, cacheReads });
  return answerOf(
    question,
    question.kind === "timeline"
      ? { kind: "timeline", steps: [{ day: "2026-12-22", hour: null, sum, agents: [{ agent: "claude", amount: tokens }] }] }
      : { kind: "totals", sum, comparison: null },
  );
}

function windowIs(hidden: boolean) {
  vi.spyOn(document, "hidden", "get").mockReturnValue(hidden);
  document.dispatchEvent(new Event("visibilitychange"));
}

describe("the figures of the open tab", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it("asks at once for what is looked at, and for nothing that is asked already", async () => {
    const { feed, asks, last } = harness();
    feed.look("overview", [WEEK]);
    feed.look("overview", [{ ...WEEK }]);
    expect(asks.map((ask) => ask.questions)).toEqual([[WEEK]]);
    await last().answer();
    expect(feed.getSnapshot("overview")).toMatchObject({ reply: { rev: 1 }, current: true, failedAt: null });
  });

  it("asks at once for a booking after a quiet time", async () => {
    const { feed, asks, last, books } = harness();
    feed.look("overview", [WEEK]);
    await last().answer();
    await vi.advanceTimersByTimeAsync(500);
    books();
    expect(asks).toHaveLength(2);
  });

  it("asks at most every half second while bookings keep coming, and never drops the last", async () => {
    const { feed, asks, last, books } = harness();
    feed.look("overview", [WEEK]);
    await last().answer();
    await vi.advanceTimersByTimeAsync(10_000);
    for (let booking = 0; booking < 10; booking += 1) {
      books();
      await last().answer();
      await vi.advanceTimersByTimeAsync(100);
    }
    await vi.advanceTimersByTimeAsync(500);
    await last().answer();
    await vi.advanceTimersByTimeAsync(5_000);
    expect(asks).toHaveLength(1 + 3);
    expect(feed.getSnapshot("overview").reply?.rev).toBe(11);
  });

  it("asks again for a booking its answer came too early for", async () => {
    const { feed, asks, books } = harness();
    feed.look("overview", [WEEK]);
    books();
    await vi.advanceTimersByTimeAsync(5_000);
    expect(asks, "one at a time").toHaveLength(1);
    await present(asks[0], "the first ask").answer();
    expect(asks).toHaveLength(2);
  });

  it("does not ask for what the ledger tells when no figure changed", async () => {
    const { feed, asks, last, books } = harness();
    feed.look("overview", [WEEK]);
    books();
    await last().answer({ rev: 2 });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(asks).toHaveLength(1);
  });

  it("does not wait for a slow answer to an old pick, and drops it", async () => {
    const { feed, asks, last, asked } = harness();
    feed.look("overview", [DAYS]);
    await last().answer();
    feed.look("overview", [WEEK]);
    feed.look("overview", [MONTH]);
    expect(asks).toHaveLength(3);
    expect(feed.getSnapshot("overview").current, "the old answer stays, and says that it is old").toBe(false);
    expect(asked()).toEqual([DAYS]);
    await last().answer();
    await present(asks[1], "the ask for the week").answer();
    expect(asked()).toEqual([MONTH]);
    expect(feed.getSnapshot("overview").current).toBe(true);
  });

  it("asks again when its answer no longer holds, once", async () => {
    const { feed, asks, last } = harness();
    feed.look("overview", [WEEK]);
    await last().answer({ holdsUntil: NOW + HOUR });
    await vi.advanceTimersByTimeAsync(HOUR - 1);
    expect(asks).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(asks).toHaveLength(2);
    await last().answer({ holdsUntil: NOW + 2 * HOUR });
    await vi.advanceTimersByTimeAsync(HOUR / 2);
    expect(asks).toHaveLength(2);
  });

  it("notices within a minute that its answer ran out while the computer slept", async () => {
    const { feed, asks, last } = harness();
    feed.look("overview", [WEEK]);
    await last().answer({ holdsUntil: NOW + HOUR });
    // The clock went on, and no timer with it.
    vi.setSystemTime(NOW + 10 * HOUR);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(asks).toHaveLength(2);
  });

  it("keeps the figures after a failed ask, says since when, and tries again after 5 s, 30 s and every 2 min", async () => {
    const { feed, asks, last, books } = harness();
    feed.look("overview", [WEEK]);
    await last().answer();
    await vi.advanceTimersByTimeAsync(1_000);
    books();
    await last().fail();
    expect(feed.getSnapshot("overview")).toMatchObject({ reply: { rev: 1 }, current: true, failedAt: NOW + 1_000 });
    books();
    expect(asks, "a booking does not hurry it").toHaveLength(2);
    for (const [at, pause] of [5_000, 30_000, 120_000, 120_000].entries()) {
      await vi.advanceTimersByTimeAsync(pause - 1);
      expect(asks).toHaveLength(2 + at);
      await vi.advanceTimersByTimeAsync(1);
      expect(asks).toHaveLength(3 + at);
      expect(feed.getSnapshot("overview").failedAt).not.toBeNull();
      await last().fail();
    }
    await vi.advanceTimersByTimeAsync(120_000);
    await last().answer();
    expect(feed.getSnapshot("overview")).toMatchObject({ reply: { rev: 3 }, failedAt: null });
  });

  it("asks when the ledger is loaded, if it had no figures before", async () => {
    const { feed, asks, last, books } = harness();
    feed.look("overview", [WEEK]);
    await last().none();
    await vi.advanceTimersByTimeAsync(HOUR);
    expect(asks).toHaveLength(1);
    expect(feed.getSnapshot("overview")).toEqual({ reply: null, current: true, failedAt: null });
    books();
    expect(asks).toHaveLength(2);
  });

  it("asks nothing for a closed screen or a hidden window, and at once when either shows again", async () => {
    const { feed, asks, last, books } = harness();
    feed.look("overview", [WEEK]);
    await last().answer();
    windowIs(true);
    books();
    await vi.advanceTimersByTimeAsync(HOUR);
    expect(asks).toHaveLength(1);
    windowIs(false);
    expect(asks).toHaveLength(2);
    await last().answer();
    feed.look("overview", []);
    books();
    windowIs(false);
    await vi.advanceTimersByTimeAsync(24 * HOUR);
    expect(asks).toHaveLength(2);
    feed.look("overview", [WEEK]);
    expect(asks).toHaveLength(3);
    expect(feed.getSnapshot("overview").reply?.rev, "what it showed last is there until the answer is").toBe(2);
  });

  it("shows a tab its own last answer when it is opened again, and asks anew at once", async () => {
    const { feed, asks, last, asked, books } = harness();
    feed.look("overview", [WEEK]);
    await last().answer();
    const kept = feed.getSnapshot("overview").reply;
    feed.look("breakdown", [DAYS]);
    expect(feed.getSnapshot("breakdown"), "it was never asked").toEqual({ reply: null, current: false, failedAt: null });
    await last().answer();
    feed.look("overview", []);
    feed.look("achievements", []);
    books();
    expect(feed.getSnapshot("overview").reply).toBe(kept);
    feed.look("overview", [WEEK]);
    expect(asks).toHaveLength(3);
    expect(feed.getSnapshot("overview")).toMatchObject({ reply: kept, current: true });
    await last().answer();
    expect(feed.getSnapshot("overview").reply?.rev).toBe(2);
    expect([asked("overview"), asked("breakdown")]).toEqual([[WEEK], [DAYS]]);
  });

  it("marks what a tab shows when another pick was made meanwhile, until that is answered", async () => {
    const { feed, last, asked } = harness();
    feed.look("overview", [WEEK]);
    await last().answer();
    feed.look("breakdown", [MONTH]);
    await last().answer();
    feed.look("overview", [MONTH]);
    expect([feed.getSnapshot("overview").current, asked("overview")]).toEqual([false, [WEEK]]);
    await last().answer();
    expect([feed.getSnapshot("overview").current, asked("overview")]).toEqual([true, [MONTH]]);
  });

  it("keeps a tab's figures when the ask on its return fails, and says since when", async () => {
    const { feed, last, asked } = harness();
    feed.look("overview", [WEEK]);
    await last().answer();
    feed.look("breakdown", [DAYS]);
    await last().fail();
    expect(feed.getSnapshot("overview").failedAt, "the failure is the other tab's").toBeNull();
    await vi.advanceTimersByTimeAsync(1_000);
    feed.look("overview", [WEEK]);
    await last().fail();
    expect(feed.getSnapshot("overview")).toMatchObject({ current: true, failedAt: NOW + 1_000 });
    expect(asked("overview")).toEqual([WEEK]);
  });

  it("drops an answer that comes after its tab was left, and asks for it again when that is opened", async () => {
    const { feed, asks, last, asked } = harness();
    feed.look("breakdown", [DAYS]);
    feed.look("overview", [WEEK]);
    await last().answer();
    await present(asks[0], "Breakdown's ask").answer();
    expect([asked("overview"), asked("breakdown")]).toEqual([[WEEK], undefined]);
    feed.look("breakdown", [DAYS]);
    expect(last().questions).toEqual([DAYS]);
    await last().answer();
    expect(asked("breakdown")).toEqual([DAYS]);
  });

  it("asks for a booking on the open tab alone, however many have figures", async () => {
    const { feed, asks, last, books } = harness();
    for (const [tab, question] of [["overview", WEEK], ["breakdown", DAYS], ["weekly", MONTH]] as const) {
      feed.look(tab, [question]);
      await last().answer();
    }
    for (let booking = 0; booking < 10; booking += 1) {
      await vi.advanceTimersByTimeAsync(500);
      books();
      await last().answer();
    }
    expect(asks.slice(3).map((ask) => ask.questions)).toEqual(Array.from({ length: 10 }, () => [MONTH]));
  });

  it("keeps each answer it had when the new one says the same in every field, and that alone", async () => {
    const { feed, last, books } = harness();
    const timeline = () => present(feed.getSnapshot("overview").reply?.answers[0], "the timeline");
    const next = async (answers: UsageAnswer[]) => {
      await vi.advanceTimersByTimeAsync(500);
      books();
      await last().answer({ answers });
    };
    feed.look("overview", [DAYS, WEEK]);
    await last().answer();
    const first = timeline();
    await next([answerTo(DAYS), answerTo(WEEK, 2)]);
    expect(timeline()).toBe(first);
    const week = present(feed.getSnapshot("overview").reply?.answers[1], "the week");
    expect(week).toEqual(answerTo(WEEK, 2));
    await next([answerTo(DAYS, 2), answerTo(WEEK, 2)]);
    expect(timeline(), "another timeline").not.toBe(first);
    expect(feed.getSnapshot("overview").reply?.answers[1]).toBe(week);

    // What a day read from its cache is in no bar, only in what the hover says.
    const read = answerTo(DAYS, 1, 9);
    await next([read, answerTo(WEEK)]);
    expect(timeline()).toBe(read);
    const spend: UsageAnswer = { ...read, question: { ...DAYS, measure: "spend" } };
    await next([spend, answerTo(WEEK)]);
    expect(timeline(), "the same steps in another measure").toBe(spend);
  });
});

describe("how the ledger stands", () => {
  /** The ledger heard over a channel the case speaks on. */
  function heardLedger() {
    let say: (told: UsageTold) => void = () => {};
    const subscribe = vi.fn((onTold: (told: UsageTold) => void) => {
      say = onTold;
      return Promise.resolve();
    });
    const ledger = createUsageLedger(subscribe);
    void ledger.init();
    const changed = vi.fn(() => ledger.rev());
    ledger.subscribe(changed);
    const tell = (status = statusOf(), rev = 1) => say({ kind: "ledger", status, rev });
    return { ledger, subscribe, changed, tell, say: (told: UsageTold) => say(told) };
  }

  it("is heard once, however often it is asked to listen", () => {
    const { ledger, subscribe, tell } = heardLedger();
    void ledger.init();
    expect(subscribe).toHaveBeenCalledTimes(1);
    tell(statusOf({ delayed: 2 }), 3);
    expect([ledger.status(), ledger.rev()]).toEqual([statusOf({ delayed: 2 }), 3]);
  });

  it("is not known before it said: neither loaded nor in trouble", () => {
    const { ledger, tell } = heardLedger();
    expect([ledger.status(), ledger.rev()]).toEqual([null, 0]);
    tell(statusOf({ loading: true }), 0);
    expect(ledger.status()).toEqual(statusOf({ loading: true }));
  });

  it("says why there are no figures, and that there are once the trouble is over", () => {
    const { ledger, tell } = heardLedger();
    tell(statusOf({ loading: true, trouble: { code: "refused" } }), 0);
    expect(ledger.status()?.trouble).toEqual({ code: "refused" });
    tell();
    expect(ledger.status()).toEqual(statusOf());
  });

  it("keeps the same status for as long as the ledger stands the same way", () => {
    const { ledger, tell } = heardLedger();
    tell(statusOf({ delayed: 2 }));
    const status = ledger.status();
    tell(statusOf({ delayed: 2 }), 2);
    expect(ledger.status()).toBe(status);
    tell();
    expect(ledger.status()).toEqual(statusOf());
  });

  it("tells of new figures also when it stands as it did", () => {
    const { changed, tell } = heardLedger();
    tell(statusOf(), 4);
    tell(statusOf(), 5);
    expect(changed.mock.results.map(({ value }) => value), "which it has by then").toEqual([4, 5]);
  });

  it("keeps what was counted twice as it was told last, and says that it changed", () => {
    const { ledger, changed, say } = heardLedger();
    const asked = vi.fn();
    ledger.onAsk(asked);
    expect(ledger.repairs()).toBeNull();
    say({ kind: "repairs", ...repairsOf({ checking: true }) });
    say({ kind: "repairs", ...repairsOf({ offered: [repairRow()] }) });
    expect(ledger.repairs()).toMatchObject(repairsOf({ offered: [repairRow()] }));
    expect([changed.mock.calls.length, asked.mock.calls]).toEqual([2, []]);
  });

  it("hands on what the page is asked for, which is nothing new of the ledger", () => {
    const { ledger, changed, say } = heardLedger();
    const asked = vi.fn();
    const stop = ledger.onAsk(asked);
    const won: UsageAsk = { kind: "won", attempt: 1, awards: [] };
    say(won);
    stop();
    say(won);
    expect([asked.mock.calls, changed.mock.calls]).toEqual([[[won]], []]);
  });

  it("is that of one that stopped when its channel cannot be opened", async () => {
    const ledger = createUsageLedger(() => Promise.reject(new Error("no door")));
    await ledger.init();
    expect(ledger.status()).toMatchObject({ loading: true, trouble: { code: "stopped" } });
  });
});
