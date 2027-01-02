// @vitest-environment happy-dom
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { callsOf, pageLogged, roundTrip, useHost } from "../testing/host/host";
import { quitAfter, startDeck, type Deck } from "../testing/host/deck";
import type { StubAgentControl } from "../testing/host/stubPlugin";
import { field, followed, foundNothing, lanesOf, linked, narrowings, searchedInVain, tailsOf, unwatches } from "../testing/host/tails";

/**
 * How the page follows a pane's conversation file through the app's native
 * tailer, end to end: across a suspend and a resume, against its plugin's
 * own search, as a companion in the pane's process takes the turns' records
 * over, from where the ledger left off, and into the other stores its
 * records name.
 */
describe("following a pane's file, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async (told: Partial<StubAgentControl> = {}) => (deck = await startDeck(host(), told));
  const until = (label: string, ok: () => boolean, ms = 15_000) => host().until(label, ok, ms);
  const mark = () => host().tape.length;
  const hello = { type: "companion.hello" };
  /** An agent up, its file followed. */
  const followedUp = async (d: Deck) => {
    const up = await d.agentUp();
    await until("its file is followed", () => followed(host(), up.paneId));
    return up;
  };
  /** A file of the stub's store, as the CLI keeps it: a line per record. */
  const storeFile = (d: Deck, name: string, ...records: Record<string, unknown>[]) => {
    mkdirSync(d.stub.storeDir, { recursive: true });
    const path = join(d.stub.storeDir, name);
    writeFileSync(path, records.map((record) => `${JSON.stringify(record)}\n`).join(""));
    return path;
  };
  /** The agent's report, through the bridge, of a store its conversation
   * `sessionId` names: the page links no store named by none. */
  const naming = (sessionId: string, store: string) => ({ type: "agent.report", payload: { sessionId, usedPct: 1, links: [store] } });
  /** An agent that has said nothing yet, its process running. */
  const silent = async (d: Deck) => {
    await d.projectUp();
    const paneId = await d.addAgent({ role: "lead" });
    await until("its process runs", () => d.slot(paneId) === "live");
    return paneId;
  };
  /** Suspend the agent, and wait until the page reads the suspend over — a
   * resume before then hears «busy» — its file let go of. */
  const suspended = async (d: Deck, project: { id: string }, paneId: string) => {
    const from = mark();
    expect(await d.runtime.orchestrator.suspend(project.id, paneId)).toEqual({ kind: "suspending" });
    await until("suspended, its slot empty", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none");
    expect(unwatches(host(), paneId, from)).toBeGreaterThan(0);
  };
  /** Its agent binds a conversation of its own, naming `path` its file. */
  const bind = (d: Deck, paneId: string, sessionId: string, path: string) => d.report(paneId, { type: "session.bound", payload: { sessionId, transcriptPath: path } });

  /** The terminal each of the app's events of the pane names, in order. */
  const terminalsOf = (event: string, paneId: string, only: (report: unknown) => boolean = () => true) =>
    host().tape
      .filter(({ way, line }) => way === "← host" && line.startsWith(`{"event":"${event}"`))
      .map(({ line }): unknown => field(JSON.parse(line), "payload"))
      .filter((report) => field(report, "paneId") === paneId && only(report))
      .map((report) => field(report, "terminalId"));
  /** A report of a record the tail read as it was written. */
  const readLive = (report: unknown) => field(field(report, "payload"), "catchUp") === false;

  describe("across a suspend", () => {
    it("lets go of a suspended pane's file, and follows it again on resume", async () => {
      const d = await open();
      const { project, paneId } = await followedUp(d);
      await suspended(d, project, paneId);
      const resumed = mark();
      await d.runtime.orchestrator.resume(project.id, paneId);
      await until("its file is followed again", () => tailsOf(host(), paneId, resumed).length > 0);
    });

    it("says a file it could not let go of, rather than leave the failure unhandled", async () => {
      const d = await open();
      const { project, paneId } = await followedUp(d);
      host().fail("usage_unwatch_session_file");
      expect(await d.runtime.orchestrator.suspend(project.id, paneId)).toEqual({ kind: "suspending" });
      await until("the page says it", () =>
        host().tape.some(({ way, line }) => way === "page log" && line.includes(`${paneId}: session file not let go`)));
    });

    it("follows a rising pane's file already, and believes what it reads once its process is up", async () => {
      const d = await open();
      const { project, paneId } = await followedUp(d);
      await suspended(d, project, paneId);
      // The resume's plan stands before its process opens.
      const rising = host().hold({ request: "pty_open" });
      const resumed = mark();
      const resuming = d.runtime.orchestrator.resume(project.id, paneId);
      await rising.caught;
      await until("followed while it rises", () => tailsOf(host(), paneId, resumed).length > 0);
      rising.release();
      await resuming;
      await d.upAndBound(paneId);
      await d.type(paneId, 'record {"type":"usage","usedPct":55}');
      await until("its record is read", () => d.runtime.paneUsage.getSnapshot().panes.get(paneId)?.context?.usedPct === 55);
    });
  });

  describe("across a restart", () => {
    it("follows the file again for the new launch after a restart, and believes it though the process names no file", async () => {
      const d = await open();
      const { project, paneId } = await followedUp(d);
      // A record read live names the terminal of the binding behind its tail.
      await d.type(paneId, 'record {"type":"usage","usedPct":44}');
      await until("its record is believed", () => d.runtime.paneUsage.getSnapshot().panes.get(paneId)?.context?.usedPct === 44);
      const [bound] = terminalsOf("deck://session/bound", paneId);
      expect(bound).toEqual(expect.any(Number));
      expect(terminalsOf("deck://agent/report", paneId, readLive)).toEqual([bound]);
      // The new process says nothing at start: no binding names its file —
      // as a CLI whose start hook was missed. It writes the same file.
      d.stub.unbound = true;
      await d.restartReady(paneId);
      const opening = host().hold({ request: "pty_open" });
      const restarted = mark();
      expect((await d.runtime.orchestrator.restart(project.id, paneId, "resume")).kind).toBe("accepted");
      await opening.caught;
      // Its new plan stands: the old launch's tail is let go of and the file
      // followed for this one, before the process even opens.
      await until("followed for the new launch", () => tailsOf(host(), paneId, restarted).length > 0);
      expect(unwatches(host(), paneId, restarted)).toBeGreaterThan(0);
      opening.release();
      await until("its new process runs", () => d.launches(paneId).length === 2 && d.slot(paneId) === "live");
      await d.type(paneId, 'record {"type":"usage","usedPct":66}');
      await until("its record is believed", () => d.runtime.paneUsage.getSnapshot().panes.get(paneId)?.context?.usedPct === 66);
      // Nobody vouched for this launch, so its records name no terminal.
      expect(terminalsOf("deck://agent/report", paneId, readLive)).toEqual([bound, undefined]);
    });
  });

  describe("letting an arming go", () => {
    it("sends no watch for an arming let go of while the ledger answered, and does not wait for the answer to let it go", async () => {
      const d = await open();
      const { paneId } = await followedUp(d);
      const asking = host().hold({ reply: "usage_since" });
      const moved = mark();
      // The person cleared the conversation: its file is armed afresh, and
      // the ledger is asked from when its calls are not booked yet.
      const file = storeFile(d, "s-next.jsonl", { type: "usage" });
      expect(await d.report(paneId, { type: "session.bound", payload: { sessionId: "s-next", source: "clear", transcriptPath: file } })).toBe(204);
      await asking.caught;
      // The pane goes before the ledger answers. The first arming was let go
      // of as the second armed, and the second as the pane went — at once:
      // an arming that never sent its watch holds the pane's turn no longer.
      await d.closeAgent(paneId);
      await until("the second is let go of", () => unwatches(host(), paneId, moved) === 2);
      asking.release();
      await roundTrip();
      expect(tailsOf(host(), paneId, moved)).toEqual([]);
    });
  });

  describe("against its plugin's own search", () => {
    it("leaves a binding's follow alone when a search racing it finds nothing", async () => {
      const { paneId } = await quitAfter(host(), (d) => d.agentUp(), (onDisk, up) => onDisk.includes(up.session));
      let finish = () => {};
      // The deck it boots from asks the plugin to find the conversation it
      // holds; the search is still out when the resumed process binds.
      deck = await startDeck(host(), { lookupMisses: true, lookupHeld: new Promise<void>((resolve) => (finish = resolve)) });
      const d = deck;
      await d.resumeParked(paneId);
      await until("its plugin searches", () => d.stub.lookups > 0);
      // Answered too: a let-go would wait its turn behind the follow.
      await until("the binding's file is followed", () => followed(host(), paneId, host().launchedAt()));
      const answered = mark();
      finish();
      await until("the search found nothing", () => foundNothing(host(), paneId, answered) > 0);
      await roundTrip();
      expect(unwatches(host(), paneId, answered)).toBe(0);
    });
  });

  describe("against a secret that changes during a search", () => {
    it("follows a file a search found under the secret that stands when it answers", async () => {
      const { paneId } = await quitAfter(host(), (d) => d.agentUp(), (onDisk, up) => onDisk.includes(up.session));
      let finish = () => {};
      // Its resumed process says nothing: only the search can follow it.
      // The search is out while the pane is restarted under a new plan.
      deck = await startDeck(host(), { unbound: true, lookupHeld: new Promise<void>((resolve) => (finish = resolve)) });
      const d = deck;
      await d.resumeParked(paneId);
      await until("its plugin searches", () => d.stub.lookups > 0);
      await until("its process runs", () => d.slot(paneId) === "live");
      await d.restartReady(paneId);
      expect((await d.runtime.orchestrator.restart(d.project().id, paneId, "resume")).kind).toBe("accepted");
      // This launch's second process: the explicit resume, then the restart.
      const opened = () => callsOf(host(), "pty_open", host().launchedAt()).filter((args) => JSON.stringify(field(args, "owner")).includes(`"${paneId}"`)).length;
      await until("its new process runs", () => opened() === 2 && d.slot(paneId) === "live");
      finish();
      await until("the found file is followed", () => tailsOf(host(), paneId, host().launchedAt()).length > 0);
      await d.type(paneId, 'record {"type":"usage","usedPct":44}');
      await until("its record is believed", () => d.runtime.paneUsage.getSnapshot().panes.get(paneId)?.context?.usedPct === 44);
    });
  });

  describe("with a companion in the pane's process", () => {
    it("narrows a followed file to its numbers once the pinned process says hello, reading nothing again", async () => {
      const d = await open();
      const { paneId, session } = await followedUp(d);
      expect(lanesOf(tailsOf(host(), paneId)[0])).toEqual(["usage", "status"]);
      const said = mark();
      expect(await d.report(paneId, hello)).toBe(204);
      await until("it is narrowed", () => narrowings(host(), paneId, said).length > 0);
      expect(narrowings(host(), paneId, said)).toEqual([[expect.objectContaining({ lane: "usage" })]]);
      expect(tailsOf(host(), paneId, said)).toEqual([]);
      expect(unwatches(host(), paneId, said)).toBe(0);
      // The same hello again changes nothing. A narrowing would wait its
      // turn behind the first one's answer, and a store named after it
      // behind both: once that one is linked, none is still to come.
      expect(await d.report(paneId, hello)).toBe(204);
      const two = storeFile(d, "t-2.jsonl");
      expect(await d.report(paneId, naming(session, "t-2"))).toBe(204);
      await until("the store named after it is linked", () => linked(host(), paneId).length > 0);
      expect(linked(host(), paneId)).toEqual([two]);
      expect(narrowings(host(), paneId, said)).toHaveLength(1);
    });

    it("narrows a follow still reading the file once it lands, following nothing again", async () => {
      const d = await open();
      const landing = host().hold({ reply: "usage_watch_session_file" });
      const { paneId } = await d.agentUp();
      await landing.caught;
      const said = mark();
      expect(await d.report(paneId, hello)).toBe(204);
      await roundTrip();
      expect(narrowings(host(), paneId, said)).toEqual([]);
      landing.release();
      await until("it is narrowed", () => narrowings(host(), paneId, said).length > 0);
      expect(tailsOf(host(), paneId)).toHaveLength(1);
      expect(unwatches(host(), paneId, said)).toBe(0);
    });

    it("follows the file afresh when the app cannot narrow it where it stands", async () => {
      // Its turns' records carry its calls: narrowing would change what is
      // booked, which the native side refuses to do in place.
      const d = await open({ statusWatchesCalls: true });
      const { paneId } = await followedUp(d);
      const said = mark();
      expect(await d.report(paneId, hello)).toBe(204);
      await until("it is followed afresh", () => tailsOf(host(), paneId, said).length > 0);
      expect(unwatches(host(), paneId, said)).toBeGreaterThan(0);
      expect(lanesOf(tailsOf(host(), paneId, said)[0])).toEqual(["usage"]);
    });

    it("follows only the numbers from the start for a process that said hello before its binding", async () => {
      const d = await open({ unbound: true });
      const paneId = await silent(d);
      expect(await d.report(paneId, hello)).toBe(204);
      expect(await bind(d, paneId, "s-own", storeFile(d, "s-own.jsonl"))).toBe(204);
      await until("its file is followed", () => followed(host(), paneId));
      expect(tailsOf(host(), paneId).map(lanesOf)).toEqual([["usage"]]);
    });

    it("reads everything for a hello from another process than the one the pane is pinned to", async () => {
      const d = await open();
      const { paneId } = await followedUp(d);
      const said = mark();
      expect(await d.report(paneId, hello, "child")).toBe(204);
      await until("the hello is refused", () => pageLogged(host(), `companion hello for ${paneId} from stub — ignored`, said).length === 1);
      await roundTrip();
      expect(narrowings(host(), paneId, said)).toEqual([]);
      // Followed anew, the file would first be let go of, at once.
      expect(unwatches(host(), paneId, said)).toBe(0);
      expect(tailsOf(host(), paneId, said)).toEqual([]);
    });

    it("reads everything again once the conversation moves into a process that never said hello", async () => {
      const d = await open();
      const { paneId } = await followedUp(d);
      expect(await d.report(paneId, hello)).toBe(204);
      await until("it is narrowed", () => narrowings(host(), paneId).length > 0);
      // Its agent re-hosts the conversation in a process it started: the
      // pane is pinned to that one now, which said nothing.
      const moved = mark();
      const file = storeFile(d, "s-moved.jsonl");
      expect(await d.report(paneId, { type: "session.bound", payload: { sessionId: "s-moved", source: "fork", transcriptPath: file } }, "child")).toBe(204);
      await until("the moved conversation's file is followed", () => tailsOf(host(), paneId, moved).some((tail) => field(tail, "path") === file));
      expect(lanesOf(tailsOf(host(), paneId, moved).find((tail) => field(tail, "path") === file))).toEqual(["usage", "status"]);
    });

    it("reads everything for a hello in an agent whose plugin declares no cover", async () => {
      const d = await open({ covers: false });
      const { paneId } = await followedUp(d);
      const said = mark();
      expect(await d.report(paneId, hello)).toBe(204);
      await roundTrip();
      expect(narrowings(host(), paneId, said)).toEqual([]);
      // Followed anew, the file would first be let go of, at once.
      expect(unwatches(host(), paneId, said)).toBe(0);
      expect(tailsOf(host(), paneId, said)).toEqual([]);
      expect(lanesOf(tailsOf(host(), paneId)[0])).toEqual(["usage", "status"]);
    });

    it("reads the file for its turns again after a restart, its new process having said no hello", async () => {
      const d = await open();
      const { project, paneId } = await followedUp(d);
      expect(await d.report(paneId, hello)).toBe(204);
      await until("it is narrowed", () => narrowings(host(), paneId).length > 0);
      // The companion left with its process; the new one has said nothing.
      await d.restartReady(paneId);
      const rising = host().hold({ request: "pty_open" });
      const restarted = mark();
      expect((await d.runtime.orchestrator.restart(project.id, paneId, "resume")).kind).toBe("accepted");
      await rising.caught;
      await until("the file is followed again", () => tailsOf(host(), paneId, restarted).length > 0);
      const again = tailsOf(host(), paneId, restarted)[0];
      expect(lanesOf(again)).toEqual(["usage", "status"]);
      rising.release();
    });
  });

  describe("from where the ledger left off", () => {
    /** The app's answer to the page's first `cmd` from `from` on. */
    const answerTo = (cmd: string, from: number): unknown => {
      const asked = host()
        .tape.slice(from)
        .find(({ way, line }) => way === "page →" && line.includes(`"cmd":"${cmd}"`));
      const id = asked ? field(JSON.parse(asked.line), "id") : undefined;
      const reply = host().tape.find(({ way, line }) => way === "← host" && line.startsWith(`{"id":${String(id)},`));
      return reply ? field(JSON.parse(reply.line), "ok") : undefined;
    };

    it("reads the file again only from where the ledger has not booked its conversation", async () => {
      const d = await open();
      const from = mark();
      const { paneId, session } = await followedUp(d);
      const since = answerTo("usage_since", from);
      expect(typeof since).toBe("number");
      expect(tailsOf(host(), paneId)[0]).toMatchObject({ session, since });
    });

    it("reads the whole file when the ledger cannot say: it books each call once anyway", async () => {
      const d = await open();
      host().fail("usage_since");
      const { paneId } = await followedUp(d);
      expect(tailsOf(host(), paneId)).toEqual([expect.objectContaining({ since: null })]);
    });
  });

  describe("into the stores its records name", () => {
    it("links each named store once, where its plugin finds it", async () => {
      const d = await open();
      const { paneId } = await followedUp(d);
      const [two, three] = [storeFile(d, "t-2.jsonl"), storeFile(d, "t-3.jsonl")];
      await d.type(paneId, 'record {"type":"usage","links":["t-2","t-3"]}');
      await until("both are linked", () => linked(host(), paneId).length === 2);
      // Named again: nothing more. The control is a store named for the
      // first time after it: once that one is linked, the record before it
      // has been handled whole.
      const lookups = d.stub.lookups;
      const four = storeFile(d, "t-4.jsonl");
      await d.type(paneId, 'record {"type":"usage","links":["t-2"],"usedPct":77}');
      await d.type(paneId, 'record {"type":"usage","links":["t-4"]}');
      await until("the store named after it is linked", () => linked(host(), paneId).length === 3);
      expect(linked(host(), paneId)).toEqual([two, three, four]);
      expect(d.stub.lookups).toBe(lookups + 1);
    });

    it("links a store named while the follow still reads the file once it is there", async () => {
      const d = await open({ unbound: true });
      const paneId = await silent(d);
      const two = storeFile(d, "t-2.jsonl");
      const own = storeFile(d, "s-own.jsonl", { type: "usage", links: ["t-2"] });
      const landing = host().hold({ reply: "usage_watch_session_file" });
      expect(await bind(d, paneId, "s-own", own)).toBe(204);
      await landing.caught;
      await until("the page is told of the store it names", () => host().tape.some(({ way, line }) => way === "← host" && line.includes('"links":["t-2"]')));
      await roundTrip();
      expect(linked(host(), paneId)).toEqual([]);
      landing.release();
      await until("it is linked", () => linked(host(), paneId).length > 0);
      expect(linked(host(), paneId)).toEqual([two]);
    });

    it("tries a named store again when its plugin could not find it", async () => {
      const d = await open();
      const { paneId } = await followedUp(d);
      // Its file is followed: the plugin is asked to find it no more, and
      // what it looks for next is a store the file names.
      const lookups = d.stub.lookups;
      await d.type(paneId, 'record {"type":"usage","links":["t-9"]}');
      await until("its plugin looked for it", () => d.stub.lookups > lookups);
      await roundTrip();
      expect(linked(host(), paneId)).toEqual([]);
      const nine = storeFile(d, "t-9.jsonl");
      await d.type(paneId, 'record {"type":"usage","links":["t-9"]}');
      await until("it is linked", () => linked(host(), paneId).length > 0);
      expect(linked(host(), paneId)).toEqual([nine]);
    });

    it("links nothing a report names for a pane whose file it does not follow", async () => {
      // Its plugin declares a tail; this pane named no file, and its search
      // finds none.
      const d = await open({ keepsStore: false, lookupMisses: true });
      const { paneId, session } = await d.agentUp();
      await until("its plugin searched, and found nothing", () => searchedInVain(host(), d, paneId));
      // A follow asks this at once, and is sent only on the answer.
      expect(callsOf(host(), "usage_since")).toEqual([]);
      expect(tailsOf(host(), paneId)).toEqual([]);
      const lookups = d.stub.lookups;
      storeFile(d, "t-2.jsonl");
      expect(await d.report(paneId, naming(session, "t-2"))).toBe(204);
      await roundTrip();
      expect(d.stub.lookups).toBe(lookups);
      expect(callsOf(host(), "usage_link_session_file")).toEqual([]);
    });
  });
});
