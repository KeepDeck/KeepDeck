import { describe, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS, type Settings } from "../domain/settings";
import type { LimitNotice } from "../ipc/generated/limits/LimitNotice";
import type { UsageDigest } from "../ipc/generated/usage/UsageDigest";
import type { UsageAsk } from "../ipc/usageStatus";
import { awardOf } from "../presentation/stats/awards.testSupport";
import { answerOf, groupsFound, LAST_WEEK, sumOf } from "../presentation/stats/usageReply.testSupport";
import { LIMITS_NOW, MINUTE } from "../presentation/usage/limits.testSupport";
import type { LimitsAsk } from "./limitsFeed";
import type { NotifyInput } from "./notificationCenter";

vi.mock("../ipc/log", () => ({ log: { warn: vi.fn() } }));
import { createNoticeCarrier } from "./noticeCarrier";

const notice: LimitNotice = {
  agent: "claude", windowMinutes: 300, outAt: LIMITS_NOW + 12 * MINUTE, resetsAt: LIMITS_NOW + 155 * MINUTE, judgedAt: LIMITS_NOW,
};
const announce = (attempt: number): LimitsAsk => ({ kind: "announce", attempt, notice });
const [FIRST, TOP] = [awardOf("sessions", 1), awardOf("tokens", 2e10, { repeat: 2 })];
const won = (attempt: number, awards = [FIRST, TOP]): UsageAsk => ({ kind: "won", attempt, awards });
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

function digest(week = LAST_WEEK): UsageDigest {
  const of = { span: { kind: "week", of: week.week.monday }, scope: null, measure: "spend" } as const;
  return {
    week: week.week.monday,
    totals: answerOf({ kind: "totals", ...of, compare: true }, { kind: "totals", sum: sumOf({ input: 1 }, { costs: { input: 80 }, sessions: 3 }), comparison: null, comparisonOfAll: null }, week),
    models: answerOf({ kind: "groups", by: "model", within: null, ...of, list: { kind: "top", n: 1 }, compare: false }, groupsFound([]), week),
    incomplete: false,
  };
}
const weekOver = (attempt: number, of = digest()): UsageAsk => ({ kind: "weekOver", attempt, digest: of });

function carrier({ ready = () => Promise.resolve(), takes = true } = {}) {
  const state = { takes, settings: DEFAULT_SETTINGS as Settings };
  const notify = vi.fn<(input: NotifyInput) => Promise<boolean>>(() => Promise.resolve(state.takes));
  const announced = vi.fn((_attempt: number, _shown: boolean) => Promise.resolve());
  const listens = vi.fn(() => Promise.resolve());
  const awardsShown = vi.fn((_attempt: number, _ids: readonly string[]) => Promise.resolve());
  const digestShown = vi.fn((_attempt: number, _shown: boolean) => Promise.resolve());
  const [limits, usage, changed] = [new Set<(ask: LimitsAsk) => void>(), new Set<(ask: UsageAsk) => void>(), new Set<() => void>()];
  const heard = <T>(listeners: Set<T>) => (listener: T) => {
    listeners.add(listener);
    return () => listeners.delete(listener);
  };
  const created = createNoticeCarrier({
    limits: { onAsk: heard(limits), announced },
    usage: { onAsk: heard(usage), listens, awardsShown, digestShown },
    settings: { ready, get: () => state.settings, subscribe: heard(changed) },
    notify,
  });
  return {
    created, notify, listens, awardsShown, digestShown, state,
    answers: () => announced.mock.calls,
    ask: (word: LimitsAsk) => limits.forEach((listener) => listener(word)),
    askUsage: (word: UsageAsk) => usage.forEach((listener) => listener(word)),
    set(over: Partial<Settings>) {
      state.settings = { ...state.settings, ...over };
      for (const listener of changed) listener();
    },
  };
}

describe("the notice of a limit", () => {
  it("is shown, and answered that the user was told", async () => {
    const { notify, answers, ask } = carrier();
    await settled();
    ask(announce(4));
    await settled();
    expect(notify.mock.calls).toEqual([[{
      title: "claude 5h window hits the limit in ~12m",
      body: "resets in 2h 35m",
      icon: "⏳",
      severity: "warning",
      source: { type: "stats", tab: "limits" },
      tag: expect.stringMatching(/^exhaustion:/),
    }]]);
    expect(answers()).toEqual([[4, true]]);
  });

  it("is answered as refused when nothing took it, and shown again when asked again", async () => {
    const { notify, answers, ask } = carrier({ takes: false });
    await settled();
    ask(announce(1));
    ask(announce(2));
    await settled();
    expect(notify).toHaveBeenCalledTimes(2);
    expect(answers()).toEqual([[1, false], [2, false]]);
  });

  it("is refused while the settings are not loaded", async () => {
    let load = () => {};
    const { notify, answers, ask } = carrier({ ready: () => new Promise((resolve) => (load = resolve)) });
    ask(announce(1));
    await settled();
    expect(answers()).toEqual([[1, false]]);
    expect(notify).not.toHaveBeenCalled();
    load();
    await settled();
    ask(announce(2));
    await settled();
    expect(answers()[1]).toEqual([2, true]);
  });

  it("goes by the default settings when they cannot be loaded, rather than never being shown", async () => {
    const { answers, ask } = carrier({ ready: () => Promise.reject(new Error("unreadable")) });
    await settled();
    ask(announce(1));
    await settled();
    expect(answers()).toEqual([[1, true]]);
  });

  it("leaves reads to the reader, and is not shown once disposed", async () => {
    const { created, notify, answers, ask } = carrier();
    await settled();
    ask({ kind: "read", attempt: 1, agent: "claude" });
    await settled();
    created.dispose();
    ask(announce(2));
    await settled();
    expect([notify.mock.calls, answers()]).toEqual([[], []]);
  });
});

describe("the notice of an award", () => {
  it("bears the gallery's name for it and leads there, one for each", async () => {
    const { notify, awardsShown, askUsage } = carrier();
    await settled();
    askUsage(won(7));
    await settled();
    const source = { type: "stats", tab: "achievements" };
    expect(notify.mock.calls).toEqual([
      [{ title: "Achievement unlocked: Hello, Agent", body: "1 session all-time", icon: "🤝", tag: "achievement:sessions-1", source }],
      [{ title: "Achievement unlocked: Token Tycoon II", body: "20B tokens with cache reads all-time", icon: "🏆", tag: "achievement:tokens-20000000000", source }],
    ]);
    expect(awardsShown.mock.calls).toEqual([[7, ["sessions-1", "tokens-20000000000"]]]);
  });

  it("is given once however often it is asked for, and each time answered as shown", async () => {
    const { notify, awardsShown, askUsage } = carrier();
    await settled();
    askUsage(won(1, [FIRST]));
    askUsage(won(2));
    await settled();
    expect(notify).toHaveBeenCalledTimes(2);
    expect(awardsShown.mock.calls).toEqual([[1, ["sessions-1"]], [2, ["sessions-1", "tokens-20000000000"]]]);
  });

  it("is answered as not shown when nothing took it, and given when asked for again", async () => {
    const { notify, awardsShown, state, askUsage } = carrier({ takes: false });
    await settled();
    askUsage(won(1, [FIRST]));
    await settled();
    state.takes = true;
    askUsage(won(2, [FIRST]));
    await settled();
    expect(notify).toHaveBeenCalledTimes(2);
    expect(awardsShown.mock.calls).toEqual([[1, []], [2, ["sessions-1"]]]);
  });
});

describe("a notice macOS has not answered yet", () => {
  it("is not shown again when asked for again, and each ask is answered once macOS has", async () => {
    const { notify, awardsShown, digestShown, askUsage } = carrier();
    await settled();
    const answers: ((told: boolean) => void)[] = [];
    notify.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
    for (const attempt of [1, 2]) {
      askUsage(won(attempt, [FIRST]));
      askUsage(weekOver(attempt));
    }
    await settled();
    expect([notify.mock.calls.length, awardsShown.mock.calls, digestShown.mock.calls]).toEqual([2, [], []]);
    answers.forEach((answer) => answer(true));
    await settled();
    expect(awardsShown.mock.calls).toEqual([[1, ["sessions-1"]], [2, ["sessions-1"]]]);
    expect(digestShown.mock.calls).toEqual([[1, true], [2, true]]);
  });

  it("holds up the answer of a limit until then, and says which of several awards were told", async () => {
    const { notify, answers, awardsShown, ask, askUsage } = carrier();
    await settled();
    let answer = (_told: boolean) => {};
    notify.mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
    ask(announce(5));
    await settled();
    expect(answers()).toEqual([]);
    answer(false);
    await settled();
    expect(answers()).toEqual([[5, false]]);
    notify.mockResolvedValueOnce(false);
    askUsage(won(6));
    await settled();
    expect(awardsShown.mock.calls).toEqual([[6, ["tokens-20000000000"]]]);
  });
});

describe("the notice of a week that is over", () => {
  const MONDAY = Date.UTC(2026, 11, 14) / 86_400_000;

  it("says how it went and opens Weekly on it", async () => {
    const { notify, digestShown, askUsage } = carrier();
    await settled();
    askUsage(weekOver(3));
    await settled();
    expect(notify.mock.calls).toEqual([[{
      title: "Your week in KeepDeck · Dec 14 – Dec 20",
      body: "≈$80.00 spent. 3 sessions with usage.",
      tag: `digest:${MONDAY}`,
      source: { type: "stats", tab: "weekly", week: MONDAY },
    }]]);
    expect(digestShown.mock.calls).toEqual([[3, true]]);
  });

  it("is given once for one week, and again for the next", async () => {
    const { notify, digestShown, askUsage } = carrier();
    await settled();
    askUsage(weekOver(1));
    askUsage(weekOver(2));
    await settled();
    expect(notify).toHaveBeenCalledTimes(1);
    askUsage(weekOver(3, digest({ first: "2026-12-21", last: "2026-12-27", week: { monday: "2026-12-21", over: true, before: "2026-12-14", after: null } })));
    await settled();
    expect(notify).toHaveBeenCalledTimes(2);
    expect(digestShown.mock.calls).toEqual([[1, true], [2, true], [3, true]]);
  });

  it("is answered as not shown when nothing took it", async () => {
    const { digestShown, askUsage } = carrier({ takes: false });
    await settled();
    askUsage(weekOver(1));
    await settled();
    expect(digestShown.mock.calls).toEqual([[1, false]]);
  });
});

describe("the word that notices can be shown", () => {
  it("comes once the settings are loaded, or have failed to load", async () => {
    let load = () => {};
    const waiting = carrier({ ready: () => new Promise((resolve) => (load = resolve)) });
    waiting.set({ notifications: { ...DEFAULT_SETTINGS.notifications } });
    await settled();
    expect(waiting.listens).not.toHaveBeenCalled();
    load();
    await settled();
    expect(waiting.listens).toHaveBeenCalledTimes(1);

    const failed = carrier({ ready: () => Promise.reject(new Error("unreadable")) });
    await settled();
    expect(failed.listens).toHaveBeenCalledTimes(1);
  });

  it("comes again each time the notice settings change, and with no other setting", async () => {
    const { listens, set, created } = carrier();
    await settled();
    set({ artifacts: true });
    expect(listens).toHaveBeenCalledTimes(1);
    const { notifications } = DEFAULT_SETTINGS;
    set({ notifications: { ...notifications, enabled: false } });
    set({ notifications: { ...notifications, enabled: true } });
    expect(listens).toHaveBeenCalledTimes(3);
    created.dispose();
    set({ notifications: { ...notifications, enabled: false } });
    expect(listens).toHaveBeenCalledTimes(3);
  });
});
