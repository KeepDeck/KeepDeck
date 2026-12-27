// @vitest-environment happy-dom
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LimitsRead } from "@keepdeck/plugin-api";
import { callsOf, pageLogged, roundTrip, useHost } from "../testing/host/host";
import { quitAfter, startDeck, type Deck } from "../testing/host/deck";
import { STUB_PLUGIN_ID, type StubAgentControl } from "../testing/host/stubPlugin";
import * as tails from "../testing/host/tails";
import { field } from "../testing/host/tails";
import { limitsClaim } from "../ipc/limits";
import { TAIL_RETRY_MS } from "./usageChannelTails";

/**
 * What the page's usage channel makes of an agent's numbers, end to end on
 * the app itself: its reports through the bridge, the records of its
 * conversation's file the native tailer follows, the account's limits its
 * plugin reads, and the stores its plugin names to read cold at boot.
 */
describe("the usage channel, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async (told: Partial<StubAgentControl> = {}) => (deck = await startDeck(host(), told));
  const until = (label: string, ok: () => boolean, ms = 15_000) => host().until(label, ok, ms);
  const usage = (payload: Record<string, unknown>) => ({ type: "usage.report", payload });
  const paneUsage = (d: Deck, paneId: string) => d.runtime.paneUsage.getSnapshot().panes.get(paneId);
  /** The stub's account as the page is told of it. */
  const account = (d: Deck) => d.runtime.limits.getSnapshot()?.agents.find((known) => known.agent === "stub");
  const pcts = (d: Deck) => {
    const known = account(d)?.account;
    return known?.kind === "reported" ? known.windows.map((window) => window.usedPct) : null;
  };
  const tailsOf = (paneId: string, mark = 0) => tails.tailsOf(host(), paneId, mark);
  const unwatches = (paneId: string, mark = 0) => tails.unwatches(host(), paneId, mark);
  const followed = (paneId: string) => tails.followed(host(), paneId);
  /** An agent up, its file followed. */
  const followedUp = async (d: Deck) => {
    const up = await d.agentUp();
    await until("its file is followed", () => followed(up.paneId));
    return up;
  };
  /** A file of the stub's store, as the CLI keeps it: a line per record. */
  const storeFile = (d: Deck, name: string, ...records: Record<string, unknown>[]) => {
    mkdirSync(d.stub.storeDir, { recursive: true });
    const path = join(d.stub.storeDir, name);
    writeFileSync(path, records.map((record) => `${JSON.stringify(record)}\n`).join(""));
    return path;
  };

  describe("a pane's reports", () => {
    it("applies a verified report's account claim, booked to the pane that made it", async () => {
      const d = await open();
      const { paneId } = await d.agentUp();
      expect(await d.report(paneId, usage({ limits: { usedPct: 30 } }))).toBe(204);
      await until("the page is told of it", () => account(d) !== undefined);
      expect(pcts(d)).toEqual([30]);
      expect(callsOf(host(), "limits_claim")).toEqual([{ claim: expect.objectContaining({ agent: "stub", pane: paneId, replay: false }) }]);
    });

    it("carries a record of the pane's file into its numbers", async () => {
      const d = await open();
      const { paneId } = await followedUp(d);
      await d.type(paneId, 'record {"type":"usage","usedPct":10}');
      await until("the record is read", () => paneUsage(d, paneId)?.context?.usedPct === 10);
    });

    it("books a followed file's calls under the conversation its tail follows, not the one the pane moved to", async () => {
      const d = await open();
      const { paneId, session } = await followedUp(d);
      // The agent moves to another conversation, naming no file of it. The
      // old file's let-go is still on its way, so what it says is still told.
      const lettingGo = host().hold({ request: "usage_unwatch_session_file" });
      expect(await d.report(paneId, { type: "session.bound", payload: { sessionId: "s-moved", source: "clear" } })).toBe(204);
      await until("the pane moved", () => d.pane(paneId).session?.id === "s-moved");
      const mark = host().tape.length;
      await d.type(paneId, 'record {"type":"usage","calls":["call-1"]}');
      await until("its calls are booked", () => callsOf(host(), "usage_book_calls", mark).length > 0);
      expect(callsOf(host(), "usage_book_calls", mark)).toEqual([
        { reports: [expect.objectContaining({ agent: "stub", named: session, held: "s-moved", calls: [expect.objectContaining({ id: "call-1" })] })] },
      ]);
      lettingGo.release();
    });

    it("lets a pane's numbers go when the pane leaves the deck, and keeps the account's", async () => {
      const d = await open();
      const { paneId } = await d.agentUp();
      expect(await d.report(paneId, usage({ usedPct: 20, limits: { usedPct: 30 } }))).toBe(204);
      expect(paneUsage(d, paneId)).toBeDefined();
      await until("the page is told of the account", () => account(d) !== undefined);
      await d.closeAgent(paneId);
      expect(paneUsage(d, paneId)).toBeUndefined();
      expect(callsOf(host(), "limits_pane_anew")).toContainEqual({ pane: paneId });
      expect(pcts(d)).toEqual([30]);
    });
  });

  describe("following a pane's file", () => {
    it("follows the file a binding names, read for exactly what its plugin declares", async () => {
      const d = await open();
      const { paneId, session } = await followedUp(d);
      // No secret: the tail is the deck's own reader of the file, and what it
      // reads crosses no door.
      expect(tailsOf(paneId)).toContainEqual({
        path: join(d.stub.storeDir, `${session}.jsonl`),
        agent: "stub",
        session,
        // Its numbers' records, then its turns': the usage watch first.
        watches: [expect.objectContaining({ lane: "usage" }), expect.objectContaining({ lane: "status" })],
        siblings: null,
        since: expect.anything(),
      });
    });

    it("follows nothing for an agent whose plugin declares no tail", async () => {
      const d = await open({ tailed: false });
      const { paneId } = await d.agentUp();
      await roundTrip();
      // Nor the question its follow would begin with: from when to read.
      expect(callsOf(host(), "usage_since")).toEqual([]);
      expect(tailsOf(paneId)).toEqual([]);
    });

    it("follows nothing a binding under a forged secret names", async () => {
      const d = await open();
      const { paneId } = await followedUp(d);
      const mark = host().tape.length;
      // Swaps to another conversation: the secret alone decides. The forged
      // one names a conversation and a file of its own, and is refused at
      // the bridge's door.
      const swap = (sessionId: string) => ({ type: "session.bound", payload: { sessionId, source: "clear", transcriptPath: storeFile(d, `${sessionId}.jsonl`) } });
      expect(await d.report(paneId, { ...swap("s-forged"), token: "forged" })).toBe(403);
      // The same, under the pane's own secret, is followed — and by then the
      // forged one would have been too.
      const control = swap("s-control");
      expect(await d.report(paneId, control)).toBe(204);
      await until("the control's file is followed", () => tailsOf(paneId, mark).some((tail) => field(tail, "path") === control.payload.transcriptPath));
      expect(tailsOf(paneId, mark).map((tail) => field(tail, "session"))).toEqual(["s-control"]);
    });

    it("follows nothing for a binding that names no file, when its plugin's search finds none", async () => {
      const d = await open({ keepsStore: false });
      const { paneId } = await d.agentUp();
      await until("its plugin searched, and found nothing", () => tails.searchedInVain(host(), d, paneId));
      // A follow asks this at once, and is sent only on the answer.
      expect(callsOf(host(), "usage_since")).toEqual([]);
      expect(tailsOf(paneId)).toEqual([]);
    });

    it("lets go of the file when its pane leaves the deck", async () => {
      const d = await open();
      const { paneId } = await followedUp(d);
      const mark = host().tape.length;
      await d.closeAgent(paneId);
      await until("its file is let go", () => unwatches(paneId, mark) > 0);
    });

    it("lets go of a file whose follow lands after its pane left — once the follow was answered", async () => {
      const d = await open();
      const landing = host().hold({ reply: "usage_watch_session_file" });
      const { paneId } = await d.agentUp();
      await landing.caught;
      const mark = host().tape.length;
      await d.closeAgent(paneId);
      // Its let-go waits its turn behind the follow, so the core never hears
      // the two the wrong way round.
      await roundTrip();
      expect(unwatches(paneId, mark)).toBe(0);
      landing.release();
      await until("the follow is let go of", () => unwatches(paneId, mark) > 0);
    });
  });

  describe("a conversation its plugin finds", () => {
    /** An agent bound to a conversation whose file it named nowhere — as a
     * CLI resumed in its own terminal does — and that file, kept after its
     * plugin first looked and found nothing. */
    const unfound = async (d: Deck) => {
      const up = await d.agentUp();
      await until("its plugin searched, and found nothing", () => tails.searchedInVain(host(), d, up.paneId));
      const path = storeFile(d, `${up.session}.jsonl`);
      // Nothing the deck owes moves it now, so nothing searches again of
      // itself before the page's slow timer: what follows the file is what
      // each scenario does next. The page is told nothing of a file that
      // appears, so there is no word to wait for that it passed this one by.
      return { ...up, path };
    };
    /** Whether the page has followed `path` for the pane, from `mark` on. */
    const follows = (paneId: string, path: string, mark = 0) => tailsOf(paneId, mark).some((tail) => field(tail, "path") === path);
    /** The follow came sooner than the slow timer's first tick for a page
     * started at `pageStarted`: the timer cannot be what found it. */
    const beforeTheTimer = (pageStarted: number) => expect(Date.now() - pageStarted).toBeLessThan(TAIL_RETRY_MS);

    it("follows the file its plugin finds for a conversation the deck holds and no process of this launch bound", async () => {
      // The app quits with an agent bound; at the next launch its resumed
      // process says nothing — as a CLI resumed in its own terminal does.
      const { paneId, session } = await quitAfter(host(), (d) => d.agentUp(), (onDisk, up) => onDisk.includes(up.session));
      const path = join(host().home, "stub-store", `${session}.jsonl`);
      const pageStarted = Date.now();
      deck = await startDeck(host(), { unbound: true });
      // The saved binding is enough for the search once a new plan supplies the token.
      await deck.resumeParked(paneId);
      await until("the found file is followed", () => follows(paneId, path, host().launchedAt()));
      beforeTheTimer(pageStarted);
      expect(tailsOf(paneId, host().launchedAt()).find((tail) => field(tail, "path") === path)).toMatchObject({ agent: "stub", session });
    });

    it("searches again when the deck's panes change", async () => {
      const pageStarted = Date.now();
      const d = await open({ keepsStore: false });
      const { paneId, path } = await unfound(d);
      const teamId = d.pane(paneId).team.teamId;
      await d.memberUp(teamId, "reviewer");
      await until("the found file is followed", () => follows(paneId, path));
      beforeTheTimer(pageStarted);
    });

    it("searches again on its slow timer while nothing changes", async () => {
      // The page's intervals alone are the test's to advance; the app, the
      // host and the disk run in real time.
      vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
      try {
        const d = await open({ keepsStore: false });
        const { paneId, path } = await unfound(d);
        const revision = d.runtime.deckStore.revision();
        const searches = d.stub.lookups;
        vi.advanceTimersByTime(TAIL_RETRY_MS - 1);
        await roundTrip();
        expect(d.stub.lookups).toBe(searches);
        vi.advanceTimersByTime(1);
        await until("the found file is followed", () => follows(paneId, path));
        // Nothing was written to the deck meanwhile, and its declarations
        // stood: the timer is what searched.
        expect(d.runtime.deckStore.revision()).toBe(revision);
      } finally {
        vi.useRealTimers();
      }
    });

    it("follows nothing a search finds after its pane left", async () => {
      const d = await open({ keepsStore: false });
      const { paneId } = await unfound(d);
      let finish = () => {};
      d.stub.lookupHeld = new Promise<void>((resolve) => (finish = resolve));
      const searches = d.stub.lookups;
      const teamId = d.pane(paneId).team.teamId;
      const reviewer = await d.memberUp(teamId, "reviewer");
      await until("its plugin searches again", () => d.stub.lookups > searches);
      await d.closeAgent(paneId);
      finish();
      // The search for the reviewer's, held with it and begun after it, is
      // over: so is the one for the pane that left.
      await until("the searches are over", () => tails.foundNothing(host(), reviewer) > 0);
      expect(callsOf(host(), "usage_since")).toEqual([]);
      expect(tailsOf(paneId)).toEqual([]);
    });
  });

  describe("the account's limits", () => {
    const limits = (usedPct: number, sourceAt = Date.now()): LimitsRead => ({ body: JSON.stringify({ usedPct }), sourceAt });
    let probes = 0;
    /** Wait until the limits' machine has decided on all the page told it by
     * this call, and asked the page for what it made of that: it takes what
     * it is told in order and asks before it goes on, so a claim for an agent
     * nobody runs, told last, shows only after it. A round trip would not do:
     * a read is asked for by the app itself. */
    const limitsDecided = async (d: Deck) => {
      const agent = `probe-${(probes += 1)}`;
      const account = { kind: "unavailable" as const, reportedAt: Date.now() };
      await limitsClaim({ agent, pane: null, account, witness: { kind: "notNeeded" }, replay: false, takenAt: null });
      await until("the limits have what was told last", () => d.runtime.limits.getSnapshot()?.agents.some((known) => known.agent === agent) === true);
    };

    it("reads its plugin's limits at boot, and an agent starting right after asks nothing more", async () => {
      let reads = 0;
      const d = await open({ limitsRead: () => ((reads += 1), Promise.resolve(limits(25))) });
      await until("the boot read is in", () => account(d) !== undefined);
      expect(pcts(d)).toEqual([25]);
      await d.agentUp();
      await limitsDecided(d);
      expect(reads).toBe(1);
    });

    it("reads an agent's limits at once when it starts and no read has answered", async () => {
      let reads = 0;
      const d = await open({
        limitsRead: () => ((reads += 1), reads === 1 ? Promise.reject(new Error("HTTP 401")) : Promise.resolve(limits(25))),
      });
      await until("the boot read has failed, and the page took it so", () => reads === 1 && pageLogged(host(), "limits cannot be read: HTTP 401").length === 1);
      await d.agentUp();
      await until("a live pane's read", () => reads === 2);
      await until("its answer is in", () => account(d) !== undefined);
    });

    it("dates the account by when its source saw it", async () => {
      const seen = Date.now() - 60_000;
      const d = await open({ limitsRead: () => Promise.resolve(limits(25, seen)) });
      await until("the boot read is in", () => account(d) !== undefined);
      expect(account(d)).toMatchObject({ reportedAt: seen });
    });

    it("reads one at a time: a start while the boot read is out waits for it, and asks only if it failed", async () => {
      const answers: { resolve: (read: LimitsRead) => void; reject: (error: Error) => void }[] = [];
      let active = 0;
      let most = 0;
      const read = () =>
        new Promise<LimitsRead>((resolve, reject) => {
          active += 1;
          most = Math.max(most, active);
          answers.push({
            resolve: (answer) => ((active -= 1), resolve(answer)),
            reject: (error) => ((active -= 1), reject(error)),
          });
        });
      const d = await open({ limitsRead: read });
      await until("the boot read is out", () => answers.length === 1);
      // A live pane asks while the boot read is out: it waits for it.
      await d.agentUp();
      await limitsDecided(d);
      expect(answers).toHaveLength(1);
      answers[0]?.reject(new Error("HTTP 401"));
      await until("the live read follows", () => answers.length === 2);
      // The page shown again while that read is out asks nothing more.
      document.dispatchEvent(new Event("visibilitychange"));
      await limitsDecided(d);
      expect(answers).toHaveLength(2);
      const seen = Date.now() - 2_000;
      answers[1]?.resolve(limits(20, seen));
      await until("it is in", () => account(d)?.reportedAt === seen);
      await limitsDecided(d);
      expect(answers).toHaveLength(2);
      expect(most).toBe(1);
    });
  });

  describe("the stores read cold at boot", () => {
    /** A file of the stub's store, written before the page starts. */
    const sweptFile = (record: Record<string, unknown>) => {
      const dir = join(host().home, "stub-store");
      mkdirSync(dir, { recursive: true });
      const path = join(dir, "swept.jsonl");
      writeFileSync(path, `${JSON.stringify(record)}\n`);
      return path;
    };

    it("reads the file its plugin names at boot for the account, dated by the record's own time, once", async () => {
      const written = new Date(Date.now() - 120_000);
      const path = sweptFile({ type: "usage", limits: { usedPct: 40 }, timestamp: written.toISOString() });
      const d = await open({ sweep: [path] });
      await until("the account is read from it", () => account(d) !== undefined);
      expect(account(d)?.reportedAt).toBe(written.getTime());
      expect(pcts(d)).toEqual([40]);
      // No pane: nothing to book it to but the account.
      expect(d.runtime.paneUsage.getSnapshot().panes.size).toBe(0);
      expect(callsOf(host(), "usage_read_store_cold")).toEqual([{ path, watches: [expect.objectContaining({ lane: "usage" })] }]);
      // Once a launch: its plugin coming back declares the sweep again, and
      // nothing is read again.
      await d.runtime.plugins.pluginHost.setEnabled(STUB_PLUGIN_ID, false);
      await d.runtime.plugins.pluginHost.setEnabled(STUB_PLUGIN_ID, true);
      await until("its plugin is back", () => d.runtime.plugins.pluginRegistries.agents.list().some(({ entry }) => entry.id === "stub"));
      await roundTrip();
      expect(callsOf(host(), "usage_read_store_cold")).toHaveLength(1);
    });

    it("dates a record that says it is from the future by its file's age instead", async () => {
      const path = sweptFile({ type: "usage", limits: { usedPct: 40 }, timestamp: "2099-01-01T00:00:00.000Z" });
      const age = Math.floor(statSync(path).mtimeMs);
      const d = await open({ sweep: [path] });
      await until("the account is read from it", () => account(d) !== undefined);
      expect(Math.floor(account(d)?.reportedAt ?? 0)).toBe(age);
    });
  });
});
