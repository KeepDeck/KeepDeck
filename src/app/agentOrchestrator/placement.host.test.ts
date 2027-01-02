// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { listWorktrees } from "../../ipc/worktree";
import type { Place } from "../../domain/lifecycle";
import { claimsOn, locationFor } from "../../ipc/lifecycle";
import { callsOf, commandsHeard, useHost } from "../../testing/host/host";
import { deckOnDisk, quitAfter, startDeck, type Deck } from "../../testing/host/deck";
import { STUB_AGENT } from "../../testing/host/stubPlugin";

/**
 * Where a team runs, end to end on the app itself: the project's root, a
 * folder that already exists, or a worktree the machine makes with git —
 * and what a close that deletes it takes with it.
 */
describe("where a team runs, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async () => (deck = await startDeck(host()));
  const firstCwd = (d: Deck, paneId: string) => d.launches(paneId)[0]?.cwd ?? null;
  const git = (cwd: string, ...args: string[]) => execFileSync("git", args, { cwd, encoding: "utf8" }).trim();

  const workFolder = (d: Deck) => {
    const folder = d.project().folders.find(({ path }) => path === host().work);
    if (!folder) throw new Error("the project has no folder at work");
    return folder;
  };

  /** A new worktree of the repository in `work`, its folder picked by path. */
  const treeOfWork = async (d: Deck, place: Place | null = null) => {
    const { source } = await locationFor(d.project().id, place, workFolder(d).id);
    if (!source) throw new Error("the repository in work offers no place");
    return { kind: "new" as const, place, base: null, source };
  };

  it("runs a team in the project's root", async () => {
    const d = await open();
    const { paneId } = await d.agentUp();
    expect(firstCwd(d, paneId)).toBe(host().work);
  });

  it("runs a team in a folder that already exists", async () => {
    const d = await open();
    const folder = join(host().work, "service");
    mkdirSync(folder);
    const paneId = await d.addAgent({ role: "lead", site: { kind: "existing", cwd: folder } });
    await d.upAndBound(paneId);
    expect(firstCwd(d, paneId)).toBe(folder);
  });

  it("makes a team a worktree of its own, and a disband that deletes it takes the folder and the branch", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.projectUp();
    const paneId = await d.addAgent({ role: "lead", site: await treeOfWork(d) });
    await d.upAndBound(paneId);
    const cwd = firstCwd(d, paneId);
    if (!cwd) throw new Error("the agent started in no folder");
    expect(cwd).not.toBe(host().work);
    const branch = git(cwd, "rev-parse", "--abbrev-ref", "HEAD");
    expect(git(host().work, "worktree", "list")).toContain(cwd);

    const teamId = d.pane(paneId).team.teamId;
    const consent = await d.consentFor({ kind: "disband", project: project.id, team: teamId, consent: { stops: [], folders: [], tickets: [] } }, true);
    expect(consent.folders.map((folder) => folder.path)).toEqual([cwd]);
    const mark = host().tape.length;
    expect((await d.runtime.orchestrator.close({ kind: "team", project, teamId, consent })).kind).toBe("accepted");
    await host().until("the team is gone, and the disband is over", () => d.project().panes.length === 0 && d.over(mark), 15_000);
    expect(existsSync(cwd)).toBe(false);
    expect(git(host().work, "branch", "--list", branch)).toBe("");
  });

  it("keeps each team of a v18 deck in the worktree it ran in, and ties it to a folder only by a receipt", async () => {
    const outside = join(host().trees, "outside");
    const before = join(host().work, "before");
    const outsideTeam = "team-outside";
    const olderLead = "pane-770000000001";
    const boundAt = "2026-12-30T10:00:00.000Z";
    const made = await quitAfter(
      host(),
      async (d) => {
        d.gitRepo();
        const project = await d.projectUp();
        const paneId = await d.addAgent({ role: "lead", site: await treeOfWork(d) });
        return { projectId: project.id, paneId, session: await d.upAndBound(paneId), teamId: d.pane(paneId).team.teamId, cwd: firstCwd(d, paneId) };
      },
      (onDisk, { session }) => onDisk.includes(session),
      ({ projectId }) => {
        mkdirSync(before);
        git(host().work, "worktree", "add", "-q", "-b", "outside", outside);
        // The deck as the last release wrote it: one directory, no folders,
        // and neither a team's source nor a pane's own start.
        const deckFile = join(host().home, "deck.json");
        const { activeId, projects: [project] } = JSON.parse(readFileSync(deckFile, "utf8"));
        const { folders: _folders, ...legacyProject } = project;
        writeFileSync(deckFile, JSON.stringify({
          version: 18, minVersion: 18, activeId,
          workspaces: [{
            ...legacyProject, cwd: host().work,
            teams: [
              ...project.teams.map(({ source: _source, ...team }: Record<string, unknown>) => team),
              { id: outsideTeam, name: "outside", cwd: outside, branch: "outside" },
            ],
            panes: [
              ...project.panes.map(({ start: _start, ...pane }: Record<string, unknown>) => pane),
              { id: olderLead, agentType: STUB_AGENT, team: { teamId: outsideTeam, role: "lead" }, session: { id: "earlier", boundAt } },
            ],
          }],
        }));
        appendFileSync(join(host().home, "journal.jsonl"), JSON.stringify({
          v: 1, e: "bound", wsId: projectId,
          record: { agent: STUB_AGENT, sessionId: "earlier", paneId: olderLead, cwd: before, team: "outside", boundAt },
        }) + "\n");
      },
    );
    const worktrees = git(host().work, "worktree", "list", "--porcelain");
    const saved = () => JSON.parse(deckOnDisk(host())).projects[0];

    const d = await open();
    await host().until("the upgraded deck is up", () => d.settled(), 15_000);
    const upgraded = saved();
    expect(upgraded).toMatchObject({
      id: made.projectId,
      folders: [{ id: "root", path: host().work }],
      teams: [
        { id: made.teamId, cwd: made.cwd, source: { folderId: "root", registration: { checkout: expect.any(String), admin: expect.any(String) } } },
        { id: outsideTeam, cwd: outside, branch: "outside", source: null },
      ],
      panes: [
        { id: made.paneId, start: { kind: "fixed", cwd: made.cwd }, session: { id: made.session } },
        { id: olderLead, start: { kind: "fixed", cwd: before }, session: { id: "earlier" } },
      ],
    });

    const member = await d.memberUp(outsideTeam, "impl-1");
    await d.type(member, "pwd");
    await host().until("the new member says where it runs", () => d.output(member).includes(`stub: cwd ${outside}`), 15_000);
    await d.deckSaved();
    d.dispose();
    deck = null;
    await host().relaunch("quit");

    const again = await open();
    await host().until("the deck is up again", () => again.settled(), 15_000);
    expect(saved().folders).toEqual(upgraded.folders);
    expect(saved().teams).toEqual(upgraded.teams);
    expect(again.pane(member).start).toMatchObject({ kind: "fixed", cwd: outside });
    expect(again.pane(olderLead).start).toMatchObject({ kind: "fixed", cwd: before });
    expect(git(host().work, "worktree", "list", "--porcelain")).toBe(worktrees);
  });

  /** A fork of the agent's conversation onto `team` under `role`, asked. */
  const forkOnto = (d: Deck, project: { id: string }, session: string, team: string, role: string) =>
    d.runtime.orchestrator.forkSession(project.id, { agent: "stub", sessionId: session, cwd: host().work }, { role, team, asker: "agent" });

  for (const ticked of [true, false]) {
    it(`closes a project while a fork onto a team in a worktree is planning: the worktree ${ticked ? "goes, with its branch, as the person ticked" : "stays, unticked"}, nothing left owed`, async () => {
      const d = await open();
      d.gitRepo();
      const { project, paneId, session } = await d.agentUp();
      const path = join(host().trees, "fork-1");
      const team = await d.teamUp("fork", await treeOfWork(d, { path, branch: "kd/ws/fork-1" }));
      // The fork's launch plan is asked of the page.
      const planning = host().hold({ heard: '"kind":"fork"' });
      const mark = host().tape.length;
      const asked = forkOnto(d, project, session, team, "lead").catch((error: unknown) => error);
      await planning.caught;
      const consent = await d.consentFor({ kind: "closeProject", project: project.id, consent: { stops: [], folders: [], tickets: [] } }, ticked);
      expect(consent.stops).toHaveLength(2);
      const closing = d.runtime.orchestrator.close({ kind: "project", project, consent });
      planning.release();
      expect((await closing).kind).toBe("accepted");
      expect(await asked).toMatchObject({ kind: "accepted" });
      await host().until("the project is gone, no agent left", () => d.runtime.deckStore.getSnapshot().projects.length === 0 && d.slot(paneId) === "none", 15_000);
      await host().until("the close and the fork are over", () => d.over(mark), 15_000);
      expect(existsSync(path)).toBe(!ticked);
      expect(git(host().work, "branch", "--list", "kd/ws/fork-1") === "").toBe(ticked);
    });
  }

  it("closes a fork's agent before its launch is up: the fork is taken back, its team and the team's worktree kept, nothing left owed", async () => {
    const d = await open();
    d.gitRepo();
    const { project, session } = await d.agentUp();
    const path = join(host().trees, "fork-1");
    const team = await d.teamUp("fork", await treeOfWork(d, { path, branch: "kd/ws/fork-1" }));
    // The fork's process is not opened yet: it is never bound.
    const starting = host().hold({ request: "pty_open" });
    const mark = host().tape.length;
    const asked = forkOnto(d, project, session, team, "lead");
    await starting.caught;
    const forked = await asked;
    if (forked.kind !== "accepted") throw new Error(`no fork: ${JSON.stringify(forked)}`);
    const fork = forked.minted.panes[0];
    if (!fork) throw new Error("the fork minted no pane");
    const consent = await d.consentFor({ kind: "closeAgent", project: project.id, pane: fork, consent: { stops: [], folders: [], tickets: [] } });
    expect((await d.runtime.orchestrator.close({ kind: "agent", project, paneId: fork, consent })).kind).toBe("accepted");
    starting.release();
    await host().until("the fork's agent is gone", () => !d.project().panes.some((pane) => pane.id === fork), 15_000);
    await host().until("the close and the fork are over", () => d.over(mark), 15_000);
    // An agent's close deletes no folder, and ends no team.
    expect((d.project().teams ?? []).map((candidate) => candidate.id)).toContain(team);
    expect(existsSync(path)).toBe(true);
  });

  it("takes back a fork whose agent never takes up the conversation: all the page held of its pane goes, its team stays", async () => {
    const d = await open();
    const { project, paneId, session } = await d.agentUp();
    d.stub.rejectForks = true;
    const mark = host().tape.length;
    const forked = await forkOnto(d, project, session, d.pane(paneId).team.teamId, "impl-1");
    expect(forked).toMatchObject({ kind: "accepted" });
    await host().until("the fork is taken back whole, and over", () => d.project().panes.length === 1 && (d.project().teams ?? []).length === 1 && d.over(mark), 15_000);
    // Its pane is retired with it, as every pane that leaves is: the plan
    // its hook built, and what its process said, are gone too.
    const fork = d.stub.plans.find((plan) => plan.hook === "fork")?.input.paneId;
    if (!fork) throw new Error("no fork was planned");
    expect(d.holdsPlan(fork)).toBe(false);
    expect(d.runtime.statusTracker.getSnapshot().panes.has(fork)).toBe(false);
  });

  async function removalSelection(d: Deck, path: string) {
    const folder = workFolder(d);
    const row = (await listWorktrees(folder.path)).find((tree) => tree.path === path);
    if (!row?.selection) throw new Error(`no removal selection for ${path}`);
    return { folderId: folder.id, path: row.path, selection: row.selection };
  }

  it("refuses to remove a folder no team holds while its project is being closed", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.projectUp();
    const orphan = join(host().trees, "orphan");
    git(host().work, "worktree", "add", "-q", "-b", "orphan", orphan);
    const file = join(orphan, "note");
    writeFileSync(file, "keep");
    const selection = await removalSelection(d, orphan);
    // The close is under way: the page has not yet heard its project go.
    const removing = host().hold({ heard: '"kind":"removeProject"' });
    const consent = await d.consentFor({ kind: "closeProject", project: project.id, consent: { stops: [], folders: [], tickets: [] } });
    expect((await d.runtime.orchestrator.close({ kind: "project", project, consent })).kind).toBe("accepted");
    await removing.caught;
    expect(await d.runtime.orchestrator.removeUnheld(project, { ...selection, discardDirty: false })).toMatchObject({ kind: "refused", refusal: { kind: "targetLeaving" } });
    removing.release();
    await host().until("the project is gone", () => d.runtime.deckStore.getSnapshot().projects.length === 0, 15_000);
    // Nothing outlived the project to take the folder after it.
    expect(readFileSync(file, "utf8")).toBe("keep");
    await host().until("the folder is free", async () => (await claimsOn(orphan)).length === 0, 15_000);
  });

  it("keeps a folder no team holds that became dirty since its removal was confirmed clean, and says so — and removes it with leave to lose the work", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.projectUp();
    const orphan = join(host().trees, "orphan");
    git(host().work, "worktree", "add", "-q", "-b", "orphan", orphan);
    const selection = await removalSelection(d, orphan);
    // Confirmed as clean; an editor writes into it before the removal runs.
    const work = join(orphan, "draft.txt");
    writeFileSync(work, "unsaved elsewhere");
    const kept = host().tape.length;
    expect(await d.runtime.orchestrator.removeUnheld(project, { ...selection, discardDirty: false })).toMatchObject({ kind: "accepted" });
    await host().until("its removal is said to have failed", () =>
      host().tape.some(({ way, line }) => way === "← host" && line.includes('"kind":"worktreeNotDeleted"') && line.includes(orphan)), 15_000);
    // It ends there: the machine holds the folder against no next ask — its
    // own word, the one the worktrees table reads before it offers Remove —
    // and owes nothing on disk.
    await host().until("its removal is over", () => d.over(kept), 15_000);
    await host().until("nobody holds the folder", async () => (await claimsOn(orphan)).length === 0, 15_000);
    expect(host().journalEmpty()).toBe(true);
    expect(readFileSync(work, "utf8")).toBe("unsaved elsewhere");
    // With the person's leave to lose it, it goes.
    const lost = host().tape.length;
    const dirty = await removalSelection(d, orphan);
    expect((await d.runtime.orchestrator.removeUnheld(project, { ...dirty, discardDirty: true })).kind).toBe("accepted");
    await host().until("it is gone, and its removal is over", () => !existsSync(orphan) && d.over(lost), 15_000);
  });

  const worktrees = () =>
    git(host().work, "worktree", "list", "--porcelain").split("\n").filter((line) => line.startsWith("worktree ")).map((line) => line.slice("worktree ".length));

  /** No worktree or branch of a team is left. Asked once the operations are
   * over, never while waiting for them: git fails to list the worktrees while
   * the last of them is being removed. */
  const expectOnlyTheRepo = () => {
    expect(worktrees()).toHaveLength(1);
    expect(git(host().work, "branch", "--list", "kd/*")).toBe("");
  };

  it("closes a project whose team's place is only recorded: nothing was made, and nothing is left", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.projectUp();
    const site = await treeOfWork(d);
    // The page has not yet said the team's row landed: no worktree is made
    // before the deck holds its place.
    const mark = host().tape.length;
    const landing = host().hold({ request: "lifecycle_applied" });
    const asked = d.addAgent({ role: "lead", site }).catch((error: unknown) => error);
    await landing.caught;
    const consent = await d.consentFor({ kind: "closeProject", project: project.id, consent: { stops: [], folders: [], tickets: [] } }, true);
    expect(consent).toEqual({ stops: [], folders: [], tickets: [] });
    // Let the row land only once the close is taken: landing first, it puts
    // an agent in the project the dialog never showed — asked again.
    expect((await d.runtime.orchestrator.close({ kind: "project", project, consent })).kind).toBe("accepted");
    landing.release();
    await asked;
    await host().until("the project is gone, and the close is over", () => d.runtime.deckStore.getSnapshot().projects.length === 0 && d.over(mark), 15_000);
    expectOnlyTheRepo();
    // Its seating late, its agent was never started.
    expect(commandsHeard(host(), "openPane", mark)).toEqual([]);
    expect(callsOf(host(), "pty_open", mark)).toEqual([]);
  });

  it("closes a project while its team's worktree stands but has not landed: the worktree and its branch go with it", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.projectUp();
    const site = await treeOfWork(d);
    // The worktree is made; the page has not heard the team settle into it.
    const settling = host().hold({ heard: '"kind":"settleTeam"' });
    const mark = host().tape.length;
    const asked = d.addAgent({ role: "lead", site }).catch((error: unknown) => error);
    await settling.caught;
    const made = worktrees();
    expect(made).toHaveLength(2);
    // The machine made it, so it knows the folder: offered as one, not as a
    // creation still out.
    const consent = await d.consentFor({ kind: "closeProject", project: project.id, consent: { stops: [], folders: [], tickets: [] } }, true);
    expect(consent.folders.map((folder) => folder.path)).toEqual([made[1]]);
    expect(consent.tickets).toEqual([]);
    expect((await d.runtime.orchestrator.close({ kind: "project", project, consent })).kind).toBe("accepted");
    settling.release();
    await asked;
    await host().until("the project is gone, and the close is over", () => d.runtime.deckStore.getSnapshot().projects.length === 0 && d.over(mark), 15_000);
    expectOnlyTheRepo();
  });
});
