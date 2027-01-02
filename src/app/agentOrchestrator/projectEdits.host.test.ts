// @vitest-environment happy-dom
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { ProjectRef } from "../../domain/projectInstance";
import { roundTrip, useHost } from "../../testing/host/host";
import { quitAfter, startDeck, type Deck } from "../../testing/host/deck";

/**
 * A project edited while the app runs — its name, its worktree
 * base — end to end on the app itself: the machine places, names and roots
 * what comes after by the edit, not by the project as it was made.
 */
describe("a project's edits, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async () => (deck = await startDeck(host()));
  const edit = async (d: Deck, project: ProjectRef, patch: Parameters<Deck["runtime"]["orchestrator"]["updateProject"]>[1]) => {
    const source = d.runtime.deckStore.getSnapshot().projects.find((candidate) => candidate.instance === project.instance);
    if (!source) throw new Error("project gone");
    const result = await d.runtime.orchestrator.updateProject(source, patch);
    if (result.kind !== "accepted") throw new Error(`the edit was refused: ${JSON.stringify(result)}`);
  };
  /** A team asked for in a new worktree the machine places itself; where
   * it went, and on which branch. */
  const newWorktree = async (d: Deck, project: ProjectRef) => {
    const paneId = await d.addAgent({ role: "lead", project, site: { kind: "new", place: null, base: null } });
    await d.upAndBound(paneId);
    const teamId = d.pane(paneId).team.teamId;
    const team = d.runtime.deckStore.getSnapshot().projects.flatMap((candidate) => candidate.teams ?? []).find((candidate) => candidate.id === teamId);
    if (team?.location?.kind !== "attached") throw new Error(`no worktree for ${paneId}: ${JSON.stringify(team)}`);
    return { paneId, cwd: team.location.cwd, branch: team.location.branch ?? "" };
  };

  it("places a new team's worktree under a base folder given after the project was made", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.anotherProject("ws", host().work);
    await edit(d, project, { worktreeBaseDir: host().trees });
    const { cwd } = await newWorktree(d, project);
    expect(cwd.startsWith(`${host().trees}/`)).toBe(true);
  });

  it("puts new worktrees under the base folder it was changed to", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.projectUp();
    const elsewhere = join(host().trees, "elsewhere");
    mkdirSync(elsewhere);
    await edit(d, project, { worktreeBaseDir: elsewhere });
    const { cwd } = await newWorktree(d, project);
    expect(cwd.startsWith(`${elsewhere}/`)).toBe(true);
  });

  it("names a new worktree and its branch by the name the project was renamed to", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.projectUp();
    await edit(d, project, { name: "renamed" });
    const { cwd, branch } = await newWorktree(d, project);
    expect(cwd).toContain("renamed");
    expect(branch).toContain("renamed");
  });

  it("tells the machine of an edit made while it was still booting, once it has opened", async () => {
    await quitAfter(
      host(),
      async (d) => {
        d.gitRepo();
        return { project: await d.projectUp() };
      },
      (onDisk, { project }) => onDisk.includes(project.id),
    );
    // The machine has not opened yet: the page's handshake is on its way.
    const booting = host().hold({ request: "lifecycle_boot_handshake" });
    const d = (deck = await startDeck(host(), {}, { waitForOpen: false, waitForPlugins: false }));
    await booting.caught;
    await host().until("the deck is loaded", () => d.runtime.deckStore.getSnapshot().projects.length === 1);
    const project = d.project();
    let confirmed = false;
    const pending = edit(d, project, { name: "renamed" }).then(() => { confirmed = true; });
    // The page would have told a machine it took for open by now: it waits.
    await roundTrip();
    expect(d.intents().filter((intent) => intent.kind === "editProject")).toEqual([]);
    expect(d.project().name).toBe(project.name);
    const saving = host().hold({ request: "deck_state_save", carrying: "renamed" });
    booting.release();
    await saving.caught;
    await host().until("the stub active", () => d.runtime.plugins.pluginRegistries.agents.list().length > 0);
    const making = newWorktree(d, project);
    await roundTrip();
    expect(confirmed).toBe(false);
    expect(d.intents().some((intent) => intent.kind === "createTeam")).toBe(false);
    saving.release();
    await pending;
    const { cwd, branch } = await making;
    expect(cwd).toContain("renamed");
    expect(branch).toContain("renamed");
  });
});
