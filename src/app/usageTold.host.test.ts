// @vitest-environment happy-dom
import { existsSync, readFileSync, renameSync, rmSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { isJsonRecord } from "@keepdeck/plugin-api";
import type { Notification } from "../domain/notifications";
import { usageBackups } from "../ipc/usageStatus";
import { awardsOf, streakOf, tabQuestions, totalsOf } from "../presentation/stats/usageQuestions";
import { pickedOf } from "../presentation/stats/usageReply.testSupport";
import { weeklyView } from "../presentation/stats/weeklyView";
import { startDeck, type Deck } from "../testing/host/deck";
import { useHost } from "../testing/host/host";
import { followed } from "../testing/host/tails";
import { keptSight, seeEarlier } from "../testing/host/usageStore";

/**
 * What is told of the usage without asking, end to end on the app itself. The
 * page: how the ledger stands, and never what is booked. The user: an award
 * just won, how the last week went, each once, also over a restart; and the
 * streak, which a cleared conversation does not break.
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
  /** The pane's agent makes one call of `tokens`, dated `at`, once this
   * launch follows its file. One from before its session was first seen is
   * not booked. */
  async function spends(d: Deck, paneId: string, tokens: number, at?: number) {
    await until("its file is followed", () => followed(host(), paneId, host().launchedAt()));
    const made = at ?? Date.now();
    await d.type(paneId, `record ${JSON.stringify({ type: "calls", calls: [{ id: `call-${made}`, tokens: { output: tokens } }], timestamp: new Date(made).toISOString() })}`);
  }
  /** A new agent makes one call of `tokens`, now. */
  async function calls(d: Deck, tokens: number) {
    const { paneId } = await d.agentUp();
    await spends(d, paneId, tokens);
  }

  /** What the ledger told the page from `mark` on the tape, as it crossed. */
  const toldFrom = (mark: number): { line: string; message: Record<string, unknown> }[] =>
    host().tape.slice(mark).flatMap(({ way, line }) => {
      const said: unknown = way === "← host" ? JSON.parse(line) : null;
      return isJsonRecord(said) && isJsonRecord(said.message) && said.message.kind === "ledger" ? [{ line, message: said.message }] : [];
    });
  /** The tokens of the last seven days, once Overview is open. */
  async function sevenDays(d: Deck, tokens: number) {
    d.runtime.usageFeed.look("overview", tabQuestions("overview", pickedOf()));
    await until("the figures are there", () => totalsOf(d.runtime.usageFeed.getSnapshot("overview").reply)?.found.sum.tokens === tokens);
  }

  it("tells the page how the ledger stands at the start and none of what is booked, which Overview has once it opens", async () => {
    const d = await open();
    await calls(d, 100);
    await until("the call is booked", () => d.usage.latest() > 0);
    const next = await again(d);
    const told = toldFrom(host().launchedAt());
    expect(told.length).toBeGreaterThan(0);
    for (const { message } of told) expect(Object.keys(message).sort()).toEqual(["kind", "rev", "status"]);
    expect(told.reduce((bytes, { line }) => bytes + line.length, 0)).toBeLessThan(10_000);
    await sevenDays(next, 100);
  });

  it("tells a page loaded anew over the same app where the ledger stands, and answers it the same", async () => {
    const d = await open();
    await calls(d, 100);
    await sevenDays(d, 100);
    const rev = d.usage.rev();
    await d.deckSaved();
    d.runtime.usageFeed.look("overview", []);
    d.dispose();
    deck = null;
    const mark = host().tape.length;
    const next = await open();
    expect(toldFrom(mark).length).toBeGreaterThan(0);
    expect(next.usage.rev()).toBeGreaterThanOrEqual(rev);
    await sevenDays(next, 100);
  });

  it("says that the store is gone, and names the backup beside it with the command that brings it back", async () => {
    const d = await open();
    await d.deckSaved();
    d.dispose();
    deck = null;
    const backup = "usage.sqlite.v4.bak";
    await host().relaunch("quit", () => renameSync(join(host().home, "usage.sqlite"), join(host().home, backup)));
    const next = (deck = await startDeck(host(), { callsTailed: true }));
    await until("the page knows of the trouble", () => next.usage.savingFails());
    const [last] = toldFrom(host().launchedAt()).slice(-1);
    expect(last?.message.status).toMatchObject({ trouble: { code: "gone", copies: backup } });
    expect(next.usage.historyIn()).toBe(false);
    const [found, ...others] = await usageBackups();
    expect(others).toEqual([]);
    expect(found).toMatchObject({ name: backup, kind: "beforeUpdate" });
    expect(found?.command.slice(-2)).toEqual(["--restore-usage", backup]);
  });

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

  /** The app is started four times in it. */
  it("tells once how the last week went, and opens Weekly on it", { timeout: 90_000 }, async () => {
    const DAY = 86_400_000;
    const first = await open();
    const { paneId, session } = await first.agentUp();
    await until("the first sight is kept", () => keptSight(host().home, session));
    const d = await again(first, () => seeEarlier(host().home, session, Date.now() - 8 * DAY));
    await d.resumeParked(paneId);
    expect(await d.upAndBound(paneId)).toBe(session);
    await spends(d, paneId, 100, Date.now() - 7 * DAY);
    await weekly(d, null);
    await until("this week has one before it", () => weekShown(d)?.nav.older != null);
    const monday = weekShown(d)?.nav.older?.week;

    // As if that week had not been told of when the app was started.
    const next = await again(d, () => rmSync(join(host().home, "digest.json"), { force: true }));
    await until("the week is told of", () => noticesOf(next, "digest").length === 1);
    const [{ source }] = noticesOf(next, "digest");
    if (source.type !== "stats" || source.week === undefined) throw new Error(`it opens ${JSON.stringify(source)}`);
    expect(source).toEqual({ type: "stats", tab: "weekly", week: monday });
    expect(await weekly(next, source.week)).toMatchObject({ week: { over: true }, headline: { value: "100" } });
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

  /** Weekly as it stands; null before what it asks is answered. */
  function weekShown(d: Deck) {
    const { reply, current } = d.runtime.usageFeed.getSnapshot("weekly");
    return reply === null || !current ? null : weeklyView(reply, []);
  }
  /** Weekly on `week`, once it is answered. */
  async function weekly(d: Deck, week: number | null) {
    d.runtime.usageFeed.look("weekly", tabQuestions("weekly", pickedOf({ week })));
    await until("the week is answered", () => weekShown(d) !== null);
    return weekShown(d);
  }
});
