// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { DECK_STATE_VERSION } from "../../domain/migrations/migrations";
import { locationFor } from "../../ipc/lifecycle";
import { startDeck, type Deck } from "../../testing/host/deck";
import { useHost } from "../../testing/host/host";
import { flushed } from "../../testing/host/stage";
import { STUB_AGENT } from "../../testing/host/stubPlugin";

describe("team target", () => {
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

    const shown = await first.runtime.previewTeamTarget(workspace, "kernel", main);
    if (shown.kind !== "ready") throw new Error("no choice to confirm");
    const create = (share: boolean) => first.runtime.orchestrator.createTeam({
      workspace, name: "shared", site: { kind: "checked", checked: shown.checked, users: shown.users, share },
    });
    expect(await create(false)).toMatchObject({ kind: "refused" });
    expect(first.workspace().teams).toHaveLength(1);
    const shared = await create(true);
    if (shared.kind !== "accepted") throw new Error(JSON.stringify(shared));
    const occupant = { workspace: "ws-1", team: shared.minted.team, user: { kind: "team", path: sources, team: shared.minted.team } };

    first.dispose();
    deck = undefined;
    await h.relaunch("quit", () => appendFileSync(journal, "{torn"));
    const partial = deck = await startDeck(h, { unbound: true });
    await h.until("the workspace with partial history is published", () => partial.decided());
    expect(await partial.runtime.previewTeamTarget(partial.workspace(), "kernel", linked)).toEqual({
      kind: "usageUnknown", users: [],
    });
    expect(await partial.runtime.previewTeamTarget(partial.workspace(), "kernel", main, team)).toMatchObject({
      kind: "usageUnknown", users: [occupant, session("ws-1", "lead", null, alias), legacy, session("ws-2", "lead", null)],
    });
  });

  it("checks Git at write time and runs the lead in k0 before and after restart", async () => {
    const h = host();
    const kernel = join(h.work, "kernel");
    const k0 = join(h.work, "k0");
    const uart = join(h.trees, "uart");
    init(kernel, "kernel-main");
    init(k0, "review");
    git(kernel, "worktree", "add", "-q", "--detach", uart);
    const commit = (cwd: string) => git(cwd, "-c", "user.name=kd", "-c", "user.email=kd@localhost", "commit", "-q", "--allow-empty", "-m", "next");
    const old = { id: "team-1", name: "kernel", cwd: kernel, target: { kind: "main", folderId: "kernel" } };
    const deckFile = join(h.home, "deck.json");
    writeFileSync(deckFile, JSON.stringify({
      version: 19, minVersion: 19, activeId: "ws-1",
      workspaces: [{
        id: "ws-1", name: "Mi Pad", cwd: kernel, worktreeBaseDir: null,
        folders: [{ id: "kernel", path: kernel }, { id: "k0", path: k0 }], teams: [old], panes: [],
      }],
    }));
    const first = deck = await startDeck(h);
    await h.until("both folders are published", () => first.decided());
    const workspace = first.workspace();
    const member = { pane: { agentType: STUB_AGENT }, role: "lead", asker: "agent" } as const;
    const linked = { kind: "linked", path: uart } as const;
    const select = async (folder: string, target: typeof linked | { kind: "main" }) => {
      const shown = await first.runtime.previewTeamTarget(workspace, folder, target);
      if (shown.kind !== "ready") throw new Error(JSON.stringify(shown));
      return { kind: "checked", checked: shown.checked, users: shown.users, share: false } as const;
    };
    const site = await select("kernel", linked);
    const begin = h.hold({ request: "lifecycle_begin_detach" });
    const stale = first.runtime.orchestrator.createTeam({ workspace, name: "uart", site, member });
    await begin.caught;
    commit(uart);
    begin.release();
    expect(await stale).toMatchObject({ kind: "refused" });
    expect(first.workspace().teams).toHaveLength(1);
    expect(first.workspace().panes).toEqual([]);

    const uartTeam = await first.runtime.orchestrator.createTeam({ workspace, name: "uart", site: await select("kernel", linked) });
    expect(uartTeam.kind).toBe("accepted");
    const main = await select("k0", { kind: "main" });
    commit(k0);
    const made = await first.runtime.orchestrator.createTeam({ workspace, name: "review", site: main, member });
    if (made.kind !== "accepted") throw new Error(JSON.stringify(made));
    const pane = made.minted.panes[0];
    const checkCwd = async (d: Deck) => {
      await d.upAndBound(pane);
      await d.type(pane, "pwd");
      await h.until("the stub runs in k0", () => d.output(pane).includes(`stub: cwd ${k0}`));
    };
    await checkCwd(first);
    await flushed(h, first);
    await first.deckSaved();
    const source = { folderId: "kernel", registration: site.checked.git?.registration };
    const teams = [
      { id: old.id, name: old.name, cwd: old.cwd, source: { folderId: "kernel" } },
      { name: "uart", cwd: uart, source },
      { name: "review", cwd: k0, branch: "review", source: { folderId: "k0" } },
    ];
    expect(JSON.parse(readFileSync(deckFile, "utf8"))).toMatchObject({
      version: DECK_STATE_VERSION, workspaces: [{ teams, panes: [{ id: pane, start: { kind: "fixed", cwd: k0 } }] }],
    });
    first.dispose();
    deck = undefined;
    await h.relaunch("quit");
    const again = deck = await startDeck(h);
    await again.resumeParked(pane);
    await checkCwd(again);
    expect(again.workspace().teams?.find((row) => row.name === "uart")?.source).toMatchObject(source);
  });

  it("makes a worktree from the second repository and lands the team there after a crash", async () => {
    const h = host();
    const kernel = join(h.work, "kernel");
    const k0 = join(h.work, "k0");
    const made = join(h.trees, "k0-review");
    init(kernel, "kernel-main");
    git(kernel, "branch", "review");
    init(k0, "k0-main");
    const refs = (cwd: string) => git(cwd, "for-each-ref", "--format=%(refname) %(objectname)").toString();
    const trees = (cwd: string) => git(cwd, "worktree", "list", "--porcelain").toString();
    const tip = git(k0, "rev-parse", "HEAD").toString().trim();
    const before = [refs(kernel), trees(kernel)];
    const deckFile = join(h.home, "deck.json");
    writeFileSync(deckFile, JSON.stringify({
      version: 19, minVersion: 19, activeId: "ws-1",
      workspaces: [{
        id: "ws-1", name: "Mi Pad", cwd: kernel, worktreeBaseDir: null,
        folders: [{ id: "kernel", path: kernel }, { id: "k0", path: k0 }], teams: [], panes: [],
      }],
    }));
    const first = deck = await startDeck(h);
    await h.until("both folders are published", () => first.decided());
    const workspace = first.workspace();
    const review = { path: made, branch: "review" };
    expect(await locationFor(workspace.id, review, "kernel")).toMatchObject({ held: "disk", source: null });
    const { held, source } = await locationFor(workspace.id, review, "k0");
    if (held || !source) throw new Error(`no place in k0: ${held}`);

    const settling = h.hold({ heard: '"kind":"settleTeam"' });
    const landed = await first.runtime.orchestrator.createTeam({
      workspace, name: "review", site: { kind: "new", place: review, base: null, source },
      member: { pane: { agentType: STUB_AGENT }, role: "lead", asker: "agent" },
    });
    if (landed.kind !== "accepted") throw new Error(JSON.stringify(landed));
    const pane = landed.minted.panes[0];
    await settling.caught;
    await first.deckSaved();
    first.dispose();
    deck = undefined;
    await h.relaunch("crash");

    const again = deck = await startDeck(h);
    await h.until("the team is in its worktree with its member stopped", () => again.decided() && again.cause(pane) === "parked");
    await again.resumeParked(pane);
    await again.upAndBound(pane);
    await again.type(pane, "pwd");
    await h.until("the stub runs in k0's worktree", () => again.output(pane).includes(`stub: cwd ${made}`));
    await flushed(h, again);
    await again.deckSaved();
    expect(JSON.parse(readFileSync(deckFile, "utf8"))).toMatchObject({
      workspaces: [{ teams: [{ name: "review", cwd: made, branch: "review", source: { folderId: "k0", registration: expect.any(Object) } }] }],
    });
    expect(trees(k0).match(/^worktree .*/gm)).toEqual([`worktree ${k0}`, `worktree ${made}`]);
    expect(git(made, "rev-parse", "HEAD", "--abbrev-ref", "HEAD").toString().trim().split("\n")).toEqual([tip, "review"]);
    expect([refs(kernel), trees(kernel)]).toEqual(before);
  });

  it("sends a standing team to a new worktree of another repository across a crash and back to Main, leaving its lead and the old tree", async () => {
    const h = host();
    const kernel = join(h.work, "kernel");
    const k0 = join(h.work, "k0");
    const uart = join(h.trees, "uart");
    const made = join(h.trees, "k0-review");
    init(kernel, "kernel-main");
    git(kernel, "worktree", "add", "-q", "-b", "uart", uart);
    init(k0, "k0-main");
    const trees = (cwd: string) => git(cwd, "worktree", "list", "--porcelain").toString();
    const before = trees(kernel);
    const deckFile = join(h.home, "deck.json");
    writeFileSync(deckFile, JSON.stringify({
      version: 19, minVersion: 19, activeId: "ws-1",
      workspaces: [{
        id: "ws-1", name: "Mi Pad", cwd: kernel, worktreeBaseDir: null,
        folders: [{ id: "kernel", path: kernel }, { id: "k0", path: k0 }], teams: [], panes: [],
      }],
    }));
    const first = deck = await startDeck(h);
    await h.until("both folders are published", () => first.decided());
    const existing = async (d: Deck, folder: string, target: { kind: "main" } | { kind: "linked"; path: string }, team?: string) => {
      const shown = await d.runtime.previewTeamTarget(d.workspace(), folder, target, team);
      if (shown.kind !== "ready") throw new Error(JSON.stringify(shown));
      return { kind: "checked", checked: shown.checked, users: shown.users, share: false } as const;
    };
    const ran = async (d: Deck, pane: string, cwd: string) => {
      await d.upAndBound(pane);
      await d.type(pane, "pwd");
      await h.until(`the stub runs in ${cwd}`, () => d.output(pane).includes(`stub: cwd ${cwd}`));
      // A preview for a team is refused when the machine moves while it is read. Journal lines leaving the deck
      // move its facts, and the save that follows moves the machine again.
      await flushed(h, d);
      await d.saveHandled();
      await h.until("the facts of the saved deck are published", () => d.decided());
    };
    const born = await first.runtime.orchestrator.createTeam({
      workspace: first.workspace(), name: "k0", site: await existing(first, "kernel", { kind: "main" }),
      member: { pane: { agentType: STUB_AGENT }, role: "lead", asker: "agent" },
    });
    if (born.kind !== "accepted" || !born.minted.team) throw new Error(JSON.stringify(born));
    const team = born.minted.team;
    const lead = born.minted.panes[0];
    await ran(first, lead, kernel);
    const change = first.runtime.orchestrator.changeTeamTarget;
    expect((await change(first.workspace(), team, await existing(first, "kernel", { kind: "linked", path: uart }, team))).kind).toBe("accepted");

    await h.until("the team's present target is published", () => first.decided());
    const review = { path: made, branch: "review" };
    const { source, previous } = await locationFor("ws-1", review, "k0", team);
    if (!source) throw new Error("no place in k0");
    expect(previous).toMatchObject({ cwd: uart, branch: "uart" });
    const site = { kind: "new", place: review, base: null, source } as const;
    const moving = h.hold({ heard: '"kind":"moveTeam"' });
    let answered = false;
    const end = () => { answered = true; };
    void change(first.workspace(), team, site, previous).then(end, end);
    await moving.caught;
    expect(answered).toBe(false);
    await first.deckSaved();
    const row = () => JSON.parse(readFileSync(deckFile, "utf8")).workspaces[0].teams[0];
    expect(row()).toMatchObject({ cwd: uart });
    const checkouts = trees(k0);
    expect(checkouts.match(/^worktree .*/gm)).toEqual([`worktree ${k0}`, `worktree ${made}`]);
    first.dispose();
    deck = undefined;
    await h.relaunch("crash");

    const again = deck = await startDeck(h);
    await h.until("the team's new target is saved", () => again.decided() && row().cwd === made);
    expect(row()).toMatchObject({ branch: "review", source: { folderId: "k0", registration: expect.any(Object) } });
    await again.resumeParked(lead);
    await ran(again, lead, kernel);
    await ran(again, await again.addAgent({ role: "impl", team }), made);
    expect([trees(kernel), trees(k0)]).toEqual([before, checkouts]);

    const back = await existing(again, "k0", { kind: "main" }, team);
    expect((await again.runtime.orchestrator.changeTeamTarget(again.workspace(), team, back)).kind).toBe("accepted");
    await again.deckSaved();
    expect(row()).toMatchObject({ cwd: k0, source: { folderId: "k0" } });
    expect(row().source).not.toHaveProperty("registration");
    expect([trees(kernel), trees(k0)]).toEqual([before, checkouts]);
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
    await restored.deckSaved();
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
