// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { tasksIntent, tasksOpen, tasksSearch } from "../../ipc/tasks";
import { startDeck, type Deck } from "../../testing/host/deck";
import { answersTo, useHost } from "../../testing/host/host";
import { flushed } from "../../testing/host/stage";
import { STUB_AGENT } from "../../testing/host/stubPlugin";

describe("project folder usage", () => {
  const host = useHost();
  let deck: Deck | undefined;
  afterEach(() => {
    deck?.dispose();
    deck = undefined;
  });

  it("keeps a board through attaching and detaching its only folder, then archiving and restoring after a restart", async () => {
    const h = host();
    const notes = join(h.trees, "notes");
    const file = join(notes, "draft.txt");
    mkdirSync(notes);
    writeFileSync(file, "A draft");

    const first = deck = await startDeck(h);
    const { ws: other } = await first.agentUp();
    const teams = first.workspace().teams;
    const made = await first.runtime.orchestrator.createWorkspace({ name: "Notes", folders: [], worktreeBaseDir: null });
    if (made.kind !== "accepted" || !made.minted.workspace) throw new Error(JSON.stringify(made));
    const id = made.minted.workspace;
    const project = (page: Deck) => {
      const ws = page.runtime.deckStore.getSnapshot().workspaces.find((row) => row.id === id);
      if (!ws) throw new Error("Missing Notes project");
      return ws;
    };
    expect(first.runtime.deckStore.getSnapshot().activeId).toBe(id);
    expect(project(first).folders).toEqual([]);
    await tasksOpen(id);
    const task = { title: "Finish the notes", assignment: "none" } as const;
    expect(await tasksIntent({ workspace: id }, { kind: "user" }, [], { kind: "create", task, uid: "uid-notes" }))
      .toMatchObject({ kind: "applied", unsaved: null });
    const savedTask = async () => (await tasksSearch(id, task.title)).answer.hits;
    const before = await savedTask();
    expect(before).toHaveLength(1);
    expect(before[0]?.title.map(({ text }) => text).join("")).toBe(task.title);

    const workspace = project(first);
    expect(await first.runtime.orchestrator.addFolder(workspace, notes)).toMatchObject({ kind: "accepted" });
    const [folder] = project(first).folders;
    if (!folder) throw new Error("Missing attached folder");
    expect(folder.path).toBe(notes);
    expect(await first.runtime.orchestrator.detachFolder(workspace, folder.id)).toMatchObject({ kind: "accepted" });
    expect(project(first).folders).toEqual([]);
    expect(readFileSync(file, "utf8")).toBe("A draft");
    expect(first.runtime.deckStore.getSnapshot().workspaces.find((row) => row.id === other.id)?.teams).toEqual(teams);

    expect(await first.runtime.orchestrator.archive(workspace)).toMatchObject({ kind: "accepted" });
    await h.until("Notes is archived", () => project(first).archived !== undefined && first.decided());
    await first.deckSaved();
    first.dispose();
    deck = undefined;
    await h.relaunch("quit");
    const next = deck = await startDeck(h);
    // The quit can leave the archive owing its last steps. This launch finishes them, and Restore is refused until then.
    await h.until("the archive is over and the project is published", () => next.decided() && next.over(0));
    expect(project(next)).toMatchObject({ id, name: "Notes", folders: [], archived: expect.anything() });
    expect(await next.runtime.orchestrator.restore(project(next))).toMatchObject({ kind: "accepted" });
    await h.until("Notes is restored", () => project(next).archived === undefined && next.decided());
    await tasksOpen(id);
    expect(await savedTask()).toEqual(before);
    const ref = project(next);
    const consent = await next.consentFor({ kind: "closeWorkspace", workspace: id, consent: { stops: [], folders: [], tickets: [] } });
    expect(await next.runtime.orchestrator.close({ kind: "workspace", workspace: ref, consent })).toMatchObject({ kind: "accepted" });
    await h.until("Notes is closed", () => !next.runtime.deckStore.getSnapshot().workspaces.some((row) => row.id === id) && next.decided());
  });

  it("keeps a new conversation in its original checkout through close and restart, even after its team moved", async () => {
    const h = host();
    const main = join(h.work, "main");
    mkdirSync(main);
    const kernel = join(h.work, "kernel");
    const k0 = join(h.work, "k0");
    const notes = join(h.work, "notes");
    const alias = join(h.trees, "alias");
    const tree = join(h.trees, "uart");
    mkdirSync(notes);
    for (const [cwd, linked] of [[kernel, tree], [k0, join(h.trees, "other")]]) {
      mkdirSync(cwd);
      const git = (...args: string[]) => execFileSync("git", args, {
        cwd, stdio: "pipe", env: { PATH: process.env.PATH, HOME: h.home, GIT_CONFIG_NOSYSTEM: "1" },
      });
      git("init", "-q", "-b", "main");
      git("-c", "user.name=kd", "-c", "user.email=kd@localhost", "commit", "-q", "--allow-empty", "-m", "init");
      git("worktree", "add", "-q", "-b", "review", linked);
    }
    symlinkSync(tree, alias);
    const pane = "pane-1";
    const team = "team-1";
    const conversation = { agent: STUB_AGENT, session: "shared" };
    const journal = join(h.home, "journal.jsonl");
    writeFileSync(join(h.home, "deck.json"), JSON.stringify({
      version: 19, minVersion: 19, activeId: "ws-1",
      workspaces: [{
        id: "ws-1", name: "Mi Pad", cwd: main, worktreeBaseDir: null,
        folders: [{ id: "main", path: main }, { id: "kernel", path: kernel }, { id: "k0", path: k0 }, { id: "notes", path: notes }],
        teams: [{ id: team, name: "k0", cwd: k0, target: { kind: "main", folderId: "k0" } }],
        panes: [{ id: pane, agentType: STUB_AGENT, team: { teamId: team, role: "lead" }, start: { kind: "fixed", cwd: alias } }],
      }, {
        id: "ws-2", name: "Other", cwd: notes, worktreeBaseDir: null, folders: [{ id: "notes", path: notes }], panes: [],
      }],
    }));
    writeFileSync(journal, JSON.stringify({
      v: 1, e: "record", wsId: "ws-2",
      record: { agent: STUB_AGENT, sessionId: conversation.session, cwd: notes, state: "closed", boundAt: "1", endedAt: "2" },
    }) + "\n");
    const first = deck = await startDeck(h, { unbound: true });
    const workspace = first.workspace();
    await first.resumeParked(pane);
    await h.until("the original checkout is running", () => first.slot(pane) === "live" && first.decided());
    await first.deckSaved();
    const late = h.hold({ reply: "lifecycle_folder_usage" });
    const earlier = first.runtime.folderUsage(workspace, "notes");
    await late.caught;
    expect(answersTo(h, "lifecycle_folder_usage")).toEqual([{ kind: "free" }]);
    const grant = h.hold({ reply: "lifecycle_begin_detach" });
    const removing = first.runtime.orchestrator.detachFolder(workspace, "notes");
    await grant.caught;
    const append = h.hold({ request: "journal_append" });
    await first.report(pane, { type: "session.bound", payload: { sessionId: conversation.session } });
    await append.caught;
    late.release();
    grant.release();
    expect(await earlier).toEqual({ kind: "unknown", users: [] });
    expect((await first.runtime.folderUsage(workspace, "notes")).kind).toBe("unknown");
    append.release();
    expect(await removing).toMatchObject({ kind: "refused" });
    expect(first.workspace().folders).toContainEqual({ id: "notes", path: notes });
    await flushed(h, first);
    await h.until("the new session is published", () => first.decided());
    await first.deckSaved();
    expect(await first.runtime.folderUsage(workspace, "kernel")).toEqual({
      kind: "inUse", users: [{ kind: "pane", pane, team, path: alias, conversation }],
    });
    expect(await first.runtime.folderUsage(workspace, "k0")).toEqual({
      kind: "inUse", users: [{ kind: "team", team, path: k0 }],
    });
    const seal = h.hold({ request: "journal_append" });
    await first.closeAgent(pane);
    await seal.caught;
    expect((await first.runtime.folderUsage(workspace, "kernel")).kind).toBe("unknown");
    seal.release();
    await flushed(h, first);
    await h.until("the close has settled", () => first.decided() && h.journalEmpty());
    await first.deckSaved();
    const users = [{ kind: "session", path: alias, conversation }];
    expect(await first.runtime.folderUsage(workspace, "kernel")).toEqual({ kind: "inUse", users });
    first.dispose();
    deck = undefined;
    await h.relaunch("quit");
    const next = deck = await startDeck(h);
    await h.until("the restored deck is published", () => next.decided());
    expect(await next.runtime.folderUsage(next.workspace(), "kernel")).toEqual({ kind: "inUse", users });
    expect(await next.runtime.folderUsage(next.workspace(), "notes")).toEqual({ kind: "free" });
    expect((await next.runtime.folderUsage(workspace, "notes")).kind).toBe("unknown");
    expect(await next.runtime.orchestrator.detachFolder(workspace, "notes")).toMatchObject({ kind: "refused" });
    expect(await next.runtime.orchestrator.detachFolder(next.workspace(), "kernel")).toMatchObject({
      kind: "refused", refusal: { kind: "locationHeld" },
    });
    next.dispose();
    deck = undefined;
    await h.relaunch("quit", () => appendFileSync(journal, "{torn"));
    const partial = deck = await startDeck(h);
    await h.until("the deck with partial history is published", () => partial.decided());
    expect(await partial.runtime.folderUsage(partial.workspace(), "kernel")).toEqual({ kind: "unknown", users });
    expect(await partial.runtime.folderUsage(partial.workspace(), "notes")).toEqual({ kind: "unknown", users: [] });
    expect(await partial.runtime.orchestrator.detachFolder(partial.workspace(), "notes")).toMatchObject({ kind: "refused" });
  });
});
