// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { UsageGroupKey } from "../ipc/generated/usage/UsageGroupKey";
import { localDayNamed } from "../presentation/stats/calendar";
import { windowQuestions } from "../presentation/stats/limitRows";
import { accountLimitsView } from "../presentation/stats/providersView";
import type { StatsPeriod } from "../presentation/stats/statsPeriods";
import { groupKey } from "../presentation/stats/usageGroups";
import { openedOf, rhythmOf, tableOf, tabQuestions, timelineOf, totalsOf } from "../presentation/stats/usageQuestions";
import type { StatsTab } from "../domain/usage/statsTabs";
import { weeklyView } from "../presentation/stats/weeklyView";
import { agentLimits, limitsStanding } from "../presentation/usage/limits.testSupport";
import { startDeck, type Deck } from "../testing/host/deck";
import { STUB_AGENT } from "../testing/host/stubPlugin";
import { callsOf, useHost } from "../testing/host/host";
import { followed } from "../testing/host/tails";

/**
 * The figures of an open tab, end to end on the app itself: asked of the
 * core as Overview asks for them, and right again by themselves when usage
 * comes in, time passes, another pick is made or an ask fails.
 */
describe("the figures of the open tab, on the host", { timeout: 60_000 }, () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.runtime.usageFeed.look("overview", []);
    deck?.dispose();
    deck = null;
  });

  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);

  /** A deck with an agent whose file is followed. */
  async function withAgent() {
    const d = (deck = await startDeck(host(), { callsTailed: true }));
    await until("the page has the history kept", () => d.usage.historyIn());
    const { paneId } = await d.agentUp();
    await until("its file is followed", () => followed(host(), paneId));
    const { usageFeed } = d.runtime;
    return {
      feed: usageFeed,
      look: (period: StatsPeriod) => usageFeed.look("overview", tabQuestions("overview", { period, workspace: null, measure: "tokens", dimension: "workspace", opened: null, week: null })),
      /** The agent makes a call of `tokens`, dated `at`. */
      calls: (id: string, tokens: number, at = Date.now()) =>
        d.type(paneId, `record ${JSON.stringify({ type: "calls", calls: [{ id, tokens: { output: tokens } }], timestamp: new Date(at).toISOString() })}`),
      tokens: (tab: StatsTab = "overview") => totalsOf(usageFeed.getSnapshot(tab).reply)?.found.sum.tokens,
      span: () => totalsOf(usageFeed.getSnapshot("overview").reply)?.question.span,
    };
  }

  it("asks nothing while no screen is open, and has what was booked meanwhile when one opens", async () => {
    const { look, calls, tokens } = await withAgent();
    const before = deck?.usage.rev() ?? 0;
    await calls("a", 100);
    await until("the call is booked", () => (deck?.usage.latest() ?? 0) > 0);
    await until("the page heard of new figures", () => (deck?.usage.rev() ?? 0) > before);
    expect(callsOf(host(), "usage_ask")).toEqual([]);
    look(7);
    await until("it is in the figures", () => tokens() === 100);
  });

  it("shows a booking without the screen being opened again", async () => {
    const { look, calls, tokens, feed } = await withAgent();
    look(7);
    await until("the first answer is in", () => tokens() === 0);
    await calls("a", 100);
    await until("the call is in the figures", () => tokens() === 100);
    await calls("b", 20);
    await until("the next one too", () => tokens() === 120);
    // One answer, one state: the bars hold what the total does.
    const steps = timelineOf(feed.getSnapshot("overview").reply)?.found.steps ?? [];
    expect(steps.reduce((sum, step) => sum + step.sum.tokens, 0)).toBe(120);
  });

  it("grows an opened group and its session together, by one answer", async () => {
    const { calls, feed } = await withAgent();
    await calls("a", 100);
    const look = (opened: UsageGroupKey | null) =>
      feed.look("breakdown", tabQuestions("breakdown", { period: 7, workspace: null, measure: "tokens", dimension: "team", opened, week: null }));
    look(null);
    const group = () => tableOf(feed.getSnapshot("breakdown").reply)?.found.groups[0];
    await until("the group is in", () => group()?.sum.tokens === 100);
    const of = group()?.of;
    look(of ? groupKey(of) : null);
    await until("it is open", () => openedOf(feed.getSnapshot("breakdown").reply) !== null);

    const seen: unknown[] = [];
    const tokensOf = () => [group()?.sum.tokens, openedOf(feed.getSnapshot("breakdown").reply)?.found.groups.map((session) => session.sum.tokens)];
    const stop = feed.subscribe(() => seen.push(tokensOf()));
    await calls("b", 20);
    await until("the next call is in it", () => group()?.sum.tokens === 120);
    stop();
    expect(tokensOf()).toEqual([120, [120]]);
    expect(seen, "never one without the other").not.toContainEqual([120, [100]]);
  });

  const weekly = (week: number | null) =>
    tabQuestions("weekly", { period: 7, workspace: null, measure: "tokens", dimension: "workspace", opened: null, week });

  it("grows the week's headline, its bars and its calendar together", async () => {
    const { calls, feed, tokens } = await withAgent();
    feed.look("weekly", weekly(null));
    await until("the first answer is in", () => tokens("weekly") === 0);
    const seen: (number | undefined)[][] = [];
    const sums = () => {
      const { reply } = feed.getSnapshot("weekly");
      const add = (each: readonly { tokens: number }[] = []) => each.reduce((sum, { tokens }) => sum + tokens, 0);
      return [tokens("weekly"), add(rhythmOf(reply)?.found.weekdays), add(timelineOf(reply)?.found.steps.map(({ sum }) => sum))];
    };
    const stop = feed.subscribe(() => seen.push(sums()));
    await calls("a", 100);
    await until("the call is in the week", () => tokens("weekly") === 100);
    stop();
    expect(sums()).toEqual([100, 100, 100]);
    expect(seen.filter((each) => new Set(each).size > 1), "never one without the others").toEqual([]);
  });

  it("opens the week a digest names by its Monday, whole", async () => {
    const { calls, feed } = await withAgent();
    feed.look("weekly", weekly(null));
    const thisMonday = () => totalsOf(feed.getSnapshot("weekly").reply)?.week?.monday ?? null;
    await until("this week is in", () => thisMonday() !== null);
    const monday = thisMonday() ?? "";
    await calls("friday", 100, Date.parse(`${monday}T12:00:00`) - 3 * 86_400_000);
    feed.look("weekly", weekly(localDayNamed(monday) - 7));
    const shown = () => {
      const { reply } = feed.getSnapshot("weekly");
      return reply === null ? null : weeklyView(reply, []);
    };
    await until("that week is in", () => shown()?.headline.value === "100");
    expect(shown()).toMatchObject({ week: { over: true }, headline: { label: "Tokens that week" }, nav: { newer: { week: null } } });
  });

  it("names more in the hover card of a limit once a call comes in", async () => {
    const { calls, feed } = await withAgent();
    const now = Date.now();
    const window = { resetsAt: now + 2 * 3_600_000, beginsAt: now - 3 * 3_600_000, readAt: now };
    const limits = limitsStanding([agentLimits(STUB_AGENT, [window])], now);
    feed.look("limits", windowQuestions(limits, []));
    const notes = () => {
      const view = accountLimitsView({ limits, reply: feed.getSnapshot("limits").reply, colors: new Map() });
      return view.kind === "cards" ? view.cards[0]?.charted[0]?.chart.usage.map((step) => step.note) : undefined;
    };
    await calls("a", 100);
    await until("the call is named", () => notes()?.includes("This machine that hour: 100 tokens") ?? false);
    await calls("b", 20);
    await until("so is the next", () => notes()?.includes("This machine that hour: 120 tokens") ?? false);
  });

  it("keeps the earlier answer, marked, while a new pick is answered, and drops one that comes too late", async () => {
    const { look, calls, tokens, span, feed } = await withAgent();
    await calls("a", 100);
    look(7);
    await until("the first answer is in", () => tokens() === 100);

    const slow = host().hold({ reply: "usage_ask" });
    look(30);
    await slow.caught;
    expect([feed.getSnapshot("overview").current, span()]).toEqual([false, { kind: "last", days: 7 }]);
    const spans: unknown[] = [];
    const stop = feed.subscribe(() => spans.push(span()));
    look(90);
    slow.release();
    await until("the last pick is answered", () => feed.getSnapshot("overview").current);
    stop();
    expect(span()).toEqual({ kind: "last", days: 90 });
    expect(spans, "the pick in between is never shown").not.toContainEqual({ kind: "last", days: 30 });
  });

  it("keeps the figures when an ask fails, says since when, and is right again by itself", async () => {
    const { look, calls, tokens, feed } = await withAgent();
    await calls("a", 100);
    look(7);
    await until("the first answer is in", () => tokens() === 100);

    const mend = host().fail("usage_ask");
    await calls("b", 20);
    await until("the ask has failed", () => feed.getSnapshot("overview").failedAt !== null);
    expect(tokens()).toBe(100);
    mend();
    await until("it was asked again", () => tokens() === 120);
    expect(feed.getSnapshot("overview").failedAt).toBeNull();
  });

  it("asks again when the answer no longer holds, though nothing is booked", async () => {
    const { look, calls, tokens, feed } = await withAgent();
    look(7);
    await until("the first answer is in", () => tokens() === 0);
    // A call from a clock that runs ahead: booked now, and counted once its
    // time has come.
    const at = Date.now() + 6_000;
    await calls("ahead", 100, at);
    await until("the figures shown know of it", () => feed.getSnapshot("overview").reply?.holdsUntil === at);
    expect(tokens()).toBe(0);
    const mark = host().tape.length;
    await until("its time has come", () => tokens() === 100);
    expect(Date.now()).toBeGreaterThanOrEqual(at);
    expect(callsOf(host(), "usage_ask", mark).length, "asked when it was due, not all the time").toBeLessThanOrEqual(2);
  });
});
