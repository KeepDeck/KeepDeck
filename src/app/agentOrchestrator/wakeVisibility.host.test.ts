// @vitest-environment happy-dom
import { mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { ProjectRef } from "../../domain/projectInstance";
import { callsOf, commandsHeard, useHost } from "../../testing/host/host";
import { quitAfter, retireOnDisk, startDeck, type Deck, type DeckStart } from "../../testing/host/deck";
import type { StubAgentControl } from "../../testing/host/stubPlugin";

/**
 * Which agents rise, and when, end to end on the app itself: the economy of
 * a project nobody has opened, a cold launch, a folder that went, an
 * archive — and what the page answers when asked whether an agent would
 * read something sent now.
 */
describe("which agents rise, and when, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async (told: Partial<StubAgentControl> = {}, start: DeckStart = {}) => (deck = await startDeck(host(), told, start));
  const view = (d: Deck) => d.runtime.orchestrator.getView();
  const reach = (d: Deck, paneId: string) => d.runtime.orchestrator.reachOf(paneId);
  const activeId = (d: Deck) => d.runtime.deckStore.getSnapshot().activeId;
  const lastArgs = (d: Deck, paneId: string) => {
    const launches = d.launches(paneId);
    return launches[launches.length - 1]?.args ?? [];
  };
  /** The control for "nothing starts": a member raised beside `of`, in the
   * open project, goes through every step a start would — the passes, its
   * plan, its lease, its open. Once it runs, a start decided before it would
   * have gone out. */
  const raisedBeside = (d: Deck, of: string) => d.memberUp(d.pane(of).team.teamId, "impl-1");
  const probedSince = (mark: number) => callsOf(host(), "worktree_probe", mark);
  const select = async (d: Deck, project: ProjectRef) => {
    d.runtime.deckStore.dispatch({ type: "selectProject", id: project.id });
    await host().until(`${project.id} open`, () => activeId(d) === project.id);
  };
  /** Two projects, the first open with an agent up in it; an agent asked
   * for in the second while nobody has it open. */
  async function oneOpen(d: Deck) {
    const one = await d.projectUp();
    const here = await d.addAgent({ role: "lead" });
    await d.upAndBound(here);
    const two = await d.anotherProject("two", host().otherWork);
    await select(d, one);
    const there = await d.addAgent({ role: "lead", project: two });
    await host().until(`${there} is on the deck`, () => d.runtime.deckStore.getSnapshot().projects.some((project) => project.panes.some((pane) => pane.id === there)));
    return { one, two, here, there };
  }

  /** Quit with both conversations saved and the first project open. */
  const restoredInTwo = () =>
    quitAfter(
      host(),
      async (d) => {
        const one = await d.projectUp();
        const here = await d.addAgent({ role: "lead" });
        const hereSession = await d.upAndBound(here);
        const two = await d.anotherProject("two", host().otherWork);
        const there = await d.addAgent({ role: "lead", project: two });
        const thereSession = await d.upAndBound(there);
        await select(d, one);
        return { one, two, here, there, sessions: [hereSession, thereSession] };
      },
      (onDisk, { one, sessions }) => sessions.every((id) => onDisk.includes(id)) && onDisk.includes(`"activeId":"${one.id}"`),
    );

  describe("a project nobody has open", () => {
    it("starts an agent asked for there all the same — whoever asked waits for it — and leaves the person on the one they have open", async () => {
      const d = await open();
      const { one, here, there } = await oneOpen(d);
      await d.upAndBound(there);
      expect(d.launches(there)).toHaveLength(1);
      expect(activeId(d)).toBe(one.id);
      await host().until("the machine took the facts of the one that rose", () => d.factsTaken(), 15_000);
      expect(reach(d, there)).toEqual({ kind: "running" });
      expect(reach(d, here)).toEqual({ kind: "running" });
    });

    it("starts no second process for an agent that has one, whatever the deck does", async () => {
      const d = await open();
      const { one, here } = await oneOpen(d);
      d.runtime.deckStore.dispatch({ type: "renameTeam", projectId: one.id, teamId: d.pane(here).team.teamId, name: "renamed" });
      await raisedBeside(d, here);
      expect(d.launches(here)).toHaveLength(1);
    });

    it("leaves both projects stopped at launch and through project switches", async () => {
      const { one, two, here, there, sessions } = await restoredInTwo();
      const mark = host().tape.length;
      const d = await open();
      expect(activeId(d)).toBe(one.id);
      for (const project of [one, two, one]) {
        if (activeId(d) !== project.id) await select(d, project);
        await host().until("the machine sees both panes parked", () => d.decided() && d.cause(here) === "parked" && d.cause(there) === "parked", 15_000);
        for (const id of [here, there]) {
          expect(d.pane(id).idle).toEqual({ reason: "parked" });
          expect(d.slot(id)).toBe("none");
        }
      }
      expect([d.pane(here).session?.id, d.pane(there).session?.id]).toEqual(sessions);
      expect(probedSince(mark)).toEqual([]);
      expect(commandsHeard(host(), "preparePlan", mark)).toEqual([]);
      expect(commandsHeard(host(), "openPane", mark)).toEqual([]);
      expect(callsOf(host(), "pty_open", mark)).toEqual([]);
    });

    it("resumes only the requested conversation and keeps it running across a project switch", async () => {
      const { two, here, there, sessions } = await restoredInTwo();
      const d = await open();
      await d.resumeParked(here);
      expect(await d.upAndBound(here)).toBe(sessions[0]);
      expect(lastArgs(d, here)).toEqual(expect.arrayContaining(["--resume", sessions[0]]));
      const mark = host().tape.length;
      await select(d, two);
      await host().until("the other pane remains parked", () => d.decided() && d.cause(there) === "parked", 15_000);
      expect(d.slot(here)).toBe("live");
      expect(d.slot(there)).toBe("none");
      expect(probedSince(mark)).toEqual([]);
      expect(callsOf(host(), "pty_open", mark)).toEqual([]);
      await d.resumeParked(there);
      expect(await d.upAndBound(there)).toBe(sessions[1]);
      expect(lastArgs(d, there)).toEqual(expect.arrayContaining(["--resume", sessions[1]]));
      expect(callsOf(host(), "pty_open", mark)).toHaveLength(1);
    });
  });

  describe("a resume that cannot be served", () => {
    /** An agent up in a team at a folder of its own, then suspended. */
    async function suspendedAt(d: Deck) {
      const folder = join(host().work, "api");
      mkdirSync(folder);
      const project = await d.projectUp();
      const team = await d.teamUp("api", { kind: "existing", cwd: folder });
      const paneId = await d.addAgent({ role: "lead", team });
      const session = await d.upAndBound(paneId);
      // The launch holds the pane until the deck that binds it is saved.
      await d.deckSaved();
      expect(await d.runtime.orchestrator.suspend(project.id, paneId)).toEqual({ kind: "suspending" });
      await host().until("suspended", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none", 15_000);
      return { project, team, paneId, session, folder, suspended: d.pane(paneId).idle, launched: d.launches(paneId).length };
    }
    /** Put back down as it was, as the deck and the machine both say. */
    const putBack = (d: Deck, paneId: string) => d.phase(paneId) === "suspended" && d.settled() && d.pane(paneId).idle?.reason === "suspended";

    it("looks again when the folder comes back, and the agent resumes into its conversation", async () => {
      const d = await open();
      const { project, paneId, session, folder, suspended, launched } = await suspendedAt(d);
      rmSync(folder, { recursive: true, force: true });
      await d.runtime.orchestrator.resume(project.id, paneId);
      await host().until("its folder is gone, and it is put back down", () => view(d).blocked[paneId] === folder && putBack(d, paneId), 15_000);
      // Back as it was, its own date kept: the failed resume decided nothing.
      expect(d.pane(paneId).idle).toEqual(suspended);
      mkdirSync(folder);
      expect(await d.runtime.orchestrator.resume(project.id, paneId)).toEqual({ kind: "resuming" });
      await host().until("back", () => d.launches(paneId).length === launched + 1 && d.slot(paneId) === "live", 15_000);
      expect(view(d).blocked[paneId]).toBeUndefined();
      expect(d.pane(paneId).idle).toBeUndefined();
      expect(d.pane(paneId).session?.id).toBe(session);
      // Into its own conversation, in its team's folder.
      expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
      expect(d.launches(paneId)[launched]?.cwd).toBe(folder);
    });

    it("stays blocked, keeping its conversation, while the folder is still gone", async () => {
      const d = await open();
      const { project, paneId, session, folder, launched } = await suspendedAt(d);
      rmSync(folder, { recursive: true, force: true });
      const mark = host().tape.length;
      await d.runtime.orchestrator.resume(project.id, paneId);
      await host().until("put back down", () => view(d).blocked[paneId] === folder && putBack(d, paneId), 15_000);
      expect(await d.runtime.orchestrator.resume(project.id, paneId)).toEqual({ kind: "resuming" });
      await host().until("blocked again, and put back down", () => view(d).blocked[paneId] === folder && putBack(d, paneId), 15_000);
      expect(d.pane(paneId).session?.id).toBe(session);
      expect(d.launches(paneId)).toHaveLength(launched);
      // Its folder looked at once for each ask — never again on its own.
      await d.decidedAnew();
      expect(d.cause(paneId)).toBe("suspended");
      expect(probedSince(mark)).toEqual([{ path: folder + "/" }, { path: folder + "/" }]);
    });

    it("puts back down a resume its agent could not plan — once — and serves the next one", async () => {
      const d = await open();
      const { project, paneId, suspended, launched } = await suspendedAt(d);
      d.stub.resumePlanFails = "the plugin cannot open it";
      // The machine's put-back is slow to land: until it does, the pane
      // still reads as rising.
      const landing = host().hold({ heard: '"kind":"markSuspended"' });
      const mark = host().tape.length;
      await d.runtime.orchestrator.resume(project.id, paneId);
      await landing.caught;
      expect(commandsHeard(host(), "preparePlan", mark)).toHaveLength(1);
      landing.release();
      await host().until("its card says why, and it is put back down", () => view(d).wakeFailed[paneId] !== undefined && putBack(d, paneId) && d.decided(), 15_000);
      // No second attempt while it was being put back: what the machine
      // commanded meanwhile the page has heard by now, in its order.
      expect(commandsHeard(host(), "preparePlan", mark)).toHaveLength(1);
      expect(d.stub.plans.filter((plan) => plan.hook === "resume")).toHaveLength(1);
      expect(d.pane(paneId).idle).toEqual(suspended);
      d.stub.resumePlanFails = null;
      expect(await d.runtime.orchestrator.resume(project.id, paneId)).toEqual({ kind: "resuming" });
      await host().until("back", () => d.launches(paneId).length === launched + 1 && d.slot(paneId) === "live", 15_000);
      // Asking again cleared what its card said of the last one.
      expect(view(d).wakeFailed[paneId]).toBeUndefined();
    });

    it("leaves a resume put back down where it rose, its card saying why — not on the tray its person keeps suspended agents on", async () => {
      const d = await open();
      d.updateSettings({ suspendedAgentPlacement: "tray" });
      const { project, paneId, folder } = await suspendedAt(d);
      const tray = () => d.runtime.deckStore.getSnapshot().viewByProject[project.id]?.suspendedTray ?? [];
      expect(tray()).toEqual([paneId]);
      rmSync(folder, { recursive: true, force: true });
      // Resumed from the tray: it leaves the tray as it rises.
      await d.runtime.orchestrator.resume(project.id, paneId);
      await host().until("put back down", () => view(d).blocked[paneId] === folder && putBack(d, paneId), 15_000);
      expect(tray()).toEqual([]);
      // A Suspend the person makes still goes to the tray.
      mkdirSync(folder);
      await d.runtime.orchestrator.resume(project.id, paneId);
      await host().until("back", () => d.slot(paneId) === "live", 15_000);
      expect(await d.runtime.orchestrator.suspend(project.id, paneId)).toEqual({ kind: "suspending" });
      await host().until("on the tray", () => putBack(d, paneId) && tray().includes(paneId), 15_000);
    });

    it("starts fresh a suspended agent whose folder is gone through the machine: what it brings up can be suspended again", async () => {
      const d = await open();
      const { project, team, paneId, session, folder, launched } = await suspendedAt(d);
      rmSync(folder, { recursive: true, force: true });
      await d.runtime.orchestrator.resume(project.id, paneId);
      await host().until("put back down", () => view(d).blocked[paneId] === folder && putBack(d, paneId), 15_000);
      const own = d.pane(paneId).team;
      expect((await d.runtime.orchestrator.startFresh(project.id, paneId)).kind).toBe("refused");
      expect(d.pane(paneId).session?.id).toBe(session);
      expect(view(d).blocked[paneId]).toBe(folder);
      expect(d.launches(paneId)).toHaveLength(launched);
      mkdirSync(folder);
      expect((await d.runtime.orchestrator.startFresh(project.id, paneId)).kind).toBe("accepted");
      await host().until("up fresh, and the machine says so", () => d.launches(paneId).length === launched + 1 && d.slot(paneId) === "live" && d.phase(paneId) === "live", 15_000);
      expect(lastArgs(d, paneId)).not.toContain("--resume");
      expect(d.launches(paneId)[launched]?.cwd).toBe(folder);
      expect(d.pane(paneId).session?.id).not.toBe(session);
      expect(d.pane(paneId).team).toEqual(own);
      expect(d.project().teams?.map((row) => row.id)).toContain(team);
      expect(await d.runtime.orchestrator.suspend(project.id, paneId)).toEqual({ kind: "suspending" });
      await host().until("suspended again", () => putBack(d, paneId) && d.slot(paneId) === "none", 15_000);
    });
  });

  describe("whether an agent would read something sent now", () => {
    it("answers from the same facts the sweep acts on", async () => {
      const { here, there, sleeper, orphan } = await quitAfter(
        host(),
        async (d) => {
          const one = await d.projectUp();
          const running = await d.addAgent({ role: "lead" });
          await d.upAndBound(running);
          const team = d.pane(running).team.teamId;
          const suspended = await d.addAgent({ role: "impl-1", team });
          await d.upAndBound(suspended);
          const lost = await d.addAgent({ role: "reviewer-1", team });
          await d.upAndBound(lost);
          const two = await d.anotherProject("two", host().otherWork);
          const away = await d.addAgent({ role: "lead", project: two });
          const session = await d.upAndBound(away);
          await select(d, one);
          return { one, session, here: running, sleeper: suspended, orphan: lost, there: away };
        },
        (onDisk, { one, session }) => onDisk.includes(`"activeId":"${one.id}"`) && onDisk.includes(session),
        ({ orphan: lost }) => retireOnDisk(host(), lost),
      );
      const d = await open();
      await d.resumeParked(sleeper);
      await d.upAndBound(sleeper);
      await d.deckSaved();
      expect(await d.runtime.orchestrator.suspend(d.project().id, sleeper)).toEqual({ kind: "suspending" });
      await host().until("paused in this session", () => d.phase(sleeper) === "suspended" && d.decided() && d.slot(sleeper) === "none", 15_000);
      await d.resumeParked(here);
      await host().until("the open one rises", () => d.slot(here) === "live" && d.factsTaken(), 15_000);
      expect(reach(d, here)).toEqual({ kind: "running" });
      // The member of a suspended team: the case that started this.
      expect(reach(d, sleeper)).toEqual({ kind: "suspended" });
      expect(reach(d, orphan)).toEqual({ kind: "agent-unavailable" });
      expect(reach(d, there)).toEqual({ kind: "stopped" });
      expect(reach(d, "pane-999")).toBeNull();
    });

    it("does not call an agent's plugin missing before the catalog has loaded", async () => {
      const { orphan } = await quitAfter(
        host(),
        async (d) => ({ orphan: (await d.agentUp()).paneId }),
        (onDisk, { orphan: pane }) => onDisk.includes(`"id":"${pane}"`),
        ({ orphan: lost }) => retireOnDisk(host(), lost),
      );
      // The plugins have not loaded yet: nothing can say the agent is gone.
      const loading = host().hold({ request: "plugin_permissions_resolve" });
      const d = await open({}, { waitForPlugins: false });
      await loading.caught;
      await host().until("the machine sees the pane before the catalog", () => d.decided() && d.cause(orphan) === "catalog", 15_000);
      expect(reach(d, orphan)).toEqual({ kind: "stopped" });
      loading.release();
      await host().until("then it is", () => d.decided() && d.cause(orphan) === "agentUnavailable", 15_000);
      expect(reach(d, orphan)).toEqual({ kind: "agent-unavailable" });
    });
  });

  describe("an archive", () => {
    it("starts nothing in an archived project — not even a resume asked for by name", async () => {
      const d = await open();
      const { two, here, there } = await oneOpen(d);
      // Asked for, it is up — and its seat over — before the archive is
      // asked for; the archive stops it.
      await d.upAndBound(there);
      await host().until("settled", () => d.settled());
      expect((await d.runtime.orchestrator.archive(two)).kind).toBe("accepted");
      await host().until("put away", () => d.runtime.deckStore.getSnapshot().projects.find((project) => project.id === two.id)?.archived?.phase === "archived", 15_000);
      const launched = d.launches(there).length;
      const idle = d.pane(there).idle;
      expect(await d.runtime.orchestrator.resume(two.id, there)).toEqual({ kind: "refused", refusal: { kind: "archived" } });
      expect(d.pane(there).idle).toEqual(idle);
      expect(reach(d, there)).toEqual({ kind: "project-archived" });
      await raisedBeside(d, here);
      expect(d.launches(there)).toHaveLength(launched);
      // No plan is built there again: a plan's delivery arms the folder.
      expect(view(d).specs[there]).toBeUndefined();
    });

    it("reads a running agent down the moment its project is archived, while its process still runs", async () => {
      // An agent slow to stop: the archive's stop takes it down only by the
      // kill, so its process outlives the archive's marker.
      const d = await open({ deaf: true });
      const { project, paneId } = await d.agentUp();
      await host().until("the machine took the facts of the one that rose", () => d.factsTaken(), 15_000);
      expect(reach(d, paneId)).toEqual({ kind: "running" });
      expect((await d.runtime.orchestrator.archive(project)).kind).toBe("accepted");
      await host().until("marked archived", () => d.project().archived !== undefined);
      expect(d.slot(paneId)).toBe("live");
      expect(reach(d, paneId)).toEqual({ kind: "project-archived" });
    });
  });
});
