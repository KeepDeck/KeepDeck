// @vitest-environment happy-dom
import { appendFileSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, describe, expect, it } from "vitest";
import type { LimitsPeaks } from "../ipc/generated/limits/LimitsPeaks";
import { usageBackups } from "../ipc/usageStatus";
import { picksOf, tickedOffers } from "../presentation/stats/repairView";
import { callsOf, useHost, type Ending } from "../testing/host/host";
import { startDeck, type Deck } from "../testing/host/deck";
import { STUB_AGENT } from "../testing/host/stubPlugin";
import { countTwice, forgetTeams, holdUsageStore, keptSight, seeEarlier } from "../testing/host/usageStore";
import { followed } from "../testing/host/tails";
import type { Reading, Spent, WhichWindow } from "../testing/host/usage";

/**
 * What a reader sees of an agent's usage and of its account's limits, end to
 * end on the app itself: every call counted, and counted once, however often
 * its file is read and however the app ends; every reading of a limit kept,
 * and none counted towards another window. Asked of the page as it has them
 * (`deck.usage`), never of how they are stored.
 *
 * Longer than a host test has by default: half of them load the page twice,
 * which on a busy machine alone takes many seconds.
 */
describe("usage and limits kept, on the host", { timeout: 60_000 }, () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);
  const open = async (): Promise<Deck> => {
    const d = (deck = await startDeck(host(), { callsTailed: true, proves: true }));
    await until("the page has the history kept", () => d.usage.historyIn());
    return d;
  };

  /** End the app as `how` says, its deck on disk, and start it again on the
   * same home — `meanwhile` run while it is down. */
  async function again(d: Deck, how: Ending, meanwhile?: () => void): Promise<Deck> {
    await d.deckSaved();
    d.dispose();
    deck = null;
    await host().relaunch(how, meanwhile);
    return open();
  }

  /** The instant of the last record made here. */
  let stamped = 0;
  /** The time now, later than that of every record made before. */
  function now(): number {
    while (Date.now() <= stamped) {
      // The clock moves on within a millisecond.
    }
    return (stamped = Date.now());
  }

  describe("what a session spent", () => {
    interface Call {
      id: string;
      tokens: Omit<Spent, "calls">;
      /** A running total since then, not a call. */
      began?: number;
    }
    /** A line of a conversation's file that names calls, made `at`. */
    const line = (calls: Call[], at = now()) => JSON.stringify({ type: "calls", calls, timestamp: new Date(at).toISOString() });
    const fileOf = (sessionId: string) => join(host().home, "stub-store", `${sessionId}.jsonl`);
    /** The agent writes `written` to its conversation's file. */
    const writes = (d: Deck, paneId: string, written: string) => d.type(paneId, `record ${written}`);

    /** An agent up, its file followed. */
    async function agentFollowed(d: Deck) {
      const up = await d.agentUp();
      await until("its file is followed", () => followed(host(), up.paneId));
      return up;
    }

    /** `sessionId` has spent exactly `spent`, once everything its file held
     * is counted: a call written last of all is in, and nothing beside it. */
    async function hasSpent(d: Deck, paneId: string, sessionId: string, spent: Spent) {
      const last = { id: `last-${now()}`, tokens: { output: 1 } };
      const counted = { ...spent, calls: spent.calls + 1, output: (spent.output ?? 0) + 1 };
      await writes(d, paneId, line([last]));
      await until("the call written last is counted", () => d.usage.spent(sessionId).calls >= counted.calls);
      expect(d.usage.spent(sessionId)).toEqual(counted);
    }

    it("shows the tokens of a call its agent's file records", async () => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      expect(d.usage.spent(session)).toEqual({ calls: 0 });
      await writes(d, paneId, line([{ id: "a", tokens: { input: 100, cacheRead: 40, cacheWrite: 7, cacheWrite1h: 9, output: 20, reasoning: 5 } }]));
      await until("the call is counted", () => d.usage.spent(session).calls > 0);
      expect(d.usage.spent(session)).toEqual({ calls: 1, input: 100, cacheRead: 40, cacheWrite: 7, cacheWrite1h: 9, output: 20, reasoning: 5 });
    });

    it("counts a file read whole again only for what it did not hold before", async () => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      await writes(d, paneId, line([{ id: "a", tokens: { input: 100, output: 20 } }]));
      await until("the call is counted", () => d.usage.spent(session).calls === 1);
      // The CLI writes its file anew and puts it in the old one's place: the
      // app reads it from its start. One more call in it says it was read.
      const file = fileOf(session);
      writeFileSync(`${file}.new`, `${readFileSync(file, "utf8")}${line([{ id: "b", tokens: { input: 5, output: 3 } }])}\n`);
      renameSync(`${file}.new`, file);
      await until("the new file is read", () => d.usage.spent(session).calls > 1);
      await hasSpent(d, paneId, session, { calls: 2, input: 105, output: 23 });
    });

    it("adds only what a call grew by when a later record restates it", async () => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      await writes(d, paneId, line([{ id: "a", tokens: { input: 100, output: 20 } }]));
      await until("the call is counted", () => d.usage.spent(session).calls === 1);
      await writes(d, paneId, line([{ id: "a", tokens: { input: 100, output: 65 } }]));
      await hasSpent(d, paneId, session, { calls: 1, input: 100, output: 65 });
    });

    it.each<Ending>(["quit", "crash"])("counts the same after a %s, and a call made while the app was down once", async (how) => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      await writes(d, paneId, line([{ id: "a", tokens: { input: 100, output: 20 } }]));
      await writes(d, paneId, line([{ id: "b", tokens: { cacheRead: 40, output: 2 } }]));
      await until("both calls are counted", () => d.usage.spent(session).calls === 2);
      const next = await again(d, how, () => appendFileSync(fileOf(session), `${line([{ id: "c", tokens: { input: 5, output: 3 } }])}\n`));
      await next.resumeParked(paneId);
      expect(await next.upAndBound(paneId)).toBe(session);
      await until("the file is read again", () => next.usage.spent(session).calls > 2);
      await hasSpent(next, paneId, session, { calls: 3, input: 105, cacheRead: 40, output: 25 });
    });

    /** Nobody reads a closed agent's file again: only what the app kept can
     * answer here. Where an agent comes back, its file fills a loss again. */
    it.each<Ending>(["quit", "crash"])("has what a closed agent spent after a %s", async (how) => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      const began = now();
      await writes(d, paneId, line([{ id: "a", tokens: { input: 100, output: 20, reasoning: 8 } }]));
      await writes(d, paneId, line([{ id: "b", tokens: { cacheRead: 40, cacheWrite1h: 50, output: 2 } }]));
      await until("both calls are counted", () => d.usage.spent(session).calls === 2);
      await writes(d, paneId, line([{ id: "total", tokens: { input: 130, cacheRead: 40, cacheWrite1h: 60, output: 26, reasoning: 8 }, began }]));
      await until("the total is set against them", () => d.usage.spent(session).input !== 100);
      const spent = { calls: 2, input: 130, cacheRead: 40, cacheWrite1h: 60, output: 26, reasoning: 8 };
      expect(d.usage.spent(session)).toEqual(spent);
      await d.closeAgent(paneId);
      const next = await again(d, how);
      expect(next.usage.spent(session)).toEqual(spent);
    });

    it("has a call whose booking failed once the store takes writes again", async () => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      const letGo = holdUsageStore(host().home);
      try {
        await writes(d, paneId, line([{ id: "a", tokens: { input: 100, output: 20 } }]));
        // The app waits for the lock twice, five seconds each.
        await host().until("the page knows that usage is not saved", () => d.usage.savingFails(), 30_000);
        expect(d.usage.spent(session)).toEqual({ calls: 0 });
      } finally {
        letGo();
      }
      await until("the call is counted", () => d.usage.spent(session).calls > 0);
      // The store has the call a moment before the page is told so.
      await until("the page knows that usage is saved again", () => !d.usage.savingFails());
      await hasSpent(d, paneId, session, { calls: 1, input: 100, output: 20 });
    }, 60_000);

    /** Only the agent's file has them then: it is read again from when the
     * conversation was first seen, which the app had to keep before them. */
    it("counts calls once that the app was killed ahead of booking", async () => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      await until("the first sight is kept", () => keptSight(host().home, session));
      const letGo = holdUsageStore(host().home);
      const mark = host().tape.length;
      await writes(d, paneId, line([{ id: "a", tokens: { input: 100, output: 20 } }]));
      await writes(d, paneId, line([{ id: "b", tokens: { cacheRead: 40, output: 2 } }]));
      await until("both are handed over", () => ["a", "b"].every((id) => JSON.stringify(callsOf(host(), "usage_book_calls", mark)).includes(`"id":"${id}"`)));
      expect(d.usage.spent(session)).toEqual({ calls: 0 });
      const next = await again(d, "crash", letGo);
      await next.resumeParked(paneId);
      expect(await next.upAndBound(paneId)).toBe(session);
      await until("the file is read again", () => next.usage.spent(session).calls > 1);
      await hasSpent(next, paneId, session, { calls: 2, input: 100, cacheRead: 40, output: 22 });
    });

    it("counts once what a running total holds beside its calls, also after a restart", async () => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      const began = now();
      const total = (input: number, output: number) => ({ id: "total", tokens: { input, output }, began });
      await writes(d, paneId, line([{ id: "a", tokens: { input: 100, output: 20 } }]));
      await until("the call is counted", () => d.usage.spent(session).calls === 1);
      // It holds the call, and 30 in and 4 out that no call shows.
      await writes(d, paneId, line([total(130, 24)]));
      await until("the total is set against its call", () => d.usage.spent(session).input !== 100);
      expect(d.usage.spent(session)).toEqual({ calls: 1, input: 130, output: 24 });
      // While the app is down, one more call and a total that holds it, and
      // 6 in that no call shows.
      const next = await again(d, "quit", () => appendFileSync(fileOf(session), `${line([{ id: "b", tokens: { input: 10, output: 1 } }])}\n${line([total(146, 25)])}\n`));
      await next.resumeParked(paneId);
      expect(await next.upAndBound(paneId)).toBe(session);
      await until("the file is read again", () => next.usage.spent(session).calls > 1);
      await hasSpent(next, paneId, session, { calls: 2, input: 146, output: 25 });
    });

    it("takes out what an older build counted twice, puts it back, and offers neither again", async () => {
      let d = await open();
      const { paneId, session } = await agentFollowed(d);
      await until("the first sight is kept", () => keptSight(host().home, session));
      const QUARTER = 15 * 60_000;
      const start = Math.floor(Date.now() / QUARTER) * QUARTER - 8 * QUARTER;
      const minute = (n: number) => start + n * 60_000;
      const began = start + 1;
      d = await again(d, "quit", () => seeEarlier(host().home, session, start));
      await d.resumeParked(paneId);
      expect(await d.upAndBound(paneId)).toBe(session);
      await until("its file is followed", () => followed(host(), paneId));
      const spends = async (id: string, at: number, output: number, spent: Spent) => {
        await writes(d, paneId, line([{ id, tokens: { output }, ...(id === "total" && { began }) }], at));
        await until(`${id} is counted`, () => d.usage.spent(session).output === spent.output);
      };
      await spends("a", minute(10), 100, { calls: 1, output: 100 });
      await spends("total", minute(20), 100, { calls: 1, output: 100 });
      await spends("b", minute(40), 30, { calls: 2, output: 130 });
      // 40 of it no call shows.
      await spends("total", minute(60), 170, { calls: 2, output: 170 });

      const none = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, cacheWrite1h: 0, reasoning: 0 };
      const total = (at: number, output: number, next: number, ran: number) => ({
        kind: "total",
        began,
        counts: [{ id: "total", at: minute(at), provider: "stub", model: "stub-1", tokens: { ...none, output }, tally: { began } }],
        behind: minute(at),
        next: minute(next),
        running: ran * 60_000,
      });
      const resumed = (at: number) => ({ kind: "start", at: minute(at), name: "resume" });
      const proof = [resumed(0), total(20, 100, 30, 20), resumed(30), total(60, 170, 65, 50), resumed(65)];
      d = await again(d, "quit", () => {
        countTwice(host().home, session, minute(60), 30);
        appendFileSync(fileOf(session), proof.map((row) => `${JSON.stringify({ type: "proof", row })}\n`).join(""));
      });
      expect(d.usage.spent(session)).toEqual({ calls: 2, output: 200 });

      // Follow the file as in the original run. An unfollowed file waits
      // for the ledger's one-minute grace period before repair can start.
      await d.resumeParked(paneId);
      expect(await d.upAndBound(paneId)).toBe(session);
      const known = () => d.runtime.usageRepair.getSnapshot();
      await until("the double count is found, with no screen open", () => known().repairs?.offered.length === 1);
      expect(known().repairs?.offered[0]).toMatchObject({ session: { id: session }, tokens: { output: 30 }, run: { calls: 1 }, booked: { output: 70 } });
      await d.runtime.usageRepair.apply(picksOf(tickedOffers(known().repairs, new Set())));
      const applied = known().last?.outcome;
      expect(applied).toMatchObject({ kind: "decided", notDone: [] });
      expect(await usageBackups()).toContainEqual(expect.objectContaining({ name: known().copy, kind: "beforeRepair" }));
      await until("it left the figures", () => d.usage.spent(session).output === 170);
      // The list from before the decision was not checking either.
      await until("its session was looked through again", () => known().repairs?.decided.length === 1 && known().repairs?.checking === false);
      expect(known().repairs).toMatchObject({ offered: [], decided: [{ decision: "applied" }] });

      await d.runtime.usageRepair.undo((known().repairs?.decided ?? []).map(({ id }) => id));
      await until("it is back in the figures", () => d.usage.spent(session).output === 200);
      d = await again(d, "crash");
      await d.resumeParked(paneId);
      expect(await d.upAndBound(paneId)).toBe(session);
      await until("the sessions were looked through", () => known().repairs?.checking === false);
      expect(known().repairs).toMatchObject({ offered: [], decided: [{ decision: "undone" }] });
      expect(d.usage.spent(session)).toEqual({ calls: 2, output: 200 });
    }, 120_000);

    it("counts hour-long cache writes once, whether or not a running total tells them apart", async () => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      const began = now();
      await writes(d, paneId, line([{ id: "a", tokens: { cacheWrite: 10, cacheWrite1h: 50, output: 1 } }]));
      // The call's own 60, all told as five-minute ones: nothing beside it.
      await writes(d, paneId, line([{ id: "total", tokens: { cacheWrite: 60, output: 1 }, began }]));
      await writes(d, paneId, line([{ id: "b", tokens: { cacheWrite1h: 5, output: 1 } }]));
      // Now it tells them apart, and holds 30 hour-long ones no call shows.
      await writes(d, paneId, line([{ id: "total", tokens: { cacheWrite: 10, cacheWrite1h: 85, output: 2 }, began }]));
      await until("the total is set against its calls", () => (d.usage.spent(session).cacheWrite1h ?? 0) > 55);
      await hasSpent(d, paneId, session, { calls: 2, cacheWrite: 10, cacheWrite1h: 85, output: 2 });
    });

    it("does not count the calls a new conversation's file held before it", async () => {
      const d = await open();
      const { paneId } = await agentFollowed(d);
      // A fork's file: its source's calls, with the times they were made at.
      const hourAgo = Date.now() - 3_600_000;
      const file = fileOf("s-fork");
      writeFileSync(file, `${line([{ id: "old-1", tokens: { input: 1_000 } }], hourAgo)}\n${line([{ id: "old-2", tokens: { input: 2_000 } }], hourAgo + 1_000)}\n`);
      expect(await d.report(paneId, { type: "session.bound", payload: { sessionId: "s-fork", source: "fork", transcriptPath: file } })).toBe(204);
      await until("the pane moved", () => d.pane(paneId).session?.id === "s-fork");
      // A call of its own says the file was read, what it held before too.
      appendFileSync(file, `${line([{ id: "new", tokens: { input: 5, output: 3 } }])}\n`);
      await until("its own call is counted", () => d.usage.spent("s-fork").calls > 0);
      expect(d.usage.spent("s-fork")).toEqual({ calls: 1, input: 5, output: 3 });
    });

    /** What such a file holds goes to the ledger whole, and only the ledger
     * keeps its source's spend apart. */
    it("counts nothing of its source for a fork whose file appears only once it is followed", async () => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      const hourAgo = Date.now() - 3_600_000;
      const began = now();
      const shared = line([{ id: "shared", tokens: { input: 100, output: 20 } }]);
      await writes(d, paneId, shared);
      await until("the call is counted", () => d.usage.spent(session).calls === 1);
      const total = line([{ id: "total", tokens: { input: 130, output: 24 }, began }]);
      await writes(d, paneId, total);
      await until("the total is set against its call", () => d.usage.spent(session).input !== 100);
      const file = fileOf("s-fork");
      expect(await d.report(paneId, { type: "session.bound", payload: { sessionId: "s-fork", source: "fork", transcriptPath: file } })).toBe(204);
      await until("the file is followed that is not there yet", () => followed(host(), paneId, 0, file));
      // A call from before the app watched the source: that one is known to
      // nobody by its id.
      const old = line([{ id: "old", tokens: { input: 1_000 } }], hourAgo);
      writeFileSync(file, `${old}\n${shared}\n${total}\n`);
      appendFileSync(file, `${line([{ id: "new", tokens: { input: 5, output: 3 } }])}\n`);
      await until("its own call is counted", () => d.usage.spent("s-fork").calls > 0);
      expect(d.usage.spent("s-fork")).toEqual({ calls: 1, input: 5, output: 3 });
      expect(d.usage.spent(session)).toEqual({ calls: 1, input: 130, output: 24 });
    });

    /** Usage from before teams were recorded: only the session journal knows
     * its team, and forgets the project when that is closed. */
    it("keeps the team of old usage when its project is closed", async () => {
      const d = await open();
      const { project, paneId, session } = await agentFollowed(d);
      await writes(d, paneId, line([{ id: "a", tokens: { input: 100, output: 20 } }]));
      await until("the call is counted", () => d.usage.spent(session).calls === 1);
      const [recorded] = d.usage.teams(session);
      if (recorded?.kind !== "member") throw new Error(`its team was not recorded: ${JSON.stringify(recorded)}`);
      expect(recorded.source).toBe("recorded");
      await d.closeAgent(paneId);
      const next = await again(d, "quit", () => forgetTeams(host().home));
      const consent = await next.consentFor({ kind: "closeProject", project: project.id, consent: { stops: [], folders: [], tickets: [] } });
      const projectRef = { id: project.id, instance: next.project().instance };
      expect((await next.runtime.orchestrator.close({ kind: "project", project: projectRef, consent })).kind).toBe("accepted");
      await until("the project is gone, and its journal with it", () => {
        const { journal, projects } = next.runtime.deckStore.getSnapshot();
        return projects.length === 0 && !(project.id in journal.records) && journal.tail.length === 0;
      });
      const kept = [{ kind: "member", name: recorded.name, source: "journal" }];
      await until("the ledger has taken the team over", () => next.usage.teams(session)[0]?.kind === "member");
      expect(next.usage.teams(session)).toEqual(kept);
      const last = await again(next, "quit");
      expect(last.usage.teams(session)).toEqual(kept);
      expect(last.usage.spent(session)).toEqual({ calls: 1, input: 100, output: 20 });
    });

    it("counts a late call of the conversation a pane has left for that conversation", async () => {
      const d = await open();
      const { paneId, session } = await agentFollowed(d);
      // The pane moves before the host stops reading the old file. A final
      // record can still arrive in that interval.
      const stopping = host().hold({ request: "usage_unwatch_session_file" });
      expect(await d.report(paneId, { type: "session.bound", payload: { sessionId: "s-next", source: "clear" } })).toBe(204);
      await until("the pane moved", () => d.pane(paneId).session?.id === "s-next");
      await stopping.caught;
      await writes(d, paneId, line([{ id: "late", tokens: { input: 7, output: 2 } }]));
      await until("the late call is counted", () => d.usage.spent(session).calls + d.usage.spent("s-next").calls > 0);
      stopping.release();
      expect(d.usage.spent(session)).toEqual({ calls: 1, input: 7, output: 2 });
      expect(d.usage.spent("s-next")).toEqual({ calls: 0 });
    });
  });

  describe("where a limit stands", () => {
    const FIVE_HOURS = 300;
    const inFiveHours = () => Date.now() + FIVE_HOURS * 60_000;
    interface Said {
      usedPct: number;
      resetsAt: number;
      windowMinutes: number;
      meter?: string;
    }
    /** The pane's agent reports its account's windows, through the bridge,
     * and the page is told of them. */
    async function reports(d: Deck, paneId: string, ...windows: Said[]) {
      now();
      expect(await d.report(paneId, { type: "agent.report", payload: { limits: { windows } } })).toBe(204);
      const shown = ({ windowMinutes, meter, usedPct }: Said) => d.usage.window(STUB_AGENT, { windowMinutes, meter })?.usedPct === usedPct;
      await until("the page is told of it", () => windows.every(shown));
    }
    const kept = (d: Deck, which: WhichWindow) => until("the app has kept the newest reading", () => d.usage.windowKept(STUB_AGENT, which));
    const pcts = (run: readonly Reading[] | undefined) => run?.map(({ usedPct }) => usedPct);
    const fiveHours: WhichWindow = { windowMinutes: FIVE_HOURS, meter: undefined };

    it("has the last value and every earlier reading after a restart, each once and in order", async () => {
      const d = await open();
      const { paneId } = await d.agentUp();
      const resetsAt = inFiveHours();
      for (const usedPct of [10, 20, 30]) await reports(d, paneId, { usedPct, resetsAt, windowMinutes: FIVE_HOURS });
      await kept(d, fiveHours);
      const before = d.usage.window(STUB_AGENT, fiveHours);
      expect(pcts(before?.run)).toEqual([10, 20, 30]);
      const next = await again(d, "quit");
      await until("the window is shown again", () => next.usage.window(STUB_AGENT, fiveHours) !== null);
      await until("its readings are in", () => (next.usage.window(STUB_AGENT, fiveHours)?.run.length ?? 0) > 0);
      // The same readings, at the same times.
      expect(next.usage.window(STUB_AGENT, fiveHours)).toEqual(before);
    });

    /** The accounts as they stood last say only the last of it, and may be
     * gone: the readings are kept on their own. */
    it("has every reading, the newest too, though the accounts' file is gone", async () => {
      const d = await open();
      const { paneId } = await d.agentUp();
      const resetsAt = inFiveHours();
      for (const usedPct of [10, 20, 30]) await reports(d, paneId, { usedPct, resetsAt, windowMinutes: FIVE_HOURS });
      await kept(d, fiveHours);
      const before = d.usage.window(STUB_AGENT, fiveHours)?.run ?? [];
      const next = await again(d, "quit", () => rmSync(join(host().home, "usage-cache.json")));
      // Nothing is said of a window before its account is known again.
      expect(next.usage.window(STUB_AGENT, fiveHours)).toBeNull();
      await next.resumeParked(paneId);
      await next.upAndBound(paneId);
      await reports(next, paneId, { usedPct: 40, resetsAt, windowMinutes: FIVE_HOURS });
      const run = next.usage.window(STUB_AGENT, fiveHours)?.run;
      expect(pcts(run)).toEqual([10, 20, 30, 40]);
      expect(run?.slice(0, 3)).toEqual(before);
    });

    it("counts no reading of a window that is over towards the one after it", async () => {
      const d = await open();
      const { paneId } = await d.agentUp();
      const over = Date.now() + 4_000;
      for (const usedPct of [60, 80]) await reports(d, paneId, { usedPct, resetsAt: over, windowMinutes: FIVE_HOURS });
      expect(pcts(d.usage.window(STUB_AGENT, fiveHours)?.run)).toEqual([60, 80]);
      await until("the window is over", () => Date.now() > over);
      const resetsAt = inFiveHours();
      for (const usedPct of [85, 90]) await reports(d, paneId, { usedPct, resetsAt, windowMinutes: FIVE_HOURS });
      await kept(d, fiveHours);
      const next = await again(d, "quit");
      await until("its readings are in", () => (next.usage.window(STUB_AGENT, fiveHours)?.run.length ?? 0) > 0);
      const stands = next.usage.window(STUB_AGENT, fiveHours);
      expect(stands?.usedPct).toBe(90);
      expect(pcts(stands?.run)).toEqual([85, 90]);
    });

    it("keeps two windows of one length apart by their meters", async () => {
      const d = await open();
      const { paneId } = await d.agentUp();
      const resetsAt = inFiveHours();
      const said = (meter: string, usedPct: number): Said => ({ meter, usedPct, resetsAt, windowMinutes: FIVE_HOURS });
      const which = (meter: string): WhichWindow => ({ windowMinutes: FIVE_HOURS, meter });
      // The second report names them the other way round: their order tells
      // nothing.
      await reports(d, paneId, said("plan", 10), said("model", 50));
      await reports(d, paneId, said("model", 60), said("plan", 20));
      await kept(d, which("plan"));
      await kept(d, which("model"));
      const next = await again(d, "quit");
      await until("their readings are in", () => ["plan", "model"].every((meter) => (next.usage.window(STUB_AGENT, which(meter))?.run.length ?? 0) > 0));
      expect(pcts(next.usage.window(STUB_AGENT, which("plan"))?.run)).toEqual([10, 20]);
      expect(pcts(next.usage.window(STUB_AGENT, which("model"))?.run)).toEqual([50, 60]);
    });

    it("has every other reading of a journal with a torn line", async () => {
      const from = Date.now() - 60_000;
      // The window began with the first of them: it owns none from before.
      const resetsAt = from + FIVE_HOURS * 60_000;
      // As builds up to 0.38 wrote it, a line per reading — the third cut
      // short, as a crash or a full disk leaves one.
      const written = [10, 20, 30, 40, 50].map((usedPct, i) =>
        JSON.stringify({ agent: STUB_AGENT, windowMinutes: FIVE_HOURS, usedPct, reportedAt: from + i * 1_000, flightMs: 0, resetsAt, ordinal: 0, sourcePaneId: "pane-1" }),
      );
      written[2] = written[2].slice(0, written[2].length / 2);
      await host().relaunch("quit", () => writeFileSync(join(host().home, "usage-reports.jsonl"), written.map((said) => `${said}\n`).join("")));
      const d = await open();
      const { paneId } = await d.agentUp();
      await reports(d, paneId, { usedPct: 60, resetsAt, windowMinutes: FIVE_HOURS });
      await until("the readings are in", () => (d.usage.window(STUB_AGENT, fiveHours)?.run.length ?? 0) > 1);
      expect(pcts(d.usage.window(STUB_AGENT, fiveHours)?.run)).toEqual([10, 20, 40, 50, 60]);
    });

    describe("and how high it ever stood", () => {
      const dayOf = (at: number) => {
        const day = new Date(at);
        return [day.getFullYear(), day.getMonth() + 1, day.getDate()].map((part) => String(part).padStart(2, "0")).join("-");
      };
      /** The agent's peaks over the days of `from` to `to`. */
      const peaks = async (from: number, to: number) =>
        (await invoke<LimitsPeaks | null>("limits_peaks", { from: dayOf(from), to: dayOf(to) }))?.peaks.map(({ agent, windowMinutes, usedPct, at, coveredSince }) => ({ agent, windowMinutes, usedPct, at, coveredSince }));
      /** Waits until those peaks are `want`: the app reads what it kept by
       * itself after it starts, and has none before. */
      const peaksAre = (from: number, to: number, want: Awaited<ReturnType<typeof peaks>>) =>
        host().until(`the peaks are ${JSON.stringify(want)}`, async () => isDeepStrictEqual(await peaks(from, to), want), 15_000);

      const DAY = 24 * 3_600_000;
      /** Two readings of three days ago: a five-hour window's are kept for
       * hours, so the app drops them as its first act. */
      const old = Date.now() - 3 * DAY;
      const oldLines = [95, 40].map((usedPct, i) => JSON.stringify({ agent: STUB_AGENT, windowMinutes: FIVE_HOURS, usedPct, reportedAt: old + i, resetsAt: null }));
      const oldPeak = { agent: STUB_AGENT, windowMinutes: FIVE_HOURS, usedPct: 95, at: old, coveredSince: old };
      const journal = () => readFileSync(join(host().home, "usage-reports.jsonl"), "utf8");
      const written = oldLines.map((said) => `${said}\n`).join("");
      const writeOld = () => writeFileSync(join(host().home, "usage-reports.jsonl"), written);

      it("has the peak of a reading after a restart", async () => {
        const d = await open();
        const { paneId } = await d.agentUp();
        const resetsAt = inFiveHours();
        for (const usedPct of [30, 70]) await reports(d, paneId, { usedPct, resetsAt, windowMinutes: FIVE_HOURS });
        await kept(d, fiveHours);
        const run = d.usage.window(STUB_AGENT, fiveHours)?.run ?? [];
        await again(d, "crash");
        await peaksAre(run[0].at, run[1].at, [{ agent: STUB_AGENT, windowMinutes: FIVE_HOURS, usedPct: 70, at: run[1].at, coveredSince: run[0].at }]);
      });

      it("has the peak of readings the app drops as it starts, then and after a restart", async () => {
        await host().relaunch("quit", writeOld);
        const d = await open();
        await until("the app dropped them", () => journal() === "");
        // The journal as it was before is beside it.
        expect(readFileSync(join(host().home, "usage-reports.jsonl.before-limits.bak"), "utf8")).toBe(written);
        await peaksAre(old, Date.now(), [oldPeak]);
        await again(d, "quit");
        await peaksAre(old, Date.now(), [oldPeak]);
        expect(await peaks(Date.now(), Date.now())).toEqual([]);
      });

      it("drops no reading whose peak could not be kept", async () => {
        await host().relaunch("quit", () => {
          writeOld();
          mkdirSync(join(host().home, "usage-peaks.jsonl"));
        });
        const d = await open();
        const { paneId } = await d.agentUp();
        // A reading written now says that the journal was read and written to.
        await reports(d, paneId, { usedPct: 60, resetsAt: inFiveHours(), windowMinutes: FIVE_HOURS });
        await kept(d, fiveHours);
        expect(journal().startsWith(written)).toBe(true);
        await peaksAre(old, old, [oldPeak]);
      });
    });
  });
});
