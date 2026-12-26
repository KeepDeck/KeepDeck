// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { answersTo, callsOf, commandsHeard, roundTrip, useHost } from "../../testing/host/host";
import { quitAfter, startDeck, type Deck } from "../../testing/host/deck";
import type { StubAgentControl } from "../../testing/host/stubPlugin";
import { paneBody } from "../../domain/deck/paneBody";

/**
 * A boot resume its agent rejected — its process exited at once, having
 * reported nothing — end to end on the app itself. The page reports the
 * end to the machine, which has the agent's registry of live sessions asked
 * what became of the conversation, and acts on its answer: the conversation
 * run elsewhere, a registry that cannot say, one that says it is free, or
 * none to ask.
 */
describe("a rejected boot resume, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** An agent up and its conversation on disk, then the app quit and
   * launched again: what boots it. */
  const bound = () =>
    quitAfter(
      host(),
      async (d) => {
        const { paneId, session } = await d.agentUp();
        return { paneId, session, launched: d.launches(paneId).length };
      },
      (onDisk, { session }) => onDisk.includes(session),
    );

  /** The page of the launch after, its stub told `told` before it plans. */
  async function relaunched(told: Partial<StubAgentControl>): Promise<Deck> {
    deck = await startDeck(host(), told);
    return deck;
  }

  const lastArgs = (d: Deck, paneId: string) => {
    const launches = d.launches(paneId);
    return launches[launches.length - 1]?.args ?? [];
  };
  const view = (d: Deck) => d.runtime.orchestrator.getView();
  /** The `launch`-th process of the pane exited, having reported nothing —
   * heard as the window's terminal hears an agent exit (App's
   * onAgentExited): its end is reported to the machine, which takes it up. */
  async function rejected(d: Deck, paneId: string, launch: number): Promise<void> {
    await host().until(`launch ${launch} rejected`, () => d.launches(paneId).length === launch && d.slot(paneId) === "exited", 15_000);
    expect(await d.runtime.orchestrator.exitObserved(d.workspace().id, paneId, 1)).toBe(true);
  }

  it("keeps the conversation and offers the choice when it runs in another process", async () => {
    const { paneId, session, launched } = await bound();
    const d = await relaunched({ rejectResumes: 1 });
    await d.runOutside(session);
    await rejected(d, paneId, launched + 1);
    await host().until("its card offers the choice", () => view(d).occupied[paneId]?.registry === "live");
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(d.launches(paneId)).toHaveLength(launched + 1);
    expect(d.slot(paneId)).toBe("exited");
  });

  it("lets the choice go on Leave it, for the attempt its card showed: the conversation kept, nothing started", async () => {
    const { paneId, session, launched } = await bound();
    const d = await relaunched({ rejectResumes: 1 });
    await d.runOutside(session);
    await rejected(d, paneId, launched + 1);
    await host().until("its card offers the choice", () => view(d).occupied[paneId]?.registry === "live");
    const mark = host().tape.length;
    const shown = view(d).occupied[paneId].run;
    d.runtime.orchestrator.dismissOccupied(paneId, shown);
    await host().until("its card offers it no more", () => view(d).occupied[paneId] === undefined && d.settled());
    expect(callsOf(host(), "lifecycle_intent", mark)).toContainEqual({ intent: expect.objectContaining({ kind: "dismissOccupied", pane: paneId, run: shown }) });
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(d.launches(paneId)).toHaveLength(launched + 1);
    expect(d.slot(paneId)).toBe("exited");
  });

  it("keeps the conversation just the same when the registry cannot say", async () => {
    const { paneId, session, launched } = await bound();
    const d = await relaunched({ rejectResumes: 1, liveRegistry: "fails" });
    await rejected(d, paneId, launched + 1);
    await host().until("its card offers the choice", () => view(d).occupied[paneId]?.registry === "unknown");
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(d.launches(paneId)).toHaveLength(launched + 1);
  });

  it("retries the resume once, quietly and in place, when the registry says the conversation is free", async () => {
    const { paneId, session, launched } = await bound();
    const d = await relaunched({ rejectResumes: 1 });
    const epoch = view(d).epochs[paneId] ?? 0;
    await rejected(d, paneId, launched + 1);
    await host().until("resumed again, and up", () => d.launches(paneId).length === launched + 2 && d.slot(paneId) === "live", 15_000);
    expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
    expect(view(d).specs[paneId]).toMatchObject({ resumeRetry: true });
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(view(d).epochs[paneId] ?? 0).toBeGreaterThan(epoch);
  });

  it("starts fresh when the quiet retry is rejected too", async () => {
    const { paneId, session, launched } = await bound();
    const d = await relaunched({ rejectResumes: 2 });
    await rejected(d, paneId, launched + 1);
    await rejected(d, paneId, launched + 2);
    await host().until("a fresh start, up", () => d.launches(paneId).length === launched + 3 && d.slot(paneId) === "live", 15_000);
    expect(lastArgs(d, paneId)).not.toContain("--resume");
    await host().until("a new conversation bound", () => d.pane(paneId).session !== undefined && d.pane(paneId).session?.id !== session);
  });

  it("retries the resume once, quietly, when there is no registry to ask — the conversation is kept", async () => {
    // No registry is no claim either way: one transient refusal must not
    // cost the conversation.
    const { paneId, session, launched } = await bound();
    const d = await relaunched({ rejectResumes: 1, liveRegistry: "none" });
    await rejected(d, paneId, launched + 1);
    await host().until("resumed again, and up", () => d.launches(paneId).length === launched + 2 && d.slot(paneId) === "live", 15_000);
    expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
    expect(d.pane(paneId).session?.id).toBe(session);
  });

  it("starts fresh with no registry to ask only once the quiet retry is rejected too", async () => {
    const { paneId, session, launched } = await bound();
    const d = await relaunched({ rejectResumes: 2, liveRegistry: "none" });
    await rejected(d, paneId, launched + 1);
    await rejected(d, paneId, launched + 2);
    await host().until("a fresh start, up", () => d.launches(paneId).length === launched + 3 && d.slot(paneId) === "live", 15_000);
    expect(lastArgs(d, paneId)).not.toContain("--resume");
    await host().until("a new conversation bound", () => d.pane(paneId).session !== undefined && d.pane(paneId).session?.id !== session);
  });

  it("keeps its promise off screen: the agent comes back though its workspace is no longer the one open", async () => {
    deck = await startDeck(host());
    const { paneId, session } = await deck.agentUp();
    const made = await deck.runtime.orchestrator.createWorkspace({ name: "two", cwd: host().trees, worktreeBaseDir: null });
    if (made.kind !== "accepted" || !made.minted.workspace) throw new Error(`no second workspace: ${JSON.stringify(made)}`);
    const other = made.minted.workspace;
    // The first one is the one open when the app quits — chosen once the
    // second one has landed, which opens it.
    await host().until("the second workspace is on the deck", () => deck?.runtime.deckStore.getSnapshot().workspaces.length === 2 && deck.settled());
    deck.runtime.deckStore.dispatch({ type: "selectWorkspace", id: deck.workspace().id });
    await host().until("on disk, the first open", () => {
      const saved = readFileSync(join(host().home, "deck.json"), "utf8");
      return saved.includes(session) && saved.includes(`"activeId":"${deck?.workspace().id}"`);
    });
    const launched = deck.launches(paneId).length;
    deck.dispose();
    deck = null;
    await host().relaunch("quit");

    const starting = host().hold({ request: "pty_open" });
    const d = (deck = await startDeck(host(), { rejectResumes: 1 }));
    await starting.caught;
    // The person turns to the other workspace while the resume starts.
    d.runtime.deckStore.dispatch({ type: "selectWorkspace", id: other });
    starting.release();
    await host().until("rejected", () => d.launches(paneId).length === launched + 1 && d.slot(paneId) === "exited", 15_000);
    expect(await d.runtime.orchestrator.exitObserved(d.workspace().id, paneId, 1)).toBe(true);
    await host().until("back though off screen", () => d.launches(paneId).length === launched + 2 && d.slot(paneId) === "live", 15_000);
    expect(d.runtime.deckStore.getSnapshot().activeId).toBe(other);
  });

  describe("what counts as the resume having started", () => {
    /** Relaunched with an agent that reports nothing at start, its resume
     * up: what it reports is the test's to cue. */
    async function resumedQuiet(told: Partial<StubAgentControl> = {}) {
      const { paneId, session, launched } = await bound();
      const d = await relaunched({ unbound: true, ...told });
      await host().until("resumed, and up", () => d.launches(paneId).length === launched + 1 && d.slot(paneId) === "live", 15_000);
      return { d, paneId, session, launched };
    }

    it("is not another agent's binding: a resume that only heard one died without a word of its own", async () => {
      const { d, paneId, session, launched } = await resumedQuiet({ liveRegistry: "none" });
      // Another CLI run inside the pane reports its own conversation, which
      // the deck refuses; then the resumed agent ends.
      expect(await d.report(paneId, { type: "session.bound", payload: { sessionId: "k-1", agent: "kimi" } }, "child")).toBe(204);
      await d.type(paneId, "exit 1");
      await rejected(d, paneId, launched + 1);
      await host().until("resumed again, up", () => d.launches(paneId).length === launched + 2 && d.slot(paneId) === "live", 15_000);
      expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
    });

    it("is its own conversation bound: a resume that reported, then ended, is not taken over as rejected", async () => {
      const { d, paneId, session, launched } = await resumedQuiet();
      expect(await d.report(paneId, { type: "session.bound", payload: { sessionId: session } })).toBe(204);
      await d.type(paneId, "exit 1");
      await host().until("it ended", () => d.slot(paneId) === "exited");
      expect(await d.runtime.orchestrator.exitObserved(d.workspace().id, paneId, 1)).toBe(false);
      expect(d.launches(paneId)).toHaveLength(launched + 1);
    });
  });
});

/**
 * A resume the person asked for — its pane's Resume, a team's — that its
 * agent rejected the same way: one quiet retry on its own conversation, and
 * if that is rejected too, the pane stays down and its exit is said, never
 * turned into another conversation.
 */
describe("a rejected resume the person asked for, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const lastArgs = (d: Deck, paneId: string) => {
    const launches = d.launches(paneId);
    return launches[launches.length - 1]?.args ?? [];
  };

  /** An agent up, then suspended, then asked back with its agent told
   * `told` first — how many resumes it refuses, whether it reports. */
  async function askedBack(told: Partial<StubAgentControl>) {
    const d = (deck = await startDeck(host()));
    const { ws, paneId, session } = await d.agentUp();
    const suspend = async () => {
      expect(await d.runtime.orchestrator.suspend(ws.id, paneId)).toEqual({ kind: "suspending" });
      await host().until("suspended", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none", 15_000);
    };
    await suspend();
    const launched = d.launches(paneId).length;
    Object.assign(d.stub, told);
    expect(await d.runtime.orchestrator.resume(ws.id, paneId)).toMatchObject({ kind: "resuming" });
    return { d, paneId, session, launched, suspend };
  }

  /** The `launch`-th process of the pane exited, having reported nothing —
   * with `code`, none for a signal — whether the machine takes its end up
   * when the window's terminal hears it. */
  async function exitedSilently(d: Deck, paneId: string, launch: number, code: number | null = 1): Promise<boolean> {
    await host().until(`launch ${launch} rejected`, () => d.launches(paneId).length === launch && d.slot(paneId) === "exited", 15_000);
    return d.runtime.orchestrator.exitObserved(d.workspace().id, paneId, code);
  }

  it("is retried once, quietly, on its own conversation", async () => {
    const { d, paneId, session, launched } = await askedBack({ rejectResumes: 1 });
    expect(await exitedSilently(d, paneId, launched + 1)).toBe(true);
    await host().until("resumed again, and up", () => d.launches(paneId).length === launched + 2 && d.slot(paneId) === "live", 15_000);
    expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
    expect(d.runtime.orchestrator.getView().specs[paneId]).toMatchObject({ resumeRetry: true, resumeOrigin: "manual" });
    expect(d.pane(paneId).session?.id).toBe(session);
  });

  it("is retried once just the same when its end is reported with no code, as a signal's is: no code is no clean end", async () => {
    const { d, paneId, session, launched } = await askedBack({ rejectResumes: 1 });
    expect(await exitedSilently(d, paneId, launched + 1, null)).toBe(true);
    await host().until("resumed again, and up", () => d.launches(paneId).length === launched + 2 && d.slot(paneId) === "live", 15_000);
    expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
    expect(d.pane(paneId).session?.id).toBe(session);
  });

  it("stays down on its conversation when the retry is rejected too — not taken over, never fresh", async () => {
    const { d, paneId, session, launched } = await askedBack({ rejectResumes: 2 });
    expect(await exitedSilently(d, paneId, launched + 1)).toBe(true);
    expect(await exitedSilently(d, paneId, launched + 2)).toBe(false);
    await host().until("settled", () => d.settled());
    expect(d.launches(paneId)).toHaveLength(launched + 2);
    expect(d.slot(paneId)).toBe("exited");
    expect(d.pane(paneId).session?.id).toBe(session);
  });

  it("is left alone when it ended cleanly — the person quit it while it was restoring", async () => {
    const { d, paneId, session, launched } = await askedBack({ rejectResumes: 1 });
    await host().until("it ended", () => d.launches(paneId).length === launched + 1 && d.slot(paneId) === "exited", 15_000);
    expect(await d.runtime.orchestrator.exitObserved(d.workspace().id, paneId, 0)).toBe(false);
    await host().until("settled", () => d.settled());
    expect(d.launches(paneId)).toHaveLength(launched + 1);
    expect(d.pane(paneId).session?.id).toBe(session);
  });

  it("is not started again when the deck itself stopped it before it reported", async () => {
    // Up, but silent: it has not reported yet when the person suspends it.
    // Its launch is no longer the one the pane's slot holds, nor the one the
    // machine is starting: its end is not taken up.
    const { d, paneId, launched, suspend } = await askedBack({ unbound: true });
    await host().until("up, silent", () => d.launches(paneId).length === launched + 1 && d.slot(paneId) === "live", 15_000);
    await suspend();
    expect(await d.runtime.orchestrator.exitObserved(d.workspace().id, paneId, 1)).toBe(false);
    await host().until("settled", () => d.settled());
    expect(d.launches(paneId)).toHaveLength(launched + 1);
    expect(d.phase(paneId)).toBe("suspended");
  });
});

describe("a plan that failed to build, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  it("is built again on Retry, and its pane starts, with no process stopped on the way", async () => {
    // A remote agent's plan has no bare local launch to fall back to: its
    // plugin's hook failing fails the whole build, and the pane waits on
    // Retry instead of quietly running here.
    const d = (deck = await startDeck(host(), { spawnPlanFails: "the plugin cannot plan it" }));
    await d.workspaceUp();
    const paneId = await d.addAgent({ role: "lead", endpoint: "ws://vps:4500" });
    const view = () => d.runtime.orchestrator.getView();
    // Settled too: a Retry before the new pane is on disk is refused as busy.
    await host().until("its plan failed", () => view().planFailed[paneId] !== undefined && d.settled(), 15_000);
    expect(d.launches(paneId)).toEqual([]);
    const mark = host().tape.length;
    d.stub.spawnPlanFails = null;
    // Asked of the machine for the attempt whose plan failed.
    const shown = view().planFailed[paneId];
    d.runtime.orchestrator.retryPlanBuild(paneId, shown);
    await host().until("it starts", () => d.launches(paneId).length === 1 && d.slot(paneId) === "live", 15_000);
    expect(callsOf(host(), "lifecycle_intent", mark)).toContainEqual({ intent: expect.objectContaining({ kind: "retryPlan", pane: paneId, run: shown.run, failedBuild: shown.build }) });
    expect(view().planFailed[paneId]).toBeUndefined();
    expect(callsOf(host(), "pty_stop", mark)).toEqual([]);
  });

  /** A remote agent whose plan failed, its card offering Retry — its
   * plugin able to plan it from now on unless `failsAgain`. */
  async function failedRemote(failsAgain = false) {
    const d = (deck = await startDeck(host(), { spawnPlanFails: "the plugin cannot plan it" }));
    await d.workspaceUp();
    const paneId = await d.addAgent({ role: "lead", endpoint: "ws://vps:4500" });
    const view = () => d.runtime.orchestrator.getView();
    await host().until("its plan failed", () => view().planFailed[paneId] !== undefined && d.settled(), 15_000);
    if (!failsAgain) d.stub.spawnPlanFails = null;
    return { d, paneId, view, shown: view().planFailed[paneId] };
  }

  it("offers Retry on the card of a remote agent whose plan fails as the deck comes back, and starts it from there", async () => {
    // Its launches are counted across the app's lives: one before the quit.
    const { paneId } = await quitAfter(
      host(),
      async (d) => {
        await d.workspaceUp();
        const paneId = await d.addAgent({ role: "lead", endpoint: "ws://vps:4500" });
        await host().until("up", () => d.launches(paneId).length === 1 && d.slot(paneId) === "live", 15_000);
        return { paneId };
      },
      (onDisk, { paneId }) => onDisk.includes(paneId),
    );
    const d = (deck = await startDeck(host(), { spawnPlanFails: "the plugin cannot plan it" }));
    const view = () => d.runtime.orchestrator.getView();
    await host().until("its plan failed", () => view().planFailed[paneId] !== undefined && d.settled(), 15_000);
    // The card the stage lays for it: the failure and its Retry — whatever
    // its marker still says of its rising.
    const card = () => paneBody(d.workspace(), d.pane(paneId), { agentAvailable: true, hasPlan: d.holdsPlan(paneId), planFailed: view().planFailed[paneId] !== undefined });
    expect(card()).toBe("plan-failed");
    expect(d.launches(paneId)).toHaveLength(1);
    d.stub.spawnPlanFails = null;
    d.runtime.orchestrator.retryPlanBuild(paneId, view().planFailed[paneId]);
    await host().until("it starts", () => d.launches(paneId).length === 2 && d.slot(paneId) === "live", 15_000);
    expect(card()).toBe("terminal");
  });

  it("starts once on Retry, its plan made and reported before the retry's answer reaches the page", async () => {
    const { d, paneId, shown } = await failedRemote();
    // The machine's answer to the retry is slow to reach the page, and the
    // plan made again is held on its way back to the machine: the answer
    // lands in between.
    const answer = host().hold({ reply: "lifecycle_intent" });
    const prepared = host().hold({ request: "lifecycle_applied", carrying: '"kind":"prepared"' });
    d.runtime.orchestrator.retryPlanBuild(paneId, shown);
    await answer.caught;
    await prepared.caught;
    answer.release();
    // The page has made of the answer whatever it makes of it.
    await roundTrip();
    prepared.release();
    // The plan it made is the one it starts with: nothing of it undone.
    await host().until("it starts", () => d.launches(paneId).length === 1 && d.slot(paneId) === "live", 15_000);
  });

  it("keeps offering Retry when the plan made again fails before the retry's answer reaches the page", async () => {
    const { d, paneId, view, shown } = await failedRemote(true);
    const mark = host().tape.length;
    const answer = host().hold({ reply: "lifecycle_intent" });
    d.runtime.orchestrator.retryPlanBuild(paneId, shown);
    await answer.caught;
    await host().until("made again, and failed again", () => commandsHeard(host(), "preparePlan", mark).length === 1 && view().planFailed[paneId] !== undefined && d.settled(), 15_000);
    answer.release();
    await roundTrip();
    expect(view().planFailed[paneId]).toBeDefined();
    expect(d.launches(paneId)).toEqual([]);
    // Its card shows the new failure, of the same attempt; a late click on
    // the card it replaced asks for nothing.
    const now = view().planFailed[paneId];
    expect(now.run).toEqual(shown.run);
    expect(now.build).not.toEqual(shown.build);
    const late = host().tape.length;
    d.runtime.orchestrator.retryPlanBuild(paneId, shown);
    await host().until("the late click answered", () => answersTo(host(), "lifecycle_intent", late).length === 1, 15_000);
    expect(callsOf(host(), "lifecycle_intent", late)).toEqual([{ intent: expect.objectContaining({ kind: "retryPlan", run: shown.run, failedBuild: shown.build }) }]);
    expect(answersTo(host(), "lifecycle_intent", late)).toEqual([{ kind: "answered", answer: { kind: "refused", refusal: { kind: "notFound" } } }]);
    await host().until("settled", () => d.settled());
    expect(commandsHeard(host(), "preparePlan", mark)).toHaveLength(1);
    expect(view().planFailed[paneId]).toEqual(now);
  });

  it("is made again once for two clicks on the card it showed", async () => {
    const { d, paneId, shown } = await failedRemote();
    const mark = host().tape.length;
    d.runtime.orchestrator.retryPlanBuild(paneId, shown);
    d.runtime.orchestrator.retryPlanBuild(paneId, shown);
    await host().until("it starts", () => d.launches(paneId).length === 1 && d.slot(paneId) === "live", 15_000);
    // Both clicks were sent before the facts that show it up.
    await host().until("both clicks answered, the machine has it running", () => answersTo(host(), "lifecycle_intent", mark).length === 2 && d.decided() && d.cause(paneId) === "running", 15_000);
    expect(commandsHeard(host(), "preparePlan", mark)).toHaveLength(1);
    expect(d.launches(paneId)).toHaveLength(1);
  });

  it("offers Retry for a restart into a conversation its agent cannot carry on, and starts nothing in its place", async () => {
    const d = (deck = await startDeck(host(), { resumes: false }));
    const { ws, paneId } = await d.agentUp();
    expect((await d.runtime.orchestrator.restart(ws.id, paneId, "resume")).kind).toBe("accepted");
    await host().until("its plan failed, its card offering Retry", () => d.runtime.orchestrator.getView().planFailed[paneId] !== undefined && d.slot(paneId) === "none" && d.settled(), 15_000);
    await host().until("the machine holds it for its plan", () => d.decided() && d.cause(paneId) === "planFailed", 15_000);
    expect(d.launches(paneId)).toHaveLength(1);
  });
});
