// @vitest-environment happy-dom
import { existsSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { isJsonRecord } from "@keepdeck/plugin-api";
import type { Notification } from "../domain/notifications";
import { awardsOf, streakOf, tabQuestions } from "../presentation/stats/usageQuestions";
import { pickedOf } from "../presentation/stats/usageReply.testSupport";
import { weeklyView } from "../presentation/stats/weeklyView";
import { startDeck, type Deck } from "../testing/host/deck";
import { useHost } from "../testing/host/host";
import { followed } from "../testing/host/tails";

/**
 * What the user is told of their usage without asking, end to end on the app
 * itself: an award just won, how the last week went, each once, also over a
 * restart; and the streak, which a cleared conversation does not break.
 */
describe("what is told of the usage, on the host", { timeout: 60_000 }, () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.runtime.usageFeed.look("overview", []);
    deck?.runtime.streakFeed.look("streak", []);
    deck?.dispose();
    deck = null;
  });

  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);
  const open = async (): Promise<Deck> => {
    const d = (deck = await startDeck(host(), { callsTailed: true }));
    await until("the page has the history kept", () => d.usage.historyIn());
    return d;
  };
  async function again(d: Deck, meanwhile?: () => void): Promise<Deck> {
    await d.deckSaved();
    d.dispose();
    deck = null;
    await host().relaunch("quit", meanwhile);
    return open();
  }

  const noticesOf = (d: Deck, kind: "achievement" | "digest"): Notification[] => d.notices().filter(({ tag }) => tag?.startsWith(`${kind}:`));
  /** What one of the small files beside the store holds. */
  const file = (name: string): Record<string, unknown> => {
    const path = join(host().home, name);
    const held: unknown = existsSync(path) ? JSON.parse(readFileSync(path, "utf8")) : {};
    return isJsonRecord(held) ? held : {};
  };
  /** An agent makes one call of `tokens`, dated `at`. */
  async function calls(d: Deck, tokens: number, at = Date.now()) {
    const { paneId } = await d.agentUp();
    await until("its file is followed", () => followed(host(), paneId));
    await d.type(paneId, `record ${JSON.stringify({ type: "calls", calls: [{ id: `call-${at}`, tokens: { output: tokens } }], timestamp: new Date(at).toISOString() })}`);
    return paneId;
  }

  it("tells an award once, also over a restart, and shows it as won", async () => {
    const d = await open();
    await calls(d, 10);
    await until("the first session is an award", () => noticesOf(d, "achievement").some(({ tag }) => tag === "achievement:sessions-1"));
    expect(noticesOf(d, "achievement")[0]?.source).toEqual({ type: "stats", tab: "achievements" });
    await until("it is saved as told", () => {
      const { notified } = file("achievements.json");
      return Array.isArray(notified) && notified.includes("sessions-1");
    });

    const next = await again(d);
    next.runtime.usageFeed.look("achievements", tabQuestions("achievements", pickedOf()));
    const won = () => {
      const { reply } = next.runtime.usageFeed.getSnapshot("achievements");
      return awardsOf(reply)?.found.awards?.ladders.some(({ tiers }) => tiers.some(({ award, stands }) => award.id === "sessions-1" && stands.kind === "won")) ?? false;
    };
    await until("it is won still", won);
    expect(noticesOf(next, "achievement")).toEqual([]);
  });

  it("tells once how the last week went, and opens Weekly on it", async () => {
    const d = await open();
    const { reply: thisWeek } = await weekly(d, null);
    const monday = thisWeek?.nav.older?.week;
    if (monday === undefined) throw new Error("this week has none before it");
    await calls(d, 100, Date.now() - 7 * 86_400_000);
    await until("the call is counted", () => d.usage.latest() > 0);

    // As if that week had not been told of when the app was started.
    const next = await again(d, () => rmSync(join(host().home, "digest.json")));
    await until("the week is told of", () => noticesOf(next, "digest").length === 1);
    const [{ source }] = noticesOf(next, "digest");
    if (source.type !== "stats" || source.week === undefined) throw new Error(`it opens ${JSON.stringify(source)}`);
    expect(source).toEqual({ type: "stats", tab: "weekly", week: monday });
    expect((await weekly(next, source.week)).reply).toMatchObject({ week: { over: true }, headline: { value: "100" } });
    await until("it is saved as told", () => file("digest.json").week === monday);

    const last = await again(next);
    await weekly(last, source.week);
    expect(noticesOf(last, "digest")).toEqual([]);
  });

  it("keeps the day of an agent that used nothing in the streak, over a cleared conversation and a restart", async () => {
    const d = await open();
    const { paneId } = await d.agentUp();
    expect(await d.report(paneId, { type: "usage.report", payload: { usedPct: 40 } })).toBe(204);
    const streak = (of: Deck) => {
      of.runtime.streakFeed.look("streak", [{ kind: "streak" }]);
      return streakOf(of.runtime.streakFeed.getSnapshot("streak").reply)?.found.days ?? null;
    };
    await until("today is in the streak", () => streak(d) === 1);
    expect(await d.report(paneId, { type: "session.bound", payload: { sessionId: "s-next", source: "clear" } })).toBe(204);
    await until("the pane moved", () => d.pane(paneId).session?.id === "s-next");
    expect(streak(d)).toBe(1);
    await until("the day is saved", () => Array.isArray(file("activity.json").days));

    const next = await again(d);
    await until("it is known again", () => streak(next) !== null);
    expect(streak(next)).toBe(1);
  });

  /** Weekly on `week`, once it is answered. */
  async function weekly(d: Deck, week: number | null) {
    const { usageFeed } = d.runtime;
    usageFeed.look("weekly", tabQuestions("weekly", pickedOf({ week })));
    const shown = () => {
      const { reply, current } = usageFeed.getSnapshot("weekly");
      return reply === null || !current ? null : weeklyView(reply, []);
    };
    await until("the week is answered", () => shown() !== null);
    return { reply: shown() };
  }
});
