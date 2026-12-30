// @vitest-environment happy-dom
import { existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { callsOf, commandsHeard, useHost } from "../../testing/host/host";
import { bindOnDisk, quitAfter, retireOnDisk, startDeck, type Deck, type DeckStart } from "../../testing/host/deck";
import type { StubAgentControl } from "../../testing/host/stubPlugin";
import { assignmentCommand, assignmentOf, expectAssignment } from "./assignment.test-support";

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
  // Launch counts include the original process from before the quit.
  const parked = { reason: "parked" };

  /** An agent up and bound on a team at a folder of its own. */
  async function inFolder(d: Deck) {
    const folder = join(host().work, "api");
    mkdirSync(folder);
    const ws = await d.workspaceUp();
    const team = await d.teamUp("api", { kind: "existing", cwd: folder });
    const paneId = await d.addAgent({ role: "lead", team });
    return { ws, team, paneId, folder, session: await d.upAndBound(paneId) };
  }

  it("plants the plugin's requested file in the team's folder under the arm lease", async () => {
    const path = ".stub/config";
    const d = await open({
      armPlan(_input, output) {
        output.cwd.push({ kind: "file", path, content: "ready" });
      },
    });
    const { folder } = await inFolder(d);
    expect(readFileSync(join(folder, path), "utf8")).toBe("ready");
    expect(existsSync(join(host().work, path))).toBe(false);
  });

  /** One agent up and bound, and the app quit and launched again. */
  const restoredOne = (meanwhile?: (made: { paneId: string }) => void) =>
    quitAfter(host(), (d) => d.agentUp(), (onDisk, { session }) => onDisk.includes(session), meanwhile);

  /** An agent on a team at a folder of its own, restored after the folder
   * went while the app was down. */
  const goneWhileDown = () =>
    quitAfter(host(), inFolder, (onDisk, { session }) => onDisk.includes(session), ({ folder }) => rmSync(folder, { recursive: true, force: true }));

  async function tryMissingFolder(d: Deck, paneId: string, folder: string) {
    await d.resumeParked(paneId);
    await host().until("its card says its folder is gone", () => view(d).blocked[paneId] === folder && d.decided() && d.cause(paneId) === "parked", 15_000);
  }

  it("waits for the handshake and a manual resume before opening the terminal", async () => {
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
    await d.resumeParked(paneId);
    await host().until("the requested agent starts", () => d.slot(paneId) === "live", 15_000);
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
    await d.resumeParked(paneId);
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
    await d.resumeParked(lone);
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
    await d.resumeParked(paneId);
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

  it("waits for worktree recovery and an explicit request before starting the agent there", async () => {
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
    expect(d.pane(paneId).idle).toEqual(parked);
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([]);
    expect(d.launches(paneId)).toEqual([]);
    landing.release();
    await d.resumeParked(paneId);
    await host().until("it starts in the worktree", () => d.slot(paneId) === "live", 15_000);
    expect(d.launches(paneId)[0]?.cwd).not.toBe(host().work);
  });

  it("keeps an unavailable agent parked with its conversation and skips the folder probe", async () => {
    const { paneId, session } = await restoredOne(({ paneId: retired }) => retireOnDisk(host(), retired));
    const mark = host().tape.length;
    const d = await open();
    await host().until("the machine holds it for its agent", () => d.decided() && d.cause(paneId) === "agentUnavailable", 15_000);
    expect(d.pane(paneId).idle).toEqual(parked);
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([]);
    expect(d.launches(paneId)).toHaveLength(1);
  });

  it("keeps the agent stopped through plugin activation until asked to resume", async () => {
    const { paneId } = await restoredOne();
    const loading = host().hold({ request: "plugin_permissions_resolve" });
    const mark = host().tape.length;
    const d = await open({}, { waitForPlugins: false });
    await loading.caught;
    await host().until("the machine holds it for the catalog", () => d.decided() && d.cause(paneId) === "catalog", 15_000);
    expect(d.pane(paneId).idle).toEqual(parked);
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([]);
    loading.release();
    await d.resumeParked(paneId);
    await host().until("it rises on request", () => d.slot(paneId) === "live", 15_000);
  });

  it("holds a restored agent whose folder went on its card: not started, and its folder looked at once", async () => {
    const { paneId, folder, session } = await goneWhileDown();
    const mark = host().tape.length;
    const d = await open();
    await tryMissingFolder(d, paneId, folder);
    await d.decidedAnew();
    expect(view(d).blocked[paneId]).toBe(folder);
    expect(d.cause(paneId)).toBe("parked");
    expect(d.pane(paneId).idle).toEqual(parked);
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(d.launches(paneId)).toHaveLength(1);
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([{ path: folder }]);
  });

  it("forgets a held agent's card once the agent is closed", async () => {
    const { paneId, folder } = await goneWhileDown();
    const d = await open();
    await tryMissingFolder(d, paneId, folder);
    await d.closeAgent(paneId);
    await host().until("its card is gone with it", () => view(d).blocked[paneId] === undefined, 15_000);
  });

  it("starts nothing fresh in an archived workspace: the agent keeps its team and its conversation", async () => {
    const { ws, team, paneId, folder, session } = await goneWhileDown();
    const d = await open();
    await tryMissingFolder(d, paneId, folder);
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
    const { ws, root, lead, impl, leadId, implId } = await quitAfter(
      host(),
      async (d) => {
        const { ws } = await d.agentUp();
        const root = d.workspace().teams?.[0]?.id ?? "";
        await d.memberUp(root, "impl-1");
        mkdirSync(folder);
        const service = await d.teamUp("service", { kind: "existing", cwd: folder });
        const lead = await d.addAgent({ role: "lead", team: service });
        await d.upAndBound(lead);
        const impl = await d.memberUp(service, "impl-1");
        return { ws, root, lead, impl, leadId: assignmentOf(d, lead), implId: assignmentOf(d, impl) };
      },
      (onDisk, made) => onDisk.includes(`"id":"${made.impl}"`),
      () => rmSync(folder, { recursive: true, force: true }),
    );
    const d = await open();
    await tryMissingFolder(d, lead, folder);
    await tryMissingFolder(d, impl, folder);
    expect(d.pane(lead).team.assignmentUuid).toBe(leadId);
    expect(d.pane(impl).team.assignmentUuid).toBe(implId);
    const expectMove = (pane: string, requestedRole: string | null, landedRole: string, mark: number) => {
      const assignmentUuid = expectAssignment(d, pane, root, landedRole);
      expect([leadId, implId]).not.toContain(assignmentUuid);
      const move = assignmentCommand(commandsHeard(host(), "movePane", mark), pane, requestedRole);
      expect(move).toMatchObject({ pane, role: requestedRole, to: root, assignmentUuid });
    };
    // Its own role carried: impl-1 is held on the root's team, so it lands
    // as impl-2 there.
    const implMark = host().tape.length;
    expect((await d.runtime.orchestrator.startFresh(ws.id, impl)).kind).toBe("accepted");
    await host().until("on the root's team", () => d.pane(impl).team.teamId === root, 15_000);
    expectMove(impl, null, "impl-2", implMark);
    // A lead cannot join a team that has one: it stays where it is, and its
    // card says why.
    const own = { ...d.pane(lead).team };
    const session = d.pane(lead).session?.id;
    expect((await d.runtime.orchestrator.startFresh(ws.id, lead)).kind).toBe("refused");
    expect(view(d).wakeFailed[lead]).toContain('"lead" is taken on that team');
    expect(d.pane(lead).team).toEqual(own);
    expect(d.pane(lead).session?.id).toBe(session);
    // Its folder is still gone, and its card still says so beside the why.
    expect(view(d).blocked[lead]).toBe(folder);
    // Then under the role the person picks.
    const leadMark = host().tape.length;
    expect((await d.runtime.orchestrator.startFresh(ws.id, lead, "reviewer-1")).kind).toBe("accepted");
    await host().until("on the root's team, as picked", () => d.pane(lead).team.teamId === root, 15_000);
    expectMove(lead, "reviewer-1", "reviewer-1", leadMark);
    expect(d.pane(lead).team.assignmentUuid).not.toBe(d.pane(impl).team.assignmentUuid);
  });

  it("keeps a restored conversation stopped when its plugin no longer supports Resume", async () => {
    const { paneId, session } = await restoredOne();
    const d = await open({ resumes: false });
    await d.resumeParked(paneId);
    await host().until("the card explains the failed resume", () => view(d).wakeFailed[paneId] !== undefined && d.decided() && d.cause(paneId) === "parked", 15_000);
    await d.decidedAnew();
    expect(d.pane(paneId).idle).toEqual(parked);
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(d.launches(paneId)).toHaveLength(1);
    expect(d.stub.plans).toEqual([]);
  });

  it("forgets a pause on quit and resumes the saved conversation only on request", async () => {
    const { paneId, session } = await quitAfter(
      host(),
      async (d) => {
        const up = await d.agentUp();
        await d.deckSaved();
        expect(await d.runtime.orchestrator.suspend(up.ws.id, up.paneId)).toEqual({ kind: "suspending" });
        await host().until("suspended", () => d.phase(up.paneId) === "suspended" && d.settled() && d.slot(up.paneId) === "none", 15_000);
        return up;
      },
      (onDisk, up) => onDisk.includes(up.session),
    );
    const mark = host().tape.length;
    const d = await open();
    // On the plugins' catalog too: its agent is known, and still it is down.
    await host().until("the machine has it parked", () => d.runtime.orchestrator.startFacts.current().catalogReady && d.decided() && d.cause(paneId) === "parked", 15_000);
    expect(d.pane(paneId).idle).toEqual(parked);
    expect(d.launches(paneId)).toHaveLength(1);
    expect(callsOf(host(), "worktree_probe", mark)).toEqual([]);
    expect(await d.runtime.orchestrator.resume(d.workspace().id, paneId)).toEqual({ kind: "resuming" });
    expect(await d.upAndBound(paneId)).toBe(session);
    expect(d.launches(paneId)[1]?.args).toEqual(expect.arrayContaining(["--resume", session]));
  });
});
