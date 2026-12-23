// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StatsTab } from "../domain/usage/statsTabs";
import type { UsageQuestion } from "../ipc/generated/usage/UsageQuestion";
import { answerOf, replyOf, sumOf } from "../presentation/stats/usageReply.testSupport";

vi.mock("../ipc/log", () => ({ log: { warn: vi.fn() } }));
import { AppRuntimeProvider } from "./runtimeContext";
import { createUsageFeed } from "./usageFeed";
import { useStreak, useUsageFigures } from "./useUsageFigures";

const WEEK: UsageQuestion = { kind: "totals", span: { kind: "last", days: 7 }, scope: null, measure: "tokens", compare: true };
const TODAY: UsageQuestion = { ...WEEK, span: { kind: "today" } };
const NONE: readonly UsageQuestion[] = [];
const QUESTIONS: Record<StatsTab, readonly UsageQuestion[]> = {
  overview: [WEEK],
  breakdown: [TODAY],
  weekly: [{ ...WEEK, span: { kind: "week", of: null } }],
  limits: [{ kind: "window", agent: "codex", from: 1, to: 2 }],
  achievements: NONE,
};

describe("the figures of a tab, as it renders", () => {
  let root: Root;
  /** What each render had, in order. */
  let renders: { tab: StatsTab; asked: UsageQuestion[] | null }[];
  let asks: (readonly UsageQuestion[])[];
  let feed: ReturnType<typeof createUsageFeed<StatsTab>>;

  beforeEach(() => {
    root = createRoot(document.createElement("div"));
    [renders, asks] = [[], []];
    feed = createUsageFeed<StatsTab>({
      ask: async (questions) => {
        asks.push(questions);
        return replyOf(
          questions.map((question) => answerOf(question, question.kind === "window" ? { kind: "window", step: "hour", steps: [] } : { kind: "totals", sum: sumOf({ input: 1 }), comparison: null, comparisonOfAll: null })),
          { holdsUntil: Date.now() + 3_600_000 },
        );
      },
      ledger: { rev: () => 1, subscribe: () => () => {} },
    });
  });
  afterEach(() => act(() => root.unmount()));

  function Reader({ tab, questions }: { tab: StatsTab; questions: readonly UsageQuestion[] }) {
    const { reply } = useUsageFigures(tab, questions);
    renders.push({ tab, asked: reply?.answers.map((answer) => answer.question) ?? null });
    return null;
  }
  /** Open a tab, and say what its first render had. */
  async function open(tab: StatsTab) {
    const from = renders.length;
    await act(async () => root.render(createElement(AppRuntimeProvider, { runtime: { usageFeed: feed } }, createElement(Reader, { tab, questions: QUESTIONS[tab] }))));
    return renders[from]?.asked;
  }

  it("are its own from the very first one when it is opened again, whatever was looked at between", async () => {
    expect(await open("overview")).toBeNull();
    for (const between of ["breakdown", "limits", "achievements", "weekly"] as const) {
      expect(await open(between), `never Overview's on ${between}`).toBeNull();
      const before = asks.length;
      expect(await open("overview"), `after ${between}`).toEqual(QUESTIONS.overview);
      expect(asks.slice(before), "asked anew, once").toEqual([QUESTIONS.overview]);
    }
    expect(renders.filter(({ tab, asked }) => asked !== null && asked[0] !== QUESTIONS[tab][0])).toEqual([]);
  });

  it("are there when the dialog is opened again, and nothing is asked while it is closed", async () => {
    await open("overview");
    act(() => root.unmount());
    root = createRoot(document.createElement("div"));
    document.dispatchEvent(new Event("visibilitychange"));
    expect(asks).toHaveLength(1);
    expect(await open("overview")).toEqual(QUESTIONS.overview);
    expect(asks).toHaveLength(2);
  });
});

describe("the streak, beside whichever tab is open", () => {
  const NOON = Date.UTC(2026, 11, 22, 12);
  const HOUR = 3_600_000;
  let root: Root;
  beforeEach(() => {
    vi.useFakeTimers({ now: NOON });
    root = createRoot(document.createElement("div"));
  });
  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
  });

  it("is asked for on its own while it is shown, and again when the day is over", async () => {
    let days: number | null = null;
    const asks: (readonly UsageQuestion[])[] = [];
    const streakFeed = createUsageFeed<"streak">({
      ask: async (questions) => {
        asks.push(questions);
        return replyOf(questions.map((question) => answerOf(question, { kind: "streak", days })), { holdsUntil: NOON + 12 * HOUR });
      },
      ledger: { rev: () => 1, subscribe: () => () => {} },
    });
    const seen: (number | null)[] = [];
    function Reader() {
      seen.push(useStreak());
      return null;
    }
    days = 4;
    await act(async () => root.render(createElement(AppRuntimeProvider, { runtime: { streakFeed } }, createElement(Reader))));
    expect([seen[0], seen[seen.length - 1]]).toEqual([null, 4]);
    expect(asks).toEqual([[{ kind: "streak" }]]);
    days = 0;
    await act(async () => void (await vi.advanceTimersByTimeAsync(12 * HOUR)));
    expect(seen[seen.length - 1]).toBe(0);
    act(() => root.render(null));
    const before = asks.length;
    await vi.advanceTimersByTimeAsync(24 * HOUR);
    expect(asks, "nothing while it is not shown").toHaveLength(before);
  });
});
