// @vitest-environment happy-dom
import { mkdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { useHost } from "../testing/host/host";
import { startDeck, type Deck } from "../testing/host/deck";

/**
 * The page's runtime and the lifecycle machine, over the real channel: the
 * order they meet in at boot, how a command of the machine is carried into
 * the deck and answered, and what the page asks rather than writes.
 */
describe("the runtime and the lifecycle machine, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async () => (deck = await startDeck(host()));
  /** The tape lines of the current launch the page sent with `cmd`. */
  const sent = (cmd: string) => host().tape.slice(host().launchedAt()).filter(({ way, line }) => way === "page →" && line.includes(`"cmd":"${cmd}"`));
  const argsOf = (line: string): unknown => Reflect.get(JSON.parse(line), "args");
  /** The page's answers to the machine's command `id`. */
  const answersTo = (id: string) =>
    sent("lifecycle_applied").filter(({ line }) => {
      const args = argsOf(line);
      return typeof args === "object" && args !== null && JSON.stringify(Reflect.get(args, "id")) === id;
    });

  it("subscribes before the handshake, and hands the machine the deck as it loaded", async () => {
    let d = await open();
    const { paneId, session } = await d.agentUp();
    await host().until("on disk", () => readFileSync(join(host().home, "deck.json"), "utf8").includes(session));
    d.dispose();
    await host().relaunch("quit");
    d = await open();
    const order = host().tape.slice(host().launchedAt()).map(({ line }) => line);
    const subscribed = order.findIndex((line) => line.includes('"cmd":"lifecycle_subscribe"'));
    const shaken = order.findIndex((line) => line.includes('"cmd":"lifecycle_boot_handshake"'));
    expect(subscribed).toBeGreaterThanOrEqual(0);
    expect(subscribed).toBeLessThan(shaken);
    const [handshake] = sent("lifecycle_boot_handshake");
    expect(argsOf(handshake.line)).toMatchObject({ load: "loaded" });
    expect(handshake.line).toContain(paneId);
    // Let the boot it set off finish before the app goes.
    await host().until("its agent is back", () => d.slot(paneId) === "live", 15_000);
  });

  it("carries a deck command into the deck once, answers it once, and says the revision it saved", async () => {
    const d = await open();
    const { paneId } = await d.agentUp();
    await d.closeAgent(paneId);
    await host().until("the close is settled", () => d.settled());
    // Every snapshot carries the command until it settles: it is applied
    // and answered once all the same.
    const heard = host().tape.filter(({ way, line }) => way === "← host" && line.includes('"kind":"removePane"')).length;
    expect(heard).toBeGreaterThan(1);
    expect(answersTo(commandId(host(), "removePane"))).toHaveLength(1);
    await host().until("the deck's revision is said saved", () => {
      const said = sent("lifecycle_deck_saved");
      const last = said[said.length - 1];
      return last !== undefined && JSON.stringify(argsOf(last.line)) === JSON.stringify({ revision: d.runtime.deckStore.revision() });
    });
  });

  it("ends an agent's launch plan when the machine retires it, and answers the retire", async () => {
    const d = await open();
    const { ws, paneId } = await d.agentUp();
    expect(d.runtime.orchestrator.getView().specs[paneId]).toBeDefined();
    await d.runtime.orchestrator.suspend(ws.id, paneId);
    await host().until("suspended", () => d.phase(paneId) === "suspended" && d.settled());
    expect(d.runtime.orchestrator.getView().specs[paneId]).toBeUndefined();
    expect(answersTo(commandId(host(), "retire"))).toHaveLength(1);
  });

  describe("letting a pane's terminal go, at the machine's word", () => {
    /** What the core answers a release of a session opened in `mode`: only
     * a Pane session has a terminal. */
    const releasedFor = (mode: unknown) => (mode === "pane" ? "freed" : "nothing");

    it("releases a restarted pane's terminal once its process has stopped, before the next one opens", async () => {
      const d = await open();
      const { ws, paneId } = await d.agentUp();
      expect((await d.runtime.orchestrator.restart(ws.id, paneId, "fresh")).kind).toBe("accepted");
      await host().until("restarted", () => opens(host(), paneId).length === 2 && d.slot(paneId) === "live", 15_000);
      const [old, next] = opens(host(), paneId);
      await host().until("its terminal is released", () => released(host(), old.session)?.answer !== undefined);
      const release = released(host(), old.session);
      expect(release?.answer).toBe(releasedFor(old.mode));
      expect(exitOn(host(), old.channel)).toBeLessThan(release?.at ?? -1);
      expect(release?.at).toBeLessThan(next.at);
    });

    it("releases a suspended pane's terminal once its process has stopped, and its resume opens a new one", async () => {
      const d = await open();
      const { ws, paneId } = await d.agentUp();
      expect(await d.runtime.orchestrator.suspend(ws.id, paneId)).toEqual({ kind: "suspending" });
      await host().until("suspended", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none", 15_000);
      const [old] = opens(host(), paneId);
      await host().until("its terminal is released", () => released(host(), old.session)?.answer !== undefined);
      expect(released(host(), old.session)?.answer).toBe(releasedFor(old.mode));
      expect(exitOn(host(), old.channel)).toBeLessThan(released(host(), old.session)?.at ?? -1);
      expect(await d.runtime.orchestrator.resume(ws.id, paneId)).toMatchObject({ kind: "resuming" });
      await host().until("resumed", () => opens(host(), paneId).length === 2 && d.slot(paneId) === "live", 15_000);
      expect(released(host(), old.session)?.at).toBeLessThan(opens(host(), paneId)[1].at);
    });

    it("keeps the terminal of a pane whose program exited until the pane closes", async () => {
      const d = await open();
      const { paneId } = await d.agentUp();
      const [old] = opens(host(), paneId);
      await d.type(paneId, "exit 0");
      await host().until("its agent ended", () => d.slot(paneId) === "exited" && exitOn(host(), old.channel) >= 0);
      await new Promise((resolve) => setTimeout(resolve, 500));
      expect(released(host(), old.session)).toBeNull();
      await d.closeAgent(paneId);
      await host().until("its terminal is released", () => released(host(), old.session)?.answer !== undefined);
      expect(released(host(), old.session)?.answer).toBe(releasedFor(old.mode));
    });

    it("releases the terminal of a fork's agent that never took up the conversation, once the fork is taken back", async () => {
      const d = await open();
      const { ws, paneId, session } = await d.agentUp();
      d.stub.rejectForks = true;
      const forked = await d.runtime.orchestrator.forkSession(ws.id, { agent: "stub", sessionId: session, cwd: host().work }, { role: "impl-1", team: d.pane(paneId).team.teamId, asker: "agent" });
      if (forked.kind !== "accepted") throw new Error(`no fork: ${JSON.stringify(forked)}`);
      const fork = forked.minted.panes[0];
      if (!fork) throw new Error("the fork minted no pane");
      // Its agent was opened, and the fork is over: its pane leaves the
      // machine's world only once the page has answered the release.
      await host().until("the fork is taken back", () => opens(host(), fork).length === 1 && d.phase(fork) === null && d.settled(), 15_000);
      const [old] = opens(host(), fork);
      expect(d.slot(fork)).toBe("none");
      expect(released(host(), old.session)?.answer).toBe(releasedFor(old.mode));
      expect(exitOn(host(), old.channel)).toBeGreaterThanOrEqual(0);
      expect(exitOn(host(), old.channel)).toBeLessThan(released(host(), old.session)?.at ?? -1);
    });
  });

  it("asks the machine to move a member whose folder is gone onto the root's team, writing nothing itself", async () => {
    let d = await open();
    const { ws } = await d.agentUp();
    const root = d.workspace().teams?.[0]?.id;
    const folder = join(host().work, "service");
    mkdirSync(folder);
    const paneId = await d.addAgent({ role: "lead", site: { kind: "existing", cwd: folder } });
    const session = await d.upAndBound(paneId);
    await host().until("on disk", () => readFileSync(join(host().home, "deck.json"), "utf8").includes(session));
    d.dispose();
    rmSync(folder, { recursive: true, force: true });
    await host().relaunch("quit");
    d = deck = await startDeck(host());
    await host().until("its folder is gone, on its card", () => d.runtime.orchestrator.getView().blocked[paneId] === folder, 15_000);
    const own = d.pane(paneId).team.teamId;
    const before = d.runtime.deckStore.getSnapshot().workspaces;
    void d.runtime.orchestrator.startFresh(ws.id, paneId, "reviewer");
    // Nothing of the page's own: the deck moves by the machine's commands.
    expect(d.runtime.deckStore.getSnapshot().workspaces).toBe(before);
    await host().until("asked of the machine", () => d.intents().some((intent) => intent.kind === "relocate"));
    expect(d.intents().find((intent) => intent.kind === "relocate")).toMatchObject({ workspace: ws.id, pane: paneId, root });
    await host().until("on the root's team, and up there", () => d.pane(paneId).team.teamId === root && d.slot(paneId) === "live", 15_000);
    const launches = d.launches(paneId);
    // A new conversation, in the workspace's folder; its card says nothing
    // of the folder any more. The team whose folder went keeps its card.
    expect(launches[launches.length - 1]?.cwd).toBe(host().work);
    expect(launches[launches.length - 1]?.args).not.toContain("--resume");
    expect(d.pane(paneId).session?.id).not.toBe(session);
    expect(d.runtime.orchestrator.getView().blocked[paneId]).toBeUndefined();
    expect(d.workspace().teams?.map((team) => team.id)).toContain(own);
  });
});

type Tape = ReturnType<ReturnType<typeof useHost>>;

/** The tape of the app's current launch, each line with its place. */
function launched(host: Tape) {
  return host.tape.map((entry, at) => ({ ...entry, at })).slice(host.launchedAt());
}

/** The host's answer to the page's call `id`, if it has answered. */
function answer(host: Tape, id: unknown): { at: number; ok: unknown } | null {
  const said = launched(host).find(({ way, line }) => way === "← host" && line.startsWith(`{"id":${String(id)},`));
  if (!said) return null;
  const reply: unknown = JSON.parse(said.line);
  return { at: said.at, ok: typeof reply === "object" && reply !== null ? Reflect.get(reply, "ok") : undefined };
}

/** Each process the page opened for `paneId`, in order: where its open went
 * out, the session the host answered, the channel its events come on and
 * the mode it asked for. */
function opens(host: Tape, paneId: string): { at: number; session: unknown; channel: string; mode: unknown }[] {
  return launched(host).flatMap(({ way, line, at }) => {
    if (way !== "page →" || !line.includes('"cmd":"pty_open"')) return [];
    const call: unknown = JSON.parse(line);
    if (typeof call !== "object" || call === null) return [];
    const args: unknown = Reflect.get(call, "args");
    if (typeof args !== "object" || args === null) return [];
    const owner: unknown = Reflect.get(args, "owner");
    if (typeof owner !== "object" || owner === null || Reflect.get(owner, "pane") !== paneId) return [];
    const opened = answer(host, Reflect.get(call, "id"));
    if (opened === null) return [];
    const spec: unknown = Reflect.get(args, "spec");
    const mode = typeof spec === "object" && spec !== null ? Reflect.get(spec, "mode") : undefined;
    return [{ at, session: opened.ok, channel: String(Reflect.get(args, "onEvent")).replace("__CHANNEL__:", ""), mode }];
  });
}

/** Where on the tape `channel` told the page its process exited; -1 before. */
function exitOn(host: Tape, channel: string): number {
  return launched(host).find(({ way, line }) => way === "← host" && line.startsWith(`{"channel":${channel},`) && line.includes('"type":"exit"'))?.at ?? -1;
}

/** Where on the tape the page released `session`, and the core's answer —
 * undefined while it has not answered; null if the page never asked. */
function released(host: Tape, session: unknown): { at: number; answer: unknown } | null {
  const asked = launched(host).find(({ way, line }) => way === "page →" && line.includes('"cmd":"pty_release"') && line.includes(`"args":{"session":${JSON.stringify(session)}}`));
  if (!asked) return null;
  const call: unknown = JSON.parse(asked.line);
  const id = typeof call === "object" && call !== null ? Reflect.get(call, "id") : null;
  return { at: asked.at, answer: answer(host, id)?.ok };
}

/** The id of the first machine command of `kind` the page heard. */
function commandId(host: ReturnType<ReturnType<typeof useHost>>, kind: string): string {
  for (const { way, line } of host.tape) {
    if (way !== "← host" || !line.includes(`"kind":"${kind}"`)) continue;
    const commands: unknown = Reflect.get(Reflect.get(Reflect.get(Reflect.get(JSON.parse(line), "message"), "versioned"), "snapshot"), "commands");
    if (!Array.isArray(commands)) continue;
    const due: unknown = commands.find((entry: unknown) => typeof entry === "object" && entry !== null && JSON.stringify(Reflect.get(entry, "cmd")).includes(`"kind":"${kind}"`));
    if (typeof due === "object" && due !== null) return JSON.stringify(Reflect.get(due, "id"));
  }
  throw new Error(`no ${kind} command was heard`);
}
