// @vitest-environment happy-dom
import { mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { callsOf, commandsHeard, useHost } from "../../testing/host/host";
import { bindOnDisk, quitAfter, retireOnDisk, startDeck, type Deck, type DeckStart } from "../../testing/host/deck";
import type { StubAgentControl } from "../../testing/host/stubPlugin";

/**
 * How the page brings an agent up, end to end on the app itself: what it
 * waits for — the machine's barrier, the plugins — what a restored agent
 * comes back as, what holds one down — a folder still being made or gone,
 * an agent nothing provides, a suspension — and what a fresh start carries.
 */
describe("how an agent comes up, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async (told: Partial<StubAgentControl> = {}, start: DeckStart = {}) => (deck = await startDeck(host(), told, start));
  const view = (d: Deck) => d.runtime.orchestrator.getView();
  // A pane's launches are every process started for it on this home: the
  // launch before the relaunch's first among them.
  /** The marker a boot restore leaves on a pane until it is up. */
  const restoring = { reason: "waking", origin: "restore" };

  /** An agent up and bound on a team at a folder of its own. */
  async function inFolder(d: Deck) {
    const folder = join(host().work, "api");
    mkdirSync(folder);
    const ws = await d.workspaceUp();
    const team = await d.teamUp("api", { kind: "existing", cwd: folder });
    const paneId = await d.addAgent({ role: "lead", team });
    return { ws, team, paneId, folder, session: await d.upAndBound(paneId) };
  }

  /** One agent up and bound, and the app quit and launched again. */
  const restoredOne = (meanwhile?: (made: { paneId: string }) => void) =>
    quitAfter(host(), (d) => d.agentUp(), (onDisk, { session }) => onDisk.includes(session), meanwhile);

  /** An agent on a team at a folder of its own, restored after the folder
   * went while the app was down. */
  const goneWhileDown = () =>
    quitAfter(host(), inFolder, (onDisk, { session }) => onDisk.includes(session), ({ folder }) => rmSync(folder, { recursive: true, force: true }));

  it("starts nothing while the machine's barrier is up — not even an open asked — and the agent once it lifts", async () => {
    const { paneId } = await restoredOne();
    // The machine has not reconciled the deck yet: its handshake is held.
    const booting = host().hold({ request: "lifecycle_boot_handshake" });
    const mark = host().tape.length;
    const d = await open({}, { waitForOpen: false });
    await booting.caught;
    // The machine is up, and says its barrier is: it answers, and still
    // commands nothing.
    expect(await d.preview({ kind: "closeWorkspace", workspace: d.workspace().id, consent: { stops: [], folders: [], tickets: [] } })).toMatchObject({ refusal: { kind: "barrierUp" } });
    expect(commandsHeard(host(), "openPane", mark)).toEqual([]);
    expect(callsOf(host(), "pty_open", mark)).toEqual([]);
    expect(d.launches(paneId)).toHaveLength(1);
    booting.release();
    await host().until("it rises once the barrier lifts", () => d.slot(paneId) === "live", 15_000);
    expect(commandsHeard(host(), "openPane", mark)).toHaveLength(1);
    expect(callsOf(host(), "pty_open", mark)).toHaveLength(1);
  });

  it("resumes a restored agent into the conversation it recorded, in its team's folder, opened there as its own — and shows its plan", async () => {
    const { ws, paneId, folder, session } = await quitAfter(
      host(),
      async (d) => {
        const made = await inFolder(d);
        // A skill of this workspace's own, staged for its agents' plans.
        await d.runtime.skills.create({ kind: "workspace", wsId: made.ws.id }, { name: "deploy", description: "Ship the build.", body: "Ship it.", extraFrontmatter: [] }, null);
        return made;
      },
      (onDisk, made) => onDisk.includes(made.session),
    );
    const mark = host().tape.length;
    const d = await open();
    await host().until("it rises", () => d.slot(paneId) === "live" && d.pane(paneId).idle === undefined, 15_000);
    // The binding it recorded is trusted: no store is read, no other
    // conversation chosen.
    expect(d.launches(paneId)).toHaveLength(2);
    expect(d.launches(paneId)[1]).toMatchObject({ args: expect.arrayContaining(["--resume", session]), cwd: folder });
    // Planned from its own facts: its folder, its workspace, and the skills
    // staged for that workspace.
    expect(d.stub.plans.filter((plan) => plan.hook === "resume").map((plan) => plan.input)).toEqual([
      expect.objectContaining({
        paneId,
        sessionId: session,
        cwd: folder,
        workspace: { id: ws.id, instance: d.workspace().instance },
        skills: expect.objectContaining({ dir: expect.stringContaining(ws.id), skills: expect.arrayContaining([expect.objectContaining({ name: "deploy" })]) }),
      }),
    ]);
    const owner = { kind: "pane", pane: paneId };
    expect(commandsHeard(host(), "openPane", mark)).toEqual([expect.objectContaining({ target: expect.objectContaining({ workspace: ws.id, pane: paneId }), owner, dir: folder })]);
    expect(callsOf(host(), "pty_open", mark)).toEqual([expect.objectContaining({ owner, spec: expect.objectContaining({ cwd: folder }) })]);
    // Its plan is published: the deck mounts a terminal for it.
    expect(view(d).specs[paneId]).toMatchObject({ resumeOf: session });
  });

  it("wakes an agent that never bound a conversation fresh — never into the one another agent in its folder had", async () => {
    const { lone } = await quitAfter(
      host(),
      async (d) => {
        const { paneId, session } = await d.agentUp();
        // Its agent reports nothing: it never binds a conversation.
        d.stub.unbound = true;
        const lone = await d.addAgent({ role: "impl-1", team: d.pane(paneId).team.teamId });
        await host().until("its process is up", () => d.slot(lone) === "live", 15_000);
        return { session, lone };
      },
      (onDisk, { session, lone }) => onDisk.includes(session) && onDisk.includes(`"id":"${lone}"`),
    );
    const d = await open();
    await host().until("it rises", () => d.slot(lone) === "live" && d.pane(lone).idle === undefined, 15_000);
    expect(d.launches(lone)).toHaveLength(2);
    expect(d.launches(lone)[1]?.args).not.toContain("--resume");
    expect(d.stub.plans.filter((plan) => plan.hook === "resume" && plan.input.paneId === lone)).toEqual([]);
  });

  it("wakes an agent on another machine fresh: no folder looked at, no conversation resumed, its launch leased as the remote's own", async () => {
    const { paneId } = await quitAfter(
      host(),
      async (d) => {
        await d.workspaceUp();
        const paneId = await d.addAgent({ role: "lead", endpoint: "ws://vps:4500" });
        await host().until("its thin client is up", () => d.slot(paneId) === "live", 15_000);
        return { paneId };
      },
      (onDisk, made) => onDisk.includes(`"id":"${made.paneId}"`),
      // A binding no remote agent takes: a stale one, written while the app
      // is down.
      (made) => bindOnDisk(host(), made.paneId, "stale"),
    );
    const mark = host().tape.length;
    const d = await open();
    await host().until("it rises", () => d.slot(paneId) === "live" && d.pane(paneId).idle === undefined, 15_000);
    expect(d.launches(paneId)).toHaveLength(2);
    expect(d.launches(paneId)[1]?.args).not.toContain("--resume");
    // The binding it was left with is let go of before it starts anew: no
    // other pane is kept from that conversation by it.
    expect(commandsHeard(host(), "setWake", mark)).toContainEqual(expect.objectContaining({ edit: "clearConversation", conversation: null }));
    expect(d.pane(paneId).session).toBeUndefined();
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([]);
    const owner = { kind: "remote", pane: paneId };
    expect(commandsHeard(host(), "openPane", mark)).toEqual([expect.objectContaining({ target: expect.objectContaining({ workspace: d.workspace().id, pane: paneId }), owner, dir: null })]);
    expect(callsOf(host(), "pty_open", mark)).toEqual([expect.objectContaining({ owner })]);
  });

  it("neither looks at nor starts a restored agent whose team's worktree is still being made — and starts it there once it stands", async () => {
    const first = await open();
    first.gitRepo();
    await first.workspaceUp();
    const settling = host().hold({ heard: '"kind":"settleTeam"' });
    const paneId = await first.addAgent({ role: "lead", site: { kind: "new", place: null, base: null } });
    await settling.caught;
    // The crash must find the new pane on disk.
    await first.deckSaved();
    first.dispose();
    deck = null;
    await host().relaunch("crash");
    // The next launch lands the team in the worktree it finds: held there.
    const landing = host().hold({ heard: '"kind":"settleTeam"' });
    // The page hears nothing once the landing is held, and says its plugins
    // have loaded only after it heard its first facts taken — unless they
    // are among those. So its deck, which the handshake waits for, loads last.
    const loading = host().hold({ request: "deck_state_load" });
    const mark = host().tape.length;
    const d = await open({}, { waitForOpen: false });
    await host().until("the page's first facts are whole", () => {
      const { catalogReady, contextReady } = d.runtime.orchestrator.startFacts.current();
      return catalogReady && contextReady;
    }, 15_000);
    loading.release();
    await landing.caught;
    // What the machine would have it do is read off the pipe: the team's
    // landing is all it waits for.
    await host().until("the machine holds it for its place", () => d.cause(paneId) === "placement", 15_000);
    expect(commandsHeard(host(), "probeDir", mark)).toEqual([]);
    expect(d.pane(paneId).idle).toEqual(restoring);
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([]);
    expect(d.launches(paneId)).toEqual([]);
    landing.release();
    await host().until("it starts in the worktree", () => d.slot(paneId) === "live", 15_000);
    expect(d.launches(paneId)[0]?.cwd).not.toBe(host().work);
  });

  it("leaves an agent no plugin provides waking, its conversation kept and its folder not looked at", async () => {
    const { paneId, session } = await restoredOne(({ paneId: retired }) => retireOnDisk(host(), retired));
    const mark = host().tape.length;
    const d = await open();
    await host().until("the machine holds it for its agent", () => d.decided() && d.cause(paneId) === "agentUnavailable", 15_000);
    expect(d.pane(paneId).idle).toEqual(restoring);
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([]);
    expect(d.launches(paneId)).toHaveLength(1);
  });

  it("wakes nothing before the plugins have loaded, and the agent once they have", async () => {
    const { paneId } = await restoredOne();
    const loading = host().hold({ request: "plugin_permissions_resolve" });
    const mark = host().tape.length;
    const d = await open({}, { waitForPlugins: false });
    await loading.caught;
    await host().until("the machine holds it for the catalog", () => d.decided() && d.cause(paneId) === "catalog", 15_000);
    expect(d.pane(paneId).idle).toEqual(restoring);
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([]);
    loading.release();
    await host().until("it rises once they have", () => d.slot(paneId) === "live", 15_000);
  });

  it("holds a restored agent whose folder went on its card: not started, and its folder looked at once", async () => {
    const { paneId, folder, session } = await goneWhileDown();
    const mark = host().tape.length;
    const d = await open();
    await host().until("its card says its folder is gone", () => view(d).blocked[paneId] === folder, 15_000);
    // It may hold it so already on the facts it was first held on: decided
    // anew, it has had later ones to look again on.
    await host().until("the machine holds it for its folder", () => d.cause(paneId) === "missingDir", 15_000);
    await d.decidedAnew();
    expect(d.cause(paneId)).toBe("missingDir");
    expect(d.pane(paneId).idle).toEqual(restoring);
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(d.launches(paneId)).toHaveLength(1);
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([{ path: folder }]);
  });

  it("forgets a held agent's card once the agent is closed", async () => {
    const { paneId, folder } = await goneWhileDown();
    const d = await open();
    await host().until("its card says its folder is gone", () => view(d).blocked[paneId] === folder, 15_000);
    await d.closeAgent(paneId);
    await host().until("its card is gone with it", () => view(d).blocked[paneId] === undefined, 15_000);
  });

  it("starts nothing fresh in an archived workspace: the agent keeps its team and its conversation", async () => {
    const { ws, team, paneId, folder, session } = await goneWhileDown();
    const d = await open();
    await host().until("its card says its folder is gone", () => view(d).blocked[paneId] === folder, 15_000);
    expect((await d.runtime.orchestrator.archive({ id: ws.id, instance: d.workspace().instance })).kind).toBe("accepted");
    // Put away, as the deck and the machine both say: the archive is over.
    await host().until("put away", () => d.workspace().archived?.phase === "archived" && d.workspacePhase() === "archived", 15_000);
    const teams = d.workspace().teams?.map((row) => row.id);
    // The machine refuses the move — with no team at the root to land on, as
    // with one; the page writes nothing of its own around the refusal.
    expect(await d.runtime.orchestrator.startFresh(ws.id, paneId)).toMatchObject({ kind: "refused", refusal: { kind: "archived" } });
    await d.decidedAnew();
    expect(d.cause(paneId)).toBe("archived");
    expect(d.pane(paneId).team.teamId).toBe(team);
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(d.workspace().teams?.map((row) => row.id)).toEqual(teams);
    expect(d.pane(paneId).idle).not.toMatchObject({ reason: "waking", origin: "manual" });
    expect(d.launches(paneId)).toHaveLength(1);
  });

  it("starts fresh carrying the agent's own role — at the next number where its number is held — refused where it cannot stand, saying why, and under the role the person picks then", async () => {
    const folder = join(host().work, "service");
    const { ws, root, lead, impl } = await quitAfter(
      host(),
      async (d) => {
        const { ws } = await d.agentUp();
        const root = d.workspace().teams?.[0]?.id ?? "";
        await d.memberUp(root, "impl-1");
        mkdirSync(folder);
        const service = await d.teamUp("service", { kind: "existing", cwd: folder });
        const lead = await d.addAgent({ role: "lead", team: service });
        await d.upAndBound(lead);
        return { ws, root, lead, impl: await d.memberUp(service, "impl-1") };
      },
      (onDisk, made) => onDisk.includes(`"id":"${made.impl}"`),
      () => rmSync(folder, { recursive: true, force: true }),
    );
    const d = await open();
    await host().until("both held on their card", () => view(d).blocked[lead] === folder && view(d).blocked[impl] === folder, 15_000);
    // Its own role carried: impl-1 is held on the root's team, so it lands
    // as impl-2 there.
    expect((await d.runtime.orchestrator.startFresh(ws.id, impl)).kind).toBe("accepted");
    await host().until("on the root's team", () => d.pane(impl).team.teamId === root, 15_000);
    expect(d.pane(impl).team).toEqual({ teamId: root, role: "impl-2", roleId: null });
    // A lead cannot join a team that has one: it stays where it is, and its
    // card says why.
    const own = d.pane(lead).team;
    const session = d.pane(lead).session?.id;
    expect((await d.runtime.orchestrator.startFresh(ws.id, lead)).kind).toBe("refused");
    expect(view(d).wakeFailed[lead]).toContain('"lead" is taken on that team');
    expect(d.pane(lead).team).toEqual(own);
    expect(d.pane(lead).session?.id).toBe(session);
    // Its folder is still gone, and its card still says so beside the why.
    expect(view(d).blocked[lead]).toBe(folder);
    // Then under the role the person picks.
    expect((await d.runtime.orchestrator.startFresh(ws.id, lead, "reviewer-1")).kind).toBe("accepted");
    await host().until("on the root's team, as picked", () => d.pane(lead).team.teamId === root, 15_000);
    expect(d.pane(lead).team).toEqual({ teamId: root, role: "reviewer-1", roleId: null });
  });

  describe("an agent whose plugin cannot resume", () => {
    // Its plugin has no resume hook — a plugin that never could, or one
    // updated to drop it — so no plan of a recorded conversation is built.

    it("is put back down when asked back, its card saying why, and nothing is started", async () => {
      const { paneId } = await quitAfter(
        host(),
        async (d) => {
          const { ws, paneId: suspended } = await d.agentUp();
          expect(await d.runtime.orchestrator.suspend(ws.id, suspended)).toEqual({ kind: "suspending" });
          await host().until("suspended", () => d.phase(suspended) === "suspended" && d.settled() && d.slot(suspended) === "none", 15_000);
          return { paneId: suspended };
        },
        (onDisk) => onDisk.includes('"reason":"suspended"'),
      );
      const d = await open({ resumes: false });
      const suspended = d.pane(paneId).idle;
      expect(await d.runtime.orchestrator.resume(d.workspace().id, paneId)).toEqual({ kind: "resuming" });
      await host().until("put back down, its card saying why", () => view(d).wakeFailed[paneId] !== undefined && d.phase(paneId) === "suspended" && d.settled() && d.pane(paneId).idle?.reason === "suspended", 15_000);
      // Back as it was: never another conversation in its place.
      expect(d.pane(paneId).idle).toEqual(suspended);
      await d.decidedAnew();
      expect(d.cause(paneId)).toBe("suspended");
      expect(d.launches(paneId)).toHaveLength(1);
    });

    it("rises fresh when its boot restores it", async () => {
      const { paneId } = await restoredOne();
      const d = await open({ resumes: false });
      await host().until("it rises", () => d.slot(paneId) === "live" && d.pane(paneId).idle === undefined, 15_000);
      expect(d.launches(paneId)).toHaveLength(2);
      expect(d.launches(paneId)[1]?.args).not.toContain("--resume");
      expect(view(d).wakeFailed[paneId]).toBeUndefined();
    });
  });

  it("leaves a suspended agent down across a relaunch — not started, its folder not looked at — until it is asked back", async () => {
    const { paneId } = await quitAfter(
      host(),
      async (d) => {
        const { ws, paneId: suspended } = await d.agentUp();
        expect(await d.runtime.orchestrator.suspend(ws.id, suspended)).toEqual({ kind: "suspending" });
        await host().until("suspended", () => d.phase(suspended) === "suspended" && d.settled() && d.slot(suspended) === "none", 15_000);
        return { paneId: suspended };
      },
      (onDisk) => onDisk.includes('"reason":"suspended"'),
    );
    const mark = host().tape.length;
    const d = await open();
    // On the plugins' catalog too: its agent is known, and still it is down.
    await host().until("the machine holds it suspended", () => d.runtime.orchestrator.startFacts.current().catalogReady && d.decided() && d.cause(paneId) === "suspended", 15_000);
    expect(d.pane(paneId).idle?.reason).toBe("suspended");
    expect(d.launches(paneId)).toHaveLength(1);
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([]);
    expect(await d.runtime.orchestrator.resume(d.workspace().id, paneId)).toEqual({ kind: "resuming" });
    await host().until("asked back, it rises", () => d.slot(paneId) === "live", 15_000);
  });
});
