// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageAnswer } from "../ipc/generated/usage/UsageAnswer";
import type { UsageQuestion } from "../ipc/generated/usage/UsageQuestion";
import type { UsageReply } from "../ipc/generated/usage/UsageReply";
import { present } from "@keepdeck/plugin-api/testing";

vi.mock("../ipc/log", () => ({ log: { warn: vi.fn() } }));
import { createUsageFeed } from "./usageFeed";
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
    asked: () => feed.getSnapshot().reply?.answers.map((answer) => answer.question),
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

describe("the figures of the open screen", () => {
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
    feed.look([WEEK]);
    feed.look([{ ...WEEK }]);
    expect(asks.map((ask) => ask.questions)).toEqual([[WEEK]]);
    await last().answer();
    expect(feed.getSnapshot()).toMatchObject({ reply: { rev: 1 }, current: true, failedAt: null });
  });

  it("asks at once for a booking after a quiet time", async () => {
    const { feed, asks, last, books } = harness();
    feed.look([WEEK]);
    await last().answer();
    await vi.advanceTimersByTimeAsync(500);
    books();
    expect(asks).toHaveLength(2);
  });

  it("asks at most every half second while bookings keep coming, and never drops the last", async () => {
    const { feed, asks, last, books } = harness();
    feed.look([WEEK]);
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
    expect(feed.getSnapshot().reply?.rev).toBe(11);
  });

  it("asks again for a booking its answer came too early for", async () => {
    const { feed, asks, books } = harness();
    feed.look([WEEK]);
    books();
    await vi.advanceTimersByTimeAsync(5_000);
    expect(asks, "one at a time").toHaveLength(1);
    await present(asks[0], "the first ask").answer();
    expect(asks).toHaveLength(2);
  });

  it("does not ask for what the ledger tells when no figure changed", async () => {
    const { feed, asks, last, books } = harness();
    feed.look([WEEK]);
    books();
    await last().answer({ rev: 2 });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(asks).toHaveLength(1);
  });

  it("does not wait for a slow answer to an old pick, and drops it", async () => {
    const { feed, asks, last, asked } = harness();
    feed.look([DAYS]);
    await last().answer();
    feed.look([WEEK]);
    feed.look([MONTH]);
    expect(asks).toHaveLength(3);
    expect(feed.getSnapshot().current, "the old answer stays, and says that it is old").toBe(false);
    expect(asked()).toEqual([DAYS]);
    await last().answer();
    await present(asks[1], "the ask for the week").answer();
    expect(asked()).toEqual([MONTH]);
    expect(feed.getSnapshot().current).toBe(true);
  });

  it("asks again when its answer no longer holds, once", async () => {
    const { feed, asks, last } = harness();
    feed.look([WEEK]);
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
    feed.look([WEEK]);
    await last().answer({ holdsUntil: NOW + HOUR });
    // The clock went on, and no timer with it.
    vi.setSystemTime(NOW + 10 * HOUR);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(asks).toHaveLength(2);
  });

  it("keeps the figures after a failed ask, says since when, and tries again after 5 s, 30 s and every 2 min", async () => {
    const { feed, asks, last, books } = harness();
    feed.look([WEEK]);
    await last().answer();
    await vi.advanceTimersByTimeAsync(1_000);
    books();
    await last().fail();
    expect(feed.getSnapshot()).toMatchObject({ reply: { rev: 1 }, current: true, failedAt: NOW + 1_000 });
    books();
    expect(asks, "a booking does not hurry it").toHaveLength(2);
    for (const [at, pause] of [5_000, 30_000, 120_000, 120_000].entries()) {
      await vi.advanceTimersByTimeAsync(pause - 1);
      expect(asks).toHaveLength(2 + at);
      await vi.advanceTimersByTimeAsync(1);
      expect(asks).toHaveLength(3 + at);
      expect(feed.getSnapshot().failedAt).not.toBeNull();
      await last().fail();
    }
    await vi.advanceTimersByTimeAsync(120_000);
    await last().answer();
    expect(feed.getSnapshot()).toMatchObject({ reply: { rev: 3 }, failedAt: null });
  });

  it("asks when the ledger is loaded, if it had no figures before", async () => {
    const { feed, asks, last, books } = harness();
    feed.look([WEEK]);
    await last().none();
    await vi.advanceTimersByTimeAsync(HOUR);
    expect(asks).toHaveLength(1);
    expect(feed.getSnapshot()).toEqual({ reply: null, current: true, failedAt: null });
    books();
    expect(asks).toHaveLength(2);
  });

  it("asks nothing for a closed screen or a hidden window, and at once when either shows again", async () => {
    const { feed, asks, last, books } = harness();
    feed.look([WEEK]);
    await last().answer();
    windowIs(true);
    books();
    await vi.advanceTimersByTimeAsync(HOUR);
    expect(asks).toHaveLength(1);
    windowIs(false);
    expect(asks).toHaveLength(2);
    await last().answer();
    feed.look([]);
    books();
    windowIs(false);
    await vi.advanceTimersByTimeAsync(24 * HOUR);
    expect(asks).toHaveLength(2);
    feed.look([WEEK]);
    expect(asks).toHaveLength(3);
    expect(feed.getSnapshot().reply?.rev, "what it showed last is there until the answer is").toBe(2);
  });

  it("keeps each answer it had when the new one says the same in every field, and that alone", async () => {
    const { feed, last, books } = harness();
    const timeline = () => present(feed.getSnapshot().reply?.answers[0], "the timeline");
    const next = async (answers: UsageAnswer[]) => {
      await vi.advanceTimersByTimeAsync(500);
      books();
      await last().answer({ answers });
    };
    feed.look([DAYS, WEEK]);
    await last().answer();
    const first = timeline();
    await next([answerTo(DAYS), answerTo(WEEK, 2)]);
    expect(timeline()).toBe(first);
    const week = present(feed.getSnapshot().reply?.answers[1], "the week");
    expect(week).toEqual(answerTo(WEEK, 2));
    await next([answerTo(DAYS, 2), answerTo(WEEK, 2)]);
    expect(timeline(), "another timeline").not.toBe(first);
    expect(feed.getSnapshot().reply?.answers[1]).toBe(week);

    // What a day read from its cache is in no bar, only in what the hover says.
    const read = answerTo(DAYS, 1, 9);
    await next([read, answerTo(WEEK)]);
    expect(timeline()).toBe(read);
    const spend: UsageAnswer = { ...read, question: { ...DAYS, measure: "spend" } };
    await next([spend, answerTo(WEEK)]);
    expect(timeline(), "the same steps in another measure").toBe(spend);
  });
});
