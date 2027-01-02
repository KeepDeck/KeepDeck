// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { roundTrip, useHost, type Ending } from "../../testing/host/host";
import { startDeck, type Deck } from "../../testing/host/deck";
import { flushed } from "../../testing/host/stage";

/**
 * The app ended and launched again on the same home, end to end: quit as
 * the person quits it, or crashed in the middle of an operation. What the
 * next launch finds — the deck it saved, the machine's journal, the folders
 * on disk — is all it has, and the person sees it whole.
 */
describe("the app launched again on the same home", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async () => (deck = await startDeck(host()));
  /** End the app and its page as `how` says, and open both again. */
  const again = async (how: Ending) => {
    deck?.dispose();
    deck = null;
    await host().relaunch(how);
    return open();
  };
  const git = (cwd: string, ...args: string[]) => execFileSync("git", args, { cwd, encoding: "utf8" }).trim();
  const worktrees = () =>
    git(host().work, "worktree", "list", "--porcelain")
      .split("\n")
      .filter((line) => line.startsWith("worktree "))
      .map((line) => line.slice("worktree ".length));
  const lastLaunch = (d: Deck, paneId: string) => {
    const launches = d.launches(paneId);
    return launches[launches.length - 1];
  };

  for (const [how, paused] of [["quit", false], ["crash", false], ["crash", true]] as const) {
    it(`after a ${how}${paused ? " during suspension" : ""}, the agent waits for Resume and returns to its own conversation`, async () => {
      const first = await open();
      const { project, paneId, session } = await first.agentUp();
      if (paused) {
        expect(await first.runtime.orchestrator.suspend(project.id, paneId)).toEqual({ kind: "suspending" });
        await host().until("the pause is settled", () =>
          first.phase(paneId) === "suspended" && first.settled() && first.slot(paneId) === "none", 15_000);
        await first.deckSaved();
      }
      // A crash takes what was not yet saved with it: the conversation is
      // the deck's once the deck on disk names it.
      await host().until("its conversation is on disk", () => readFileSync(join(host().home, "deck.json"), "utf8").includes(session));
      const d = await again(how);
      await host().until("the restored agent is parked", () => d.decided() && d.cause(paneId) === "parked", 15_000);
      expect(d.pane(paneId).idle).toEqual({ reason: "parked" });
      expect(d.launches(paneId)).toHaveLength(1);
      expect(d.pane(paneId).session?.id).toBe(session);
      await d.resumeParked(paneId);
      await host().until("it rose again", () => d.launches(paneId).length === 2 && d.slot(paneId) === "live" && d.pane(paneId).session?.id === session, 15_000);
      expect(lastLaunch(d, paneId)?.args).toEqual(expect.arrayContaining(["--resume", session]));
    });
  }

  it("waits for the saved team directory, then uses it for members and Fresh while Resume keeps the old session's directory", async () => {
    const h = host();
    const kernel = join(h.work, "kernel");
    const k0 = join(h.work, "k0");
    const folders = [join(h.work, "notes"), kernel, k0];
    for (const folder of folders) mkdirSync(folder);
    const first = await open();
    const made = await first.runtime.orchestrator.createProject({ name: "Mi Pad", folders, worktreeBaseDir: null });
    expect(made.kind).toBe("accepted");
    await h.until("the folders are published", () => first.decided() && first.runtime.deckStore.getSnapshot().projects.length === 1);
    const project = first.project();
    const ran = async (d: Deck, pane: string, cwd: string) => {
      const session = await d.upAndBound(pane);
      const reports = () => d.output(pane).split("\n").filter(line => line === `stub: cwd ${cwd}`).length;
      const before = reports();
      await d.type(pane, "pwd");
      await h.until(`the stub reports ${cwd}`, () => reports() > before);
      await flushed(h, d);
      return session;
    };
    const lead = await first.addAgent({ role: "lead", site: { kind: "existing", cwd: kernel } });
    const original = await ran(first, lead, kernel);
    const team = first.pane(lead).team.teamId;
    const records = (d: Deck) => d.runtime.deckStore.getSnapshot().journal.records[project.id];
    const history = (d: Deck) => records(d).map(({ sessionId, cwd }) => [sessionId, cwd]).sort();
    const before = structuredClone(records(first));
    expect(before).toMatchObject([{ sessionId: original, cwd: kernel }]);
    await first.deckSaved();
    const folder = project.folders.find(row => row.path === k0);
    if (!folder) throw new Error("k0 missing");
    const shown = await first.runtime.previewTeamTarget(first.project(), folder.id, { kind: "main" }, team);
    if (shown.kind !== "ready") throw new Error(JSON.stringify(shown));
    const saving = h.hold({ request: "deck_state_save" });
    const moving = first.runtime.orchestrator.changeTeamTarget(project, team, {
      kind: "checked", checked: shown.checked, users: shown.users, share: false,
    });
    await saving.caught;
    const joining = first.addAgent({ role: "impl", team });
    await roundTrip();
    expect(first.intents().some(intent => intent.kind === "seat")).toBe(false);
    expect(first.project().panes).toHaveLength(1);
    saving.release();
    expect((await moving).kind).toBe("accepted");
    const member = await ran(first, await joining, k0);
    expect(member).not.toBe(original);
    const both = [[original, kernel], [member, k0]].sort();
    expect(history(first)).toEqual(both);
    expect(records(first)?.filter(row => row.sessionId === original)).toEqual(before);
    await first.deckSaved();

    const d = await again("quit");
    await d.resumeParked(lead);
    expect(await ran(d, lead, kernel)).toBe(original);
    expect(history(d)).toEqual(both);
    await d.restartReady(lead);
    expect((await d.runtime.orchestrator.restart(project.id, lead, "fresh")).kind).toBe("accepted");
    await h.until("the restarted lead gets a new process", () => d.launches(lead).length === 3 && d.slot(lead) === "live");
    const fresh = await ran(d, lead, k0);
    expect([original, member]).not.toContain(fresh);
    expect(history(d)).toEqual([...both, [fresh, k0]].sort());
    expect(records(d).find(row => row.sessionId === original)?.state).toBe("closed");
  });

  it("crashed once a team's worktree was made but before the team landed in it: the next launch lands it there", async () => {
    const first = await open();
    first.gitRepo();
    await first.projectUp();
    const settling = host().hold({ heard: '"kind":"settleTeam"' });
    const paneId = await first.addAgent({ role: "lead", site: { kind: "new", place: null, base: null } });
    await settling.caught;
    const made = worktrees()[1];
    if (!made) throw new Error("no worktree was made");

    await first.deckSaved();
    const d = await again("crash");
    await host().until("the worktree is ready with its member stopped", () => d.decided() && d.cause(paneId) === "parked", 15_000);
    expect(d.launches(paneId)).toEqual([]);
    await d.resumeParked(paneId);
    await host().until("the team landed in its worktree, its agent up there", () => d.slot(paneId) === "live" && lastLaunch(d, paneId)?.cwd === made, 15_000);
    expect(worktrees()).toEqual([host().work, made]);
  });

  it("crashed in the middle of a project's close: the next launch finishes it, its worktree and branch deleted", async () => {
    const first = await open();
    first.gitRepo();
    const project = await first.projectUp();
    const paneId = await first.addAgent({ role: "lead", site: { kind: "new", place: null, base: null } });
    await first.upAndBound(paneId);
    const made = worktrees()[1];
    if (!made) throw new Error("no worktree was made");
    const branch = git(made, "rev-parse", "--abbrev-ref", "HEAD");

    // The close is taken and on disk; the page has not yet heard its
    // project go.
    const removing = host().hold({ heard: '"kind":"removeProject"' });
    const consent = await first.consentFor({ kind: "closeProject", project: project.id, consent: { stops: [], folders: [], tickets: [] } }, true);
    const mark = host().tape.length;
    const closed = await first.runtime.orchestrator.close({ kind: "project", project, consent });
    if (closed.kind !== "accepted") throw new Error(`no close: ${JSON.stringify(closed)}`);
    await removing.caught;

    const d = await again("crash");
    await host().until("the next launch took the close up again", () => d.restored()?.includes(closed.op) === true);
    await host().until("the project is gone, and the close is over", () => d.runtime.deckStore.getSnapshot().projects.length === 0 && d.over(mark), 15_000);
    expect(existsSync(made)).toBe(false);
    expect(git(host().work, "branch", "--list", branch)).toBe("");
    expect(d.launches(paneId)).toHaveLength(1);
  });
});
