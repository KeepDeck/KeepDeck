// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { startDeck, type Deck } from "../../testing/host/deck";
import { useHost } from "../../testing/host/host";
import { flushed } from "../../testing/host/stage";
import { STUB_AGENT } from "../../testing/host/stubPlugin";

describe("team target preview", () => {
  const host = useHost();
  const git = (cwd: string, ...args: string[]) => execFileSync("git", args, {
    cwd, stdio: "pipe", env: { PATH: process.env.PATH, HOME: host().home, GIT_CONFIG_NOSYSTEM: "1" },
  });
  const init = (cwd: string, branch: string) => {
    mkdirSync(cwd);
    git(cwd, "init", "-q", "-b", branch);
    git(cwd, "-c", "user.name=kd", "-c", "user.email=kd@localhost", "commit", "-q", "--allow-empty", "-m", "init");
  };
  let deck: Deck | undefined;
  afterEach(() => {
    deck?.dispose();
    deck = undefined;
  });

  it("keeps the closed Mi Pad lead in kernel while an unoccupied linked checkout stays free", async () => {
    const h = host();
    const kernel = join(h.work, "kernel");
    const sources = join(kernel, "sources");
    const k0 = join(h.work, "k0");
    const notes = join(h.work, "notes");
    const uart = join(h.trees, "uart");
    const alias = join(h.work, "kernel-alias");
    init(kernel, "kernel-main");
    init(k0, "review");
    git(kernel, "worktree", "add", "-q", "-b", "review", uart);
    mkdirSync(sources);
    mkdirSync(notes);
    symlinkSync(kernel, alias);

    const team = "team-1";
    const deckFile = join(h.home, "deck.json");
    const journal = join(h.home, "journal.jsonl");
    writeFileSync(deckFile, JSON.stringify({
      version: 19, minVersion: 19, activeId: "ws-1",
      workspaces: [{
        id: "ws-1", name: "Mi Pad", cwd: sources, worktreeBaseDir: null,
        folders: [{ id: "kernel", path: sources }, { id: "k0", path: k0 }],
        teams: [{ id: team, name: "k0", cwd: k0, target: { kind: "main", folderId: "k0" } }], panes: [],
      }, {
        id: "ws-2", name: "Other", cwd: notes, worktreeBaseDir: null,
        folders: [{ id: "notes", path: notes }], panes: [],
      }],
    }));
    const closed = (wsId: string, sessionId: string, teamId?: string, cwd = kernel) => JSON.stringify({
      v: 1, e: "record", wsId,
      record: { agent: STUB_AGENT, sessionId, cwd, teamId, state: "closed", boundAt: "1", endedAt: "2" },
    });
    const rebound = JSON.stringify({
      v: 1, e: "bound", wsId: "ws-1",
      record: { agent: STUB_AGENT, sessionId: "lead", paneId: "pane-closed", cwd: alias, teamId: team, boundAt: "3" },
    });
    const sealed = JSON.stringify({ v: 1, e: "sealed", wsId: "ws-1", agent: STUB_AGENT, sessionId: "lead", at: "4" });
    writeFileSync(journal, [
      closed("ws-1", "lead", "team-prior", alias),
      closed("ws-1", "legacy"),
      closed("ws-2", "lead", team),
      rebound,
      sealed,
      "",
    ].join("\n"));
    const first = deck = await startDeck(h, { unbound: true });
    await h.until("the saved workspace facts are published", () => first.decided());
    await first.deckSaved();
    const workspace = first.workspace();
    const before = [readFileSync(deckFile), readFileSync(journal), git(kernel, "worktree", "list", "--porcelain")];
    const main = { kind: "main" } as const;
    const linked = { kind: "linked", path: uart } as const;
    const session = (workspace: string, session: string, team: string | null, path = kernel) => ({
      workspace, team,
      user: { kind: "session", path, conversation: { agent: STUB_AGENT, session } },
    });
    const lead = session("ws-1", "lead", team, alias);
    const legacy = session("ws-1", "legacy", null);
    const abroad = session("ws-2", "lead", team);

    expect(await first.runtime.previewTeamTarget(workspace, "kernel", main)).toMatchObject({
      kind: "ready", requiresShare: true, users: [lead, legacy, abroad],
      checked: { cwd: sources, git: { root: kernel, head: { kind: "branch", name: "kernel-main" } } },
    });
    expect(await first.runtime.previewTeamTarget(workspace, "kernel", main, team)).toMatchObject({
      kind: "ready", requiresShare: true, users: [legacy, abroad], checked: { previous: { cwd: k0 } },
    });
    expect(await first.runtime.previewTeamTarget(workspace, "kernel", linked)).toMatchObject({
      kind: "ready", requiresShare: false, users: [],
      checked: { cwd: uart, git: { root: uart, head: { kind: "branch", name: "review" } } },
    });
    expect(await first.runtime.previewTeamTarget(workspace, "k0", linked)).toEqual({
      kind: "refused", refusal: { kind: "folderUnavailable", path: uart },
    });
    expect([readFileSync(deckFile), readFileSync(journal), git(kernel, "worktree", "list", "--porcelain")]).toEqual(before);

    first.dispose();
    deck = undefined;
    await h.relaunch("quit", () => appendFileSync(journal, "{torn"));
    const partial = deck = await startDeck(h, { unbound: true });
    await h.until("the workspace with partial history is published", () => partial.decided());
    expect(await partial.runtime.previewTeamTarget(partial.workspace(), "kernel", linked)).toEqual({
      kind: "usageUnknown", users: [],
    });
    expect(await partial.runtime.previewTeamTarget(partial.workspace(), "kernel", main, team)).toMatchObject({
      kind: "usageUnknown", users: [session("ws-1", "lead", null, alias), legacy, session("ws-2", "lead", null)],
    });
  });

  it("keeps both disputed checkouts uncertain after Close until a new bound", async () => {
    const h = host();
    const kernel = join(h.work, "kernel");
    const k0 = join(h.work, "k0");
    const uart = join(h.trees, "uart");
    const gpio = join(h.trees, "gpio");
    const alias = join(h.work, "uart-alias");
    init(kernel, "kernel-main");
    git(kernel, "worktree", "add", "-q", "-b", "review", uart);
    git(kernel, "worktree", "add", "-q", "-b", "gpio", gpio);
    symlinkSync(uart, alias);
    mkdirSync(k0);

    const old = "team-1";
    const current = "team-2";
    const pane = "pane-1";
    const sessionId = "lead";
    const wsId = "ws-1";
    writeFileSync(join(h.home, "deck.json"), JSON.stringify({
      version: 19, minVersion: 19, activeId: wsId,
      workspaces: [{
        id: wsId, name: "Mi Pad", cwd: kernel, worktreeBaseDir: null,
        folders: [{ id: "kernel", path: kernel }, { id: "k0", path: k0 }],
        teams: [old, current].map(id => ({
          id, name: id, cwd: k0, target: { kind: "main", folderId: "k0" },
        })),
        panes: [{
          id: pane, agentType: STUB_AGENT,
          team: { teamId: current, role: "lead" },
          start: { kind: "fixed", cwd: alias }, session: { id: sessionId, boundAt: "2" },
        }],
      }],
    }));
    const journal = join(h.home, "journal.jsonl");
    writeFileSync(journal, JSON.stringify({
      v: 1, e: "bound", wsId,
      record: { agent: STUB_AGENT, sessionId, paneId: "pane-old", cwd: kernel, teamId: old, boundAt: "1" },
    }) + "\n");

    const restored = deck = await startDeck(h, { unbound: true });
    await h.until("the conflicting panel is restored and parked", () => restored.decided() && restored.cause(pane) === "parked");
    await restored.deckSaved();
    const workspace = restored.workspace();
    const main = () => restored.runtime.previewTeamTarget(workspace, "kernel", { kind: "main" }, old);
    const linked = (path: string) => restored.runtime.previewTeamTarget(workspace, "kernel", { kind: "linked", path }, old);
    const disputed = (path: string) => ({
      kind: "usageUnknown",
      users: [{
        workspace: wsId, team: null,
        user: { kind: "session", path, conversation: { agent: STUB_AGENT, session: sessionId } },
      }],
    });
    const free = { kind: "ready", requiresShare: false, users: [] };
    expect(await main()).toEqual(disputed(kernel));
    expect(await linked(uart)).toMatchObject({
      kind: "usageUnknown", users: [{ workspace: wsId, user: { path: alias } }],
    });
    expect(await linked(gpio)).toMatchObject(free);

    const closing = h.tape.length;
    await restored.closeAgent(pane);
    await restored.deckSaved();
    await h.until("Close has settled and the new facts are published", () => restored.over(closing) && restored.decided());
    expect(await main()).toEqual(disputed(kernel));
    expect(await linked(uart)).toEqual(disputed(alias));
    expect(await linked(gpio)).toMatchObject(free);

    const fresh = await restored.addAgent({ role: "lead", team: current });
    await h.until("the new pane is live", () => restored.slot(fresh) === "live");
    expect(await restored.report(fresh, { type: "session.bound", payload: { sessionId } })).toBe(204);
    expect(await restored.upAndBound(fresh)).toBe(sessionId);
    await flushed(h, restored);
    await h.until("the new binding facts are published", () => restored.decided());
    const stored = readFileSync(journal, "utf8").trimEnd().split("\n").map(line => JSON.parse(line));
    expect(stored).toContainEqual(expect.objectContaining({
      e: "bound", wsId,
      record: expect.objectContaining({ paneId: fresh, sessionId, cwd: k0, teamId: current }),
    }));
    expect(await main()).toMatchObject(free);
    expect(await linked(uart)).toMatchObject(free);
    expect(await linked(gpio)).toMatchObject(free);
  });
});
