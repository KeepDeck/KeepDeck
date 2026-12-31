// @vitest-environment happy-dom
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import { roundTrip, useHost } from "../../testing/host/host";
import { quitAfter, startDeck, type Deck } from "../../testing/host/deck";

/**
 * A workspace edited while the app runs — its name, its folder, its worktree
 * base — end to end on the app itself: the machine places, names and roots
 * what comes after by the edit, not by the workspace as it was made.
 */
describe("a workspace's edits, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async () => (deck = await startDeck(host()));
  const edit = async (d: Deck, ws: WorkspaceRef, patch: Parameters<Deck["runtime"]["orchestrator"]["updateWorkspace"]>[1]) => {
    const source = d.runtime.deckStore.getSnapshot().workspaces.find((candidate) => candidate.instance === ws.instance);
    if (!source) throw new Error("workspace gone");
    const result = await d.runtime.orchestrator.updateWorkspace(source, patch);
    if (result.kind !== "accepted") throw new Error(`the edit was refused: ${JSON.stringify(result)}`);
  };
  /** A team asked for in a new worktree the machine places itself; where
   * it went, and on which branch. */
  const newWorktree = async (d: Deck, ws: WorkspaceRef) => {
    const paneId = await d.addAgent({ role: "lead", workspace: ws, site: { kind: "new", place: null, base: null } });
    await d.upAndBound(paneId);
    const teamId = d.pane(paneId).team.teamId;
    const team = d.runtime.deckStore.getSnapshot().workspaces.flatMap((candidate) => candidate.teams ?? []).find((candidate) => candidate.id === teamId);
    if (team?.location?.kind !== "attached") throw new Error(`no worktree for ${paneId}: ${JSON.stringify(team)}`);
    return { paneId, cwd: team.location.cwd, branch: team.location.branch ?? "" };
  };

  it("places a new team's worktree under a base folder given after the workspace was made", async () => {
    const d = await open();
    d.gitRepo();
    const ws = await d.anotherWorkspace("ws", host().work);
    await edit(d, ws, { worktreeBaseDir: host().trees });
    const { cwd } = await newWorktree(d, ws);
    expect(cwd.startsWith(`${host().trees}/`)).toBe(true);
  });

  it("puts new worktrees under the base folder it was changed to", async () => {
    const d = await open();
    d.gitRepo();
    const ws = await d.workspaceUp();
    const elsewhere = join(host().trees, "elsewhere");
    mkdirSync(elsewhere);
    await edit(d, ws, { worktreeBaseDir: elsewhere });
    const { cwd } = await newWorktree(d, ws);
    expect(cwd.startsWith(`${elsewhere}/`)).toBe(true);
  });

  it("names a new worktree and its branch by the name the workspace was renamed to", async () => {
    const d = await open();
    d.gitRepo();
    const ws = await d.workspaceUp();
    await edit(d, ws, { name: "renamed" });
    const { cwd, branch } = await newWorktree(d, ws);
    expect(cwd).toContain("renamed");
    expect(branch).toContain("renamed");
  });

  it("tells the machine of an edit made while it was still booting, once it has opened", async () => {
    await quitAfter(
      host(),
      async (d) => {
        d.gitRepo();
        return { ws: await d.workspaceUp() };
      },
      (onDisk, { ws }) => onDisk.includes(ws.id),
    );
    // The machine has not opened yet: the page's handshake is on its way.
    const booting = host().hold({ request: "lifecycle_boot_handshake" });
    const d = (deck = await startDeck(host(), {}, { waitForOpen: false, waitForPlugins: false }));
    await booting.caught;
    await host().until("the deck is loaded", () => d.runtime.deckStore.getSnapshot().workspaces.length === 1);
    const ws = d.workspace();
    let confirmed = false;
    const pending = edit(d, ws, { name: "renamed" }).then(() => { confirmed = true; });
    // The page would have told a machine it took for open by now: it waits.
    await roundTrip();
    expect(d.intents().filter((intent) => intent.kind === "editWorkspace")).toEqual([]);
    expect(d.workspace().name).toBe(ws.name);
    const saving = host().hold({ request: "deck_state_save", carrying: "renamed" });
    booting.release();
    await saving.caught;
    await host().until("the stub active", () => d.runtime.plugins.pluginRegistries.agents.list().length > 0);
    const making = newWorktree(d, ws);
    await roundTrip();
    expect(confirmed).toBe(false);
    expect(d.intents().some((intent) => intent.kind === "createTeam")).toBe(false);
    saving.release();
    await pending;
    const { cwd, branch } = await making;
    expect(cwd).toContain("renamed");
    expect(branch).toContain("renamed");
  });

  it("starts the agents of a workspace moved to another folder, while it held nothing, in that folder", async () => {
    const d = await open();
    const ws = await d.workspaceUp();
    const moved = join(host().work, "moved");
    mkdirSync(moved);
    const pending = edit(d, ws, { cwd: moved, name: "  ", mark: " M " });
    const paneId = await d.addAgent({ role: "lead", workspace: ws });
    await pending;
    await d.upAndBound(paneId);
    expect(d.launches(paneId)[0]?.cwd).toBe(moved);
    expect(await d.runtime.orchestrator.updateWorkspace(d.workspace(), { name: "partial", cwd: host().work }))
      .toMatchObject({ kind: "refused", refusal: { kind: "cwdNotEmpty" } });
    d.dispose();
    deck = null;
    await host().relaunch("quit");
    expect((await open()).workspace()).toMatchObject({ id: ws.id, name: "moved", cwd: moved, mark: "M" });
  });
});
