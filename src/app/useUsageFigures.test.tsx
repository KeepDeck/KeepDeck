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
import { useUsageFigures } from "./useUsageFigures";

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
  let feed: ReturnType<typeof createUsageFeed>;

  beforeEach(() => {
    root = createRoot(document.createElement("div"));
    [renders, asks] = [[], []];
    feed = createUsageFeed({
      ask: async (questions) => {
        asks.push(questions);
        return replyOf(
          questions.map((question) => answerOf(question, question.kind === "window" ? { kind: "window", steps: [] } : { kind: "totals", sum: sumOf({ input: 1 }), comparison: null })),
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
