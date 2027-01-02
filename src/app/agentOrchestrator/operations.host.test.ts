// @vitest-environment happy-dom
import { mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { createProjectInstance } from "../../domain/projectInstance";
import { afterMeasuresHeard, callsOf, commandsHeard, commandsHeardById, outcomeOf, roundTrip, useHost } from "../../testing/host/host";
import { startDeck, type Deck } from "../../testing/host/deck";
import { assignmentCommand, assignmentOf, expectAssignment } from "./assignment.test-support";

const lastArgs = (d: Deck, paneId: string) => {
  const launches = d.launches(paneId);
  return launches[launches.length - 1]?.args ?? [];
};
const backUp = (d: Deck, paneId: string, launches: number) => () =>
  d.launches(paneId).length === launches && d.slot(paneId) === "live" && d.pane(paneId).session !== undefined;

/**
 * Each of an agent's operations end to end, on the app itself: the page's
 * doors, the lifecycle machine, the sessions machine, the bridge and a real
 * process in a PTY — the stub agent for a CLI. What the person sees is what
 * is held: where the agent is, whether it runs, which conversation it is in.
 */
describe("an agent's operations on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async () => (deck = await startDeck(host()));
  /** The pane's terminal mount generation: what a remount moves on. */
  const epoch = (d: Deck, paneId: string) => d.runtime.orchestrator.getView().epochs[paneId] ?? 0;

  it("suspends an agent, and resumes it into its own conversation", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    expect(await d.runtime.orchestrator.suspend(project.id, paneId)).toEqual({ kind: "suspending" });
    // Over, as the page reads it before it offers Resume: the machine says
    // the pane is suspended. The deck's marker lands a moment before, while
    // the suspend still holds the pane — a resume then hears «busy».
    await host().until("suspended, its slot empty", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none");
    expect(d.pane(paneId).idle?.reason).toBe("suspended");
    // Its terminal stays mounted: nothing replaces the process in place.
    expect(epoch(d, paneId)).toBe(0);
    await d.runtime.orchestrator.resume(project.id, paneId);
    await host().until("it is back", backUp(d, paneId, 2));
    expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(d.pane(paneId).idle).toBeUndefined();
  });

  it("suspends a team, and brings every member back", async () => {
    const d = await open();
    const { project, paneId: lead } = await d.agentUp();
    const teamId = d.pane(lead).team.teamId;
    const member = await d.memberUp(teamId, "impl-1");
    await d.runtime.orchestrator.suspendTeam(project.id, teamId, [lead, member]);
    await host().until("both are suspended", () => d.settled() && [lead, member].every((paneId) => d.phase(paneId) === "suspended" && d.slot(paneId) === "none"));
    await d.runtime.orchestrator.resumeTeam(project.id, teamId);
    await host().until("both are back", () => backUp(d, lead, 2)() && backUp(d, member, 2)());
  });

  it("archives a project, restores it, and its agent comes back into its conversation when resumed", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    // The confirm's count, as the machine previews it: the one agent it stops.
    expect(await d.preview({ kind: "archive", project: project.id })).toMatchObject({ refusal: null, stops: [paneId] });
    expect((await d.runtime.orchestrator.archive(project)).kind).toBe("accepted");
    // Over, as the machine says it: the deck's marker settles a moment before
    // the archive's entry is off disk, while it still holds the project.
    await host().until("archived and over, its agent down", () => d.project().archived?.phase === "archived" && d.projectPhase() === "archived" && d.slot(paneId) === "none");
    expect((await d.runtime.orchestrator.restore(project)).kind).toBe("accepted");
    // Down as the page shows it and as the machine holds it: suspended both.
    await host().until("restored, the agent still down", () => d.project().archived === undefined && d.projectPhase() === "live" && d.phase(paneId) === "suspended" && d.pane(paneId).idle?.reason === "suspended");
    expect(d.launches(paneId)).toHaveLength(1);
    expect(await d.runtime.orchestrator.resume(project.id, paneId)).toMatchObject({ kind: "resuming" });
    await host().until("it is back", backUp(d, paneId, 2));
    expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
  });

  it("keeps a newly added remote client parked after each Restore until Resume", async () => {
    const d = await open();
    const project = await d.projectUp();
    // The stub plugin launches a local process for this endpoint.
    const paneId = await d.addAgent({ role: "lead", endpoint: "ws://vps:4500" });
    await host().until("the client is up", () => d.slot(paneId) === "live" && d.decided(), 15_000);
    for (const launches of [1, 2]) {
      await d.deckSaved();
      expect(await d.preview({ kind: "archive", project: project.id })).toMatchObject({ refusal: null, stops: [] });
      expect((await d.runtime.orchestrator.archive(project)).kind).toBe("accepted");
      await host().until("archived with the client down", () =>
        d.project().archived?.phase === "archived" && d.projectPhase() === "archived" && d.slot(paneId) === "none");
      expect((await d.runtime.orchestrator.restore(project)).kind).toBe("accepted");
      await host().until("restored and decided", () =>
        d.project().archived === undefined && d.projectPhase() === "live" && d.decided());
      expect(d.phase(paneId)).toBe("live");
      expect(d.pane(paneId).idle).toEqual({ reason: "parked" });
      expect(d.cause(paneId)).toBe("parked");
      expect(d.slot(paneId)).toBe("none");
      expect(d.launches(paneId)).toHaveLength(launches);
      await d.resumeParked(paneId);
      await host().until("the client reconnects", () =>
        d.slot(paneId) === "live" && d.pane(paneId).idle === undefined && d.decided(), 15_000);
      expect(d.launches(paneId)).toHaveLength(launches + 1);
    }
  });

  it("archives a project whose plantings would not come out: put away owing that, restored over it, and its agent resumed", async () => {
    const d = await open();
    const { project, paneId } = await d.agentUp();
    // A record of the plantings that will not read: nothing can be taken
    // back from any folder while it stands.
    mkdirSync(join(host().home, "cwd-arms"), { recursive: true });
    writeFileSync(join(host().home, "cwd-arms", "ws-unreadable.json"), "not json");
    const mark = host().tape.length;
    expect((await d.runtime.orchestrator.archive(project)).kind).toBe("accepted");
    // Put away as the deck shows it — owing its plantings — and as the
    // machine says it: the page offers Restore on that word.
    await host().until(
      "put away, owing its plantings",
      () => d.project().archived?.phase === "archived" && d.project().archived?.warnings?.disarm === true && d.projectPhase() === "archived" && d.slot(paneId) === "none",
      15_000,
    );
    // Its entry stays for the next launch, which tries the plantings again.
    expect(readdirSync(join(host().home, "lifecycle")).filter((name) => name.startsWith("op-"))).toHaveLength(1);

    // The owed archive does not keep the project away: Restore takes it over.
    expect((await d.runtime.orchestrator.restore(project)).kind).toBe("accepted");
    await host().until("restored, the archive and the restore over", () => d.project().archived === undefined && d.projectPhase() === "live" && d.over(mark));
    expect(await d.runtime.orchestrator.resume(project.id, paneId)).toMatchObject({ kind: "resuming" });
    await host().until("it is back", backUp(d, paneId, 2));
  });

  it("restarts an agent fresh, into a new conversation", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    const before = epoch(d, paneId);
    await d.restartReady(paneId);
    expect((await d.runtime.orchestrator.restart(project.id, paneId, "fresh")).kind).toBe("accepted");
    await host().until("a new process, a new conversation", () => backUp(d, paneId, 2)() && d.pane(paneId).session?.id !== session);
    expect(lastArgs(d, paneId)).not.toContain("--resume");
    // Remounted: the remount is what lets the pane's restart card go.
    expect(epoch(d, paneId)).toBeGreaterThan(before);
  });

  it("keeps a fresh restart's old conversation until the machine clears it, its process over — and then it is history", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    // The machine's clearing of the conversation is held on its way.
    const clearing = host().hold({ heard: '"edit":"clearConversation"' });
    await d.restartReady(paneId);
    expect((await d.runtime.orchestrator.restart(project.id, paneId, "fresh")).kind).toBe("accepted");
    await clearing.caught;
    // Taken, its old process on its way out: still in its conversation —
    // nothing but the machine clears it.
    expect(d.pane(paneId).session?.id).toBe(session);
    clearing.release();
    await host().until("a new process, a new conversation", () => backUp(d, paneId, 2)() && d.pane(paneId).session?.id !== session);
    // The old one sealed in the journal: the pane moved on.
    const record = d.runtime.deckStore.getSnapshot().journal.records[project.id]?.find((row) => row.sessionId === session);
    expect(record?.state).toBe("closed");
  });

  it("keeps a fresh restart's new conversation, however late the restart's answer reaches the page", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    await d.restartReady(paneId);
    const answer = host().hold({ reply: "lifecycle_intent" });
    const restarted = d.runtime.orchestrator.restart(project.id, paneId, "fresh");
    await answer.caught;
    await host().until("a new process, a new conversation", () => backUp(d, paneId, 2)() && d.pane(paneId).session?.id !== session);
    const fresh = d.pane(paneId).session?.id;
    answer.release();
    expect((await restarted).kind).toBe("accepted");
    // Whatever the page makes of the answer it has made, and the machine
    // has decided on.
    await roundTrip();
    await d.decidedAnew();
    expect(d.pane(paneId).session?.id).toBe(fresh);
  });

  it("remounts a restarted agent once, when its old process is let go of, and starts the next one once, in a settled window", async () => {
    const d = await open();
    const { project, paneId } = await d.agentUp();
    const mark = host().tape.length;
    // The next process's second measure is held on its way to the page:
    // nothing new starts.
    const measuring = host().hold({ heard: '"pass":{"kind":"after"' });
    const before = epoch(d, paneId);
    await d.restartReady(paneId);
    expect((await d.runtime.orchestrator.restart(project.id, paneId, "fresh")).kind).toBe("accepted");
    // The remount belongs to the letting go, not to the launch: the card is
    // freed with nothing started yet.
    await host().until("let go of and remounted", () => d.slot(paneId) === "none" && epoch(d, paneId) > before);
    await measuring.caught;
    expect(d.launches(paneId)).toHaveLength(1);
    const after = afterMeasuresHeard(host(), mark);
    expect(after).toHaveLength(1);
    // While the measure is on its way, the shell stands in no settled
    // window's view: nothing opens.
    const settled = d.runtime.stageMeasure.current();
    if (settled === null) throw new Error("the stage was never measured");
    d.runtime.stageMeasure.set({ ...settled, n: null });
    const out = host().tape.length;
    measuring.release();
    // The measure held is of a size no longer the pane's: answered stale.
    await host().until("the held measure answered", () => outcomeOf(host(), after[0].id, out) !== undefined);
    expect(outcomeOf(host(), after[0].id, out)).toMatchObject({ kind: "start", result: { kind: "stale" } });
    await host().until("measured again, no size, and the machine waits", () => d.settled());
    expect(callsOf(host(), "pty_open", mark)).toEqual([]);
    // The window settled again: the next one starts, once, with no second
    // remount.
    d.runtime.stageMeasure.set(settled);
    await host().until("then the new one starts", backUp(d, paneId, 2));
    expect(callsOf(host(), "pty_open", mark)).toHaveLength(1);
    expect(epoch(d, paneId)).toBe(before + 1);
  });

  it("restarts an agent into the conversation it was in", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    await d.restartReady(paneId);
    expect((await d.runtime.orchestrator.restart(project.id, paneId, "resume")).kind).toBe("accepted");
    await host().until("a new process", backUp(d, paneId, 2));
    expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
    expect(d.pane(paneId).session?.id).toBe(session);
  });

  it("refuses a restart while preparing a resume and launches the original resume once", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    await d.runtime.orchestrator.suspend(project.id, paneId);
    await host().until("suspended", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none");
    // The person resumes it, and its plan is slow to build…
    const building = host().hold({ request: "bridge_pane_dir" });
    await d.runtime.orchestrator.resume(project.id, paneId);
    await building.caught;
    const before = epoch(d, paneId);
    const result = await d.runtime.orchestrator.restart(project.id, paneId, "resume");
    building.release();
    expect(result).toEqual({ kind: "refused", refusal: { kind: "busy" } });
    await host().until("the original resume finished", () => backUp(d, paneId, 2)() && d.settled(), 15_000);
    expect(epoch(d, paneId)).toBe(before);
    expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
  });

  it("closes an agent: its pane goes, its process with it, and nothing is held for it", async () => {
    const d = await open();
    const { project, paneId } = await d.agentUp();
    const consent = await d.consentFor({ kind: "closeAgent", project: project.id, pane: paneId, consent: { stops: [], folders: [], tickets: [] } });
    expect(consent.stops).toEqual([paneId]);
    expect((await d.runtime.orchestrator.close({ kind: "agent", project, paneId, consent })).kind).toBe("accepted");
    await host().until("the pane is gone", () => !d.project().panes.some((pane) => pane.id === paneId) && d.slot(paneId) === "none");
  });

  it("disbands a team: its members go", async () => {
    const d = await open();
    const { project, paneId: lead } = await d.agentUp();
    const teamId = d.pane(lead).team.teamId;
    const member = await d.memberUp(teamId, "impl-1");
    const consent = await d.consentFor({ kind: "disband", project: project.id, team: teamId, consent: { stops: [], folders: [], tickets: [] } });
    expect((await d.runtime.orchestrator.close({ kind: "team", project, teamId, consent })).kind).toBe("accepted");
    await host().until("the team and its members are gone", () => d.project().panes.length === 0 && [lead, member].every((paneId) => d.slot(paneId) === "none"));
    expect(d.project().teams ?? []).toEqual([]);
  });

  it("closes a project: it goes, its agents with it", async () => {
    const d = await open();
    const { project, paneId } = await d.agentUp();
    const consent = await d.consentFor({ kind: "closeProject", project: project.id, consent: { stops: [], folders: [], tickets: [] } });
    const mark = host().tape.length;
    expect((await d.runtime.orchestrator.close({ kind: "project", project, consent })).kind).toBe("accepted");
    await host().until("the project is gone", () => d.runtime.deckStore.getSnapshot().projects.length === 0 && d.slot(paneId) === "none");
    // All of it done on a default install — artifacts off, tasks on: nothing
    // owed to a next launch.
    await host().until("its close is over", () => d.over(mark));
  });

  it("forks an agent's conversation into a new agent of its team: a new conversation, copied from it", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    const teamId = d.pane(paneId).team.teamId;
    const original = assignmentOf(d, paneId);
    const mark = host().tape.length;
    const forked = await d.runtime.orchestrator.forkSession(project.id, { agent: "stub", sessionId: session, cwd: host().work }, { role: "impl-1", team: teamId, asker: "agent" });
    if (forked.kind !== "accepted") throw new Error(`no fork: ${JSON.stringify(forked)}`);
    const fork = forked.minted.panes[0];
    if (!fork) throw new Error("the fork minted no pane");
    const conversation = await d.upAndBound(fork);
    expect(conversation).not.toBe(session);
    expect(lastArgs(d, fork)).toEqual(expect.arrayContaining(["--fork", session]));
    const assignmentUuid = expectAssignment(d, fork, teamId, "impl-1");
    expect(assignmentUuid).not.toBe(original);
    expect(assignmentCommand(commandsHeard(host(), "addPane", mark), fork)).toMatchObject({ pane: fork, team: teamId, assignmentUuid });
    // The agent it was copied from runs on, in its own conversation.
    expect(d.pane(paneId).team.assignmentUuid).toBe(original);
    expect(d.slot(paneId)).toBe("live");
    expect(d.pane(paneId).session?.id).toBe(session);
    await host().until("the fork is over", () => d.settled());
  });

  it("refuses a fresh restart during a fork and lets its first launch finish once", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    const teamId = d.pane(paneId).team.teamId;
    // Hold the fork before its first process opens.
    const starting = host().hold({ request: "pty_open" });
    const mark = host().tape.length;
    const forked = await d.runtime.orchestrator.forkSession(project.id, { agent: "stub", sessionId: session, cwd: host().work }, { role: "impl-1", team: teamId, asker: "agent" });
    if (forked.kind !== "accepted") throw new Error(`no fork: ${JSON.stringify(forked)}`);
    const fork = forked.minted.panes[0];
    if (!fork) throw new Error("the fork minted no pane");
    await starting.caught;
    const result = await d.runtime.orchestrator.restart(project.id, fork, "fresh");
    starting.release();
    expect(result).toEqual({ kind: "refused", refusal: { kind: "busy" } });
    await d.upAndBound(fork);
    await host().until("the fork is over", () => d.over(mark), 15_000);
    expect(d.launches(fork)).toHaveLength(1);
    // Nothing refuses a close of it afterwards.
    await d.closeAgent(fork);
  });

  it("asks nothing for a reference that outlived its project — a slot used again since", async () => {
    const d = await open();
    const { project, paneId } = await d.agentUp();
    const stale = { id: project.id, instance: createProjectInstance() };
    const asked = host().tape.filter(({ line }) => line.includes('"cmd":"lifecycle_intent"')).length;
    const answers = await Promise.all([
      d.runtime.orchestrator.close({ kind: "project", project: stale, consent: { stops: [], folders: [], tickets: [] } }),
      d.runtime.orchestrator.close({ kind: "agent", project: stale, paneId, consent: { stops: [paneId], folders: [], tickets: [] } }),
      d.runtime.orchestrator.archive(stale),
      d.runtime.orchestrator.restore(stale),
    ]);
    for (const answer of answers) expect(answer).toEqual({ kind: "refused", refusal: { kind: "notFound" } });
    expect(host().tape.filter(({ line }) => line.includes('"cmd":"lifecycle_intent"'))).toHaveLength(asked);
    expect(d.project().panes.map((pane) => pane.id)).toEqual([paneId]);
    // The project's own reference still reaches it.
    expect(await d.runtime.orchestrator.archive(project)).toMatchObject({ kind: "accepted" });
  });

  it("puts an agent back down and says why when the resume the person asked for cannot be built", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    await d.runtime.orchestrator.suspend(project.id, paneId);
    await host().until("suspended", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none");
    d.stub.resumePlanFails = "the agent's plugin is gone";
    await d.runtime.orchestrator.resume(project.id, paneId);
    // A resume the person asked for never comes up as another conversation:
    // no process, the agent down where it was, its card saying why.
    // Put back down by the machine, whose flag the suspension is.
    await host().until("its card says why, and it is put back", () =>
      (d.runtime.orchestrator.getView().wakeFailed[paneId] ?? "").includes("the agent's plugin is gone") &&
      d.phase(paneId) === "suspended" && d.pane(paneId).idle?.reason === "suspended");
    expect(d.launches(paneId)).toHaveLength(1);
    expect(d.pane(paneId).session?.id).toBe(session);
  });

  it("resumes an agent once though the page's answer to its open is lost on the way: it is sent again until the machine has it", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    await d.runtime.orchestrator.suspend(project.id, paneId);
    await host().until("suspended", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none");
    const mark = host().tape.length;
    // The open reaches the page only once every answer to the machine
    // fails on its way.
    const opening = host().hold({ heard: '"kind":"openPane"' });
    expect(await d.runtime.orchestrator.resume(project.id, paneId)).toMatchObject({ kind: "resuming" });
    await opening.caught;
    const [opened] = commandsHeardById(host(), "openPane", mark);
    const restore = host().fail("lifecycle_applied");
    const lostAt = host().tape.length;
    const lost = () => host().tape.slice(lostAt).filter(({ line }) => line.includes('"cmd":"lifecycle_applied","failed"')).length;
    opening.release();
    await host().until("opened, its answer lost on the way", () => d.launches(paneId).length === 2 && lost() > 0, 15_000);
    // Nothing of the open's answer reached the machine.
    expect(outcomeOf(host(), opened.id, lostAt)).toBeUndefined();
    restore();
    await host().until("back in its conversation", backUp(d, paneId, 2), 15_000);
    await host().until("settled", () => d.settled());
    // The open's answer, sent again; the open itself, once.
    expect(outcomeOf(host(), opened.id, lostAt)).toMatchObject({ kind: "start", result: { kind: "handedOff" } });
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(commandsHeard(host(), "openPane", mark)).toHaveLength(1);
    expect(callsOf(host(), "pty_open", mark)).toHaveLength(1);
  });

  it("measures a size the host refused again only once a fact it waits on moves — never in a loop", async () => {
    const d = await open();
    const { project, paneId } = await d.agentUp();
    await d.runtime.orchestrator.suspend(project.id, paneId);
    await host().until("suspended", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none");
    const measures = () => host().tape.filter(({ line }) => line.includes('"cmd":"arrangement_tile"')).length;
    const before = measures();
    const restore = host().fail("arrangement_tile");
    await d.runtime.orchestrator.resume(project.id, paneId);
    // The machine's part is over at once; the page's measure of the size
    // is what the broken IPC fails, and the machine waits on it.
    await host().until("the resume is over, and its size was measured", () => d.phase(paneId) === "live" && d.settled() && measures() > before, 15_000);
    // A machine that measured again as fast as it fails would always have
    // the next measure out.
    await host().until("the machine waits on the size", () => d.decided() && d.cause(paneId) === "size", 15_000);
    // Measured again once per move of what the size waits on, not as fast
    // as it fails.
    expect(measures() - before).toBeLessThan(10);
    expect(d.slot(paneId)).toBe("none");
    restore();
    // The stage moves: measured again, and it comes up.
    const settled = d.runtime.stageMeasure.current();
    if (settled === null) throw new Error("the stage was never measured");
    d.runtime.stageMeasure.set({ ...settled, area: { width: settled.area.width + 40, height: settled.area.height } });
    await host().until("it is back", () => d.slot(paneId) === "live");
  });

  it("leaves an agent that ended by itself on its exit card, starting nothing", async () => {
    const d = await open();
    const { paneId } = await d.agentUp();
    await d.type(paneId, "exit 3");
    await host().until("its process ended", () => d.slot(paneId) === "exited");
    // The control: a member raised after it ended goes through every step a
    // start of this one would have — the passes, its plan, its lease, its
    // open. Once that member runs, a start of this one would have gone out.
    await d.memberUp(d.pane(paneId).team.teamId, "impl-1");
    expect(d.launches(paneId)).toHaveLength(1);
    expect(d.slot(paneId)).toBe("exited");
  });

  it("suspends an agent while its process is starting, and it comes back when resumed", async () => {
    const d = await open();
    const project = await d.projectUp();
    const starting = host().hold({ request: "pty_open" });
    const paneId = await d.addAgent({ role: "lead" });
    await starting.caught;
    // Until the pane is on disk and its team is made, the machine refuses a suspend as busy.
    await host().until("a suspend is allowed", () => d.runtime.orchestrator.canSuspend(paneId));
    expect(await d.runtime.orchestrator.suspend(project.id, paneId)).toEqual({ kind: "suspending" });
    starting.release();
    await host().until("suspended, its slot empty", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none");
    await d.runtime.orchestrator.resume(project.id, paneId);
    await host().until("it is up", () => d.slot(paneId) === "live" && d.pane(paneId).session !== undefined);
  });
});

/** An agent that never stops by itself: only the kill ends it, once the
 * grace is over. */
describe("an agent that ignores the polite stop, on the host", () => {
  const host = useHost({ stopGraceMs: 500 });
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async () => (deck = await startDeck(host()));

  it("restarts an agent that ignores the polite stop: the new process starts once the old one is killed", async () => {
    const d = await open();
    d.stub.deaf = true;
    const { project, paneId, session } = await d.agentUp();
    d.stub.deaf = false;
    await d.restartReady(paneId);
    expect((await d.runtime.orchestrator.restart(project.id, paneId, "resume")).kind).toBe("accepted");
    await host().until("a new process", backUp(d, paneId, 2), 15_000);
    expect(lastArgs(d, paneId)).toEqual(expect.arrayContaining(["--resume", session]));
  });

  it("stops an agent that ignores the polite stop by the kill, and it comes back when resumed", async () => {
    const d = await open();
    d.stub.deaf = true;
    const { project, paneId } = await d.agentUp();
    await d.runtime.orchestrator.suspend(project.id, paneId);
    await host().until("killed, and suspended", () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none", 15_000);
    await d.runtime.orchestrator.resume(project.id, paneId);
    await host().until("it is back", backUp(d, paneId, 2));
  });
});
