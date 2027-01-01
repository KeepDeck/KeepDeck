// FIRST, before anything that reaches the mocked IPC — see testSupport.
import {
  PERSON,
  resetCoreCommandTestState,
  setup,
  twoWorkspaces,
  workspace,
} from "./testSupport";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { handleMcpLine } from "../../domain/mcp";
import { recordOf, recordsOf, stringOf } from "../../testing/values.test-support";
import { bindCommands } from "../mcp/builtinAccess";
import { workspaceArchivedMessage } from "./targets";

beforeEach(() => {
  resetCoreCommandTestState();
});

describe("workspace commands", () => {
  it("tells the agent reading it what each activity means", () => {
    // The description is all an agent has to go on: a lead with a stuck
    // teammate had `activity` in this answer and was never told what it
    // says. Every state the roster can report is named, and what a down
    // agent means for mail.
    const { registry } = setup([workspace({})]);
    const title = registry.list().find((command) => command.id === "workspace.list")?.title ?? "";
    for (const state of ["working", "waiting", "done", "failed", "started", "ready", "starting"]) {
      expect(title).toContain(`\`${state}\``);
    }
    expect(title).toContain("not running");
    expect(title).toContain("mail to it is then refused");
    expect(title).toContain("`team.role` is its address");
    expect(title).toContain("`archived`");
  });

  it("refuses to switch to an archived workspace, naming it — it is restored by the user, not opened", async () => {
    const { registry, deck } = setup([
      workspace({}),
      workspace({ id: "ws-2", name: "old", folders: [{ id: "root", path: "/old" }], archived: { at: "2026-11-16T00:00:00.000Z", phase: "archived" } }),
    ]);
    const result = await registry.execute("workspace.switch", { workspace: "old" }, PERSON);
    expect(result).toEqual({ ok: false, error: { code: "failed", message: workspaceArchivedMessage({ name: "old" }) } });
    expect(deck.selectWorkspace).not.toHaveBeenCalled();
  });

  it("lists an archived workspace as such — still addressable, never hidden", async () => {
    const { registry } = setup([
      workspace({}),
      workspace({ id: "ws-2", name: "old", folders: [{ id: "root", path: "/old" }], archived: { at: "2026-11-16T00:00:00.000Z", phase: "archived" } }),
    ]);
    const result = await registry.execute("workspace.list", {}, PERSON);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(recordsOf(result.value, "workspaces").map((row) => [row.id, row.archived])).toEqual([
      ["ws-1", false],
      ["ws-2", true],
    ]);
  });

  it("never returns a previous project's worktrees under a reused id or an ambiguous name", async () => {
    const { registry, deck, mcpWorktrees } = setup([workspace({}), workspace({ id: "ws-2" })]);
    for (const worktrees of ["", "web"]) {
      expect(await registry.execute("workspace.list", { worktrees }, PERSON)).toMatchObject({ ok: false });
    }
    expect(mcpWorktrees).not.toHaveBeenCalled();
    mcpWorktrees.mockImplementationOnce(async () => {
      deck.workspaces[0] = workspace({});
      return ["/old/worktree"];
    });
    expect(await registry.execute("workspace.list", { worktrees: "ws-1" }, PERSON)).toMatchObject({ ok: false });
  });

  it("lists workspaces with active flag and header titles", async () => {
    const { registry, deck } = setup([
      workspace({ panes: [{ id: "p1", agentType: "claude" }] }),
      workspace({ id: "ws-2", name: "site", folders: [{ id: "site", path: "/site" }] }),
    ]);
    vi.mocked(deck.viewOf).mockImplementation((workspaceId) =>
      workspaceId === "ws-1" ? { select: "p1" } : {},
    );
    const result = await registry.execute("workspace.list", {}, PERSON);
    expect(result.ok).toBe(true);
    if (result.ok)
      expect(result.value).toEqual([
        {
          id: "ws-1",
          name: "web",
          folders: [{ id: "root", path: "/repo" }],
          active: true,
          archived: false,
          // Its agent runs on the workspace's root team, in its own folder.
          teams: [{ id: "root-ws-1", name: "web", status: "ready", cwd: "/repo", branch: null, members: ["p1"] }],
          panes: [
            {
              id: "p1",
              title: "Claude 1",
              agentType: "claude",
              activity: null,
              lastReported: null,
              team: { id: "root-ws-1", name: "web", role: "p1" },
            },
          ],
        },
        {
          id: "ws-2",
          name: "site",
          folders: [{ id: "site", path: "/site" }],
          active: false,
          archived: false,
          teams: [],
          panes: [],
        },
      ]);
  });

  it("lists the teams — where each runs, its state, its members — and each pane's team by id", async () => {
    const { registry } = setup([
      workspace({
        teams: [
          { id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api", branch: "kd/api" } },
          {
            id: "team-2",
            name: "web",
            location: {
              kind: "provisioning",
              intent: { repo: "/repo", path: "/wt/web", branch: "kd/web", index: 2 },
              error: "boom",
            },
          },
        ],
        panes: [
          { id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
          { id: "p2", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" } },
          { id: "p3", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "lead" } },
        ],
      }),
    ]);
    const result = await registry.execute("workspace.list", {}, PERSON);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const [row] = recordsOf(result.value, "workspaces");
    expect(row.teams).toEqual([
      { id: "team-1", name: "api", status: "ready", cwd: "/wt/api", branch: "kd/api", members: ["p1", "p2"] },
      // A create that failed: no directory to name, the branch it was
      // heading for, Retry on offer.
      { id: "team-2", name: "web", status: "failed", cwd: null, branch: "kd/web", members: ["p3"] },
    ]);
    expect(
      recordsOf(row.panes, "panes").map((pane) => pane.team),
    ).toEqual([
      { id: "team-1", name: "api", role: "lead" },
      { id: "team-1", name: "api", role: "impl-1" },
      { id: "team-2", name: "web", role: "lead" },
    ]);
    expect(recordsOf(row.panes, "panes")[0]).not.toHaveProperty("cwd");
  });

  it("omits a pending pane's launch directory while its team provisions a worktree", async () => {
    const { registry } = setup([
      workspace({
        teams: [
          {
            id: "team-1",
            name: "web-1",
            location: {
              kind: "provisioning",
              intent: { repo: "/repo", path: "/wt/web-1", branch: "kd/web/1", index: 1 },
            },
          },
        ],
        panes: [{
          id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" },
          start: { kind: "pending" },
        }],
      }),
    ]);
    const result = await registry.execute("workspace.list", {}, PERSON);
    expect(result.ok).toBe(true);
    if (result.ok) {
      const [row] = recordsOf(result.value, "workspaces");
      const teams = recordsOf(row.teams, "teams");
      const panes = recordsOf(row.panes, "panes");
      expect(teams[0]).toMatchObject({ cwd: null, branch: "kd/web/1" });
      expect(panes[0]).not.toHaveProperty("cwd");
      expect(panes[0]).not.toHaveProperty("branch");
    }
  });

  it("returns a pane's saved launch directory separately from the team's new target through MCP", async () => {
    const root = "/mi-pad/kernel";
    const target = "/trees/k0";
    const teamId = "team-1";
    const { registry } = setup([
      workspace({
        name: "Mi Pad",
        folders: [{ id: "kernel", path: root }, { id: "k0", path: "/mi-pad/k0" }],
        teams: [{
          id: teamId,
          name: "Mi Pad team",
          location: { kind: "attached", cwd: target, branch: "kd/k0" },
        }],
        panes: [
          {
            id: "lead", agentType: "claude", team: { roleId: null, teamId, role: "lead" },
            start: { kind: "fixed", cwd: root },
          },
          {
            id: "member", agentType: "claude", team: { roleId: null, teamId, role: "impl-1" },
            start: { kind: "fixed", cwd: target },
          },
          {
            id: "unresolved", agentType: "claude", team: { roleId: null, teamId, role: "impl-2" },
            session: { id: "old", boundAt: "2026-12-31T09:00:00.000Z" },
            start: { kind: "unresolved", original: { agent: "claude", sessionId: "old", cwd: "/old" } },
          },
        ],
      }),
    ]);
    const reply = await handleMcpLine(
      { bind: (caller) => bindCommands(registry, caller, { id: "lead", workspaceId: "ws-1", label: "Lead" }) },
      () => ({ name: "KeepDeck", version: "0.0.0" }),
      JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "workspace_list" } }),
      { pane: "lead" },
    );
    const line = typeof reply === "function" ? reply() : reply;
    const envelope = recordOf(JSON.parse(stringOf(line, "MCP reply")), "MCP envelope");
    const result = recordOf(envelope.result, "MCP result");
    const [content] = recordsOf(result.content, "MCP content");
    const [row] = recordsOf(JSON.parse(stringOf(content.text, "workspace list")), "workspaces");
    const [lead, member, unresolved] = recordsOf(row.panes, "panes");
    expect(row).not.toHaveProperty("cwd");
    expect(row.folders).toEqual([{ id: "kernel", path: root }, { id: "k0", path: "/mi-pad/k0" }]);
    expect(row.teams).toEqual([
      { id: teamId, name: "Mi Pad team", status: "ready", cwd: target, branch: "kd/k0", members: ["lead", "member", "unresolved"] },
    ]);
    expect(lead).toMatchObject({ id: "lead", cwd: root });
    expect(member).not.toHaveProperty("cwd");
    expect(unresolved).not.toHaveProperty("cwd");
  });

  it("carries what each agent is DOING, so asking a teammate costs nothing", async () => {
    // The deck sees this from outside; a session cannot see it at all. An
    // agent that has to ask "are you done yet?" spends a turn, waits for a
    // reply, and pays for both — so anything the host already knows belongs
    // in the answer it gives for free.
    const { registry, activityOf } = setup([
      workspace({
        panes: [
          { id: "p1", agentType: "claude" },
          { id: "p2", agentType: "claude" },
        ],
      }),
    ]);
    activityOf.mockImplementation((paneId) =>
      paneId === "p1"
        ? { state: "working", since: 500 }
        : { state: "waiting", since: 700, reason: "permission" },
    );
    const result = await registry.execute("workspace.list", {}, PERSON);
    expect(result.ok).toBe(true);
    if (result.ok) {
      const panes = recordsOf(recordsOf(result.value, "workspaces")[0].panes, "panes");
      expect(panes[0].activity).toEqual({ state: "working", since: 500 });
      expect(panes[1].activity).toEqual({
        state: "waiting",
        since: 700,
        reason: "permission",
      });
    }
  });

  it("says when an agent is not running, and why, where it would say what it is doing", async () => {
    // A lead reads here that a teammate's team is suspended before writing
    // to it — the roster said null for it, and so for a pane merely quiet.
    const { registry, activityOf, reachOf } = setup([
      workspace({
        panes: [
          { id: "p1", agentType: "claude" },
          { id: "p2", agentType: "claude" },
          { id: "p3", agentType: "claude" },
        ],
      }),
    ]);
    // A stale report from before the suspend must not read as current.
    activityOf.mockImplementation(() => ({ state: "done", at: 1, interrupted: false }));
    reachOf.mockImplementation((paneId) =>
      paneId === "p1"
        ? { kind: "suspended" }
        : paneId === "p2"
          ? { kind: "starting" }
          : { kind: "running" },
    );
    const result = await registry.execute("workspace.list", {}, PERSON);
    expect(result.ok).toBe(true);
    if (result.ok) {
      const panes = recordsOf(recordsOf(result.value, "workspaces")[0].panes, "panes");
      expect(panes.map((pane) => pane.activity)).toEqual([
        { state: "suspended" },
        { state: "starting" },
        { state: "done", at: 1, interrupted: false },
      ]);
    }
  });

  it("says what each running agent last reported it runs on, in the conversation it is in", async () => {
    // A lead picks who gets a job by this: another pane's, another
    // conversation's or a stopped agent's pair would send it to the wrong one.
    const session = (id: string) => ({ id, boundAt: "2026-12-31T09:00:00.000Z" });
    const { registry, reachOf, paneModels } = setup([
      workspace({
        panes: [
          { id: "p1", agentType: "codex", session: session("now") },
          { id: "p2", agentType: "claude", session: session("own") },
          { id: "p3", agentType: "claude", session: session("kept") },
        ],
      }),
    ]);
    const observedAt = "2026-12-31T09:14:00.000Z";
    paneModels.report("p1", 1, "now", { choice: { id: "sol", effort: "medium" }, observedAt });
    paneModels.report("p1", 1, "left", { choice: { id: "astra" }, observedAt });
    paneModels.report("p2", 1, "own", { choice: { id: "opus" }, observedAt });
    paneModels.report("p3", 1, "kept", { choice: { id: "opus" }, observedAt });
    reachOf.mockImplementation((paneId) => (paneId === "p3" ? { kind: "suspended" } : { kind: "running" }));
    const result = await registry.execute("workspace.list", {}, PERSON);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const panes = recordsOf(recordsOf(result.value, "workspaces")[0].panes, "panes");
    expect(panes.map((pane) => pane.lastReported)).toEqual([
      { model: "id:sol", effort: "medium", observedAt },
      { model: "id:opus", effort: null, observedAt },
      null,
    ]);
  });

  it("reports a pane nothing speaks for as unknown, not as idle", async () => {
    // Provisioning, stopped, or a CLI with no status reporter. Absent
    // information about a live pane, which is a different thing from a pane
    // that has finished — and a lead reading the roster must not confuse
    // them.
    const { registry } = setup([
      workspace({ panes: [{ id: "p1", agentType: "claude" }] }),
    ]);
    const result = await registry.execute("workspace.list", {}, PERSON);
    expect(result.ok).toBe(true);
    if (result.ok) {
      const panes = recordsOf(recordsOf(result.value, "workspaces")[0].panes, "panes");
      expect(panes[0].activity).toBeNull();
    }
  });

  it("resolves the exact active input target without guessing", async () => {
    const { registry, deck } = setup([
      workspace({
        panes: [
          { id: "p1", agentType: "claude" },
          { id: "p2", agentType: "codex" },
        ],
      }),
    ]);
    vi.mocked(deck.viewOf).mockReturnValue({ select: "p2" });

    const selected = await registry.execute("pane.target", {}, PERSON);
    expect(selected).toEqual({
      ok: true,
      value: { workspaceId: "ws-1", paneId: "p2", teamId: "root-ws-1" },
    });

    vi.mocked(deck.viewOf).mockReturnValue({});
    const ambiguous = await registry.execute("pane.target", {}, PERSON);
    expect(ambiguous).toEqual({
      ok: false,
      error: {
        code: "failed",
        message: 'no agent selected in workspace "web"',
      },
    });
  });

  it("switches by case-insensitive name and refuses unknowns", async () => {
    const { registry, deck } = setup([
      workspace({}),
      workspace({ id: "ws-2", name: "site" }),
    ]);
    const ok = await registry.execute("workspace.switch", { workspace: "SITE" }, PERSON);
    expect(ok).toEqual({ ok: true, value: { workspaceId: "ws-2" } });
    expect(deck.selectWorkspace).toHaveBeenCalledWith("ws-2");

    const bad = await registry.execute("workspace.switch", { workspace: "nope" }, PERSON);
    expect(bad.ok).toBe(false);
    if (!bad.ok) expect(bad.error.message).toBe('no workspace "nope"');
  });

  it("refuses a blank workspace instead of reporting a switch that never happened", async () => {
    // The registry accepts "" for a required string — it validates presence and
    // type, and blankness depends on what the argument IS. Read with the
    // OPTIONAL reader, a blank one became "omitted", which resolves to the
    // ACTIVE workspace: the caller got ok and a workspaceId for the workspace it
    // was already in, and nothing said its argument was junk.
    const { registry, deck } = setup(twoWorkspaces());

    const blank = await registry.execute("workspace.switch", { workspace: "  " }, PERSON);

    expect(blank.ok).toBe(false);
    if (!blank.ok) expect(blank.error.message).toBe('argument "workspace" must not be blank');
    expect(deck.selectWorkspace).not.toHaveBeenCalled();
  });

  describe("workspace.update", () => {
    it("refuses a blank workspace rather than editing the active one", async () => {
      const { registry, deck } = setup(twoWorkspaces());
      const result = await registry.execute("workspace.update", { workspace: " ", name: "x" }, PERSON);
      expect(result.ok).toBe(false);
      if (!result.ok) expect(result.error.message).toBe('argument "workspace" must not be blank');
      expect(deck.workspaces.map((ws) => ws.name)).toEqual(["web", "site"]);
    });

    it("refuses a call that changes nothing", async () => {
      const { registry } = setup([workspace({})]);
      const result = await registry.execute("workspace.update", { workspace: "web" }, PERSON);
      expect(result).toEqual({ ok: false, error: { code: "failed", message: "nothing to change — pass name, mark or worktreeBaseDir" } });
    });

    it("refuses an archived workspace, naming it", async () => {
      const { registry, deck } = setup([
        workspace({}),
        workspace({ id: "ws-2", name: "old", folders: [{ id: "root", path: "/old" }], archived: { at: "2026-11-16T00:00:00.000Z", phase: "archived" } }),
      ]);
      const result = await registry.execute("workspace.update", { workspace: "old", name: "x" }, PERSON);
      expect(result).toEqual({ ok: false, error: { code: "failed", message: workspaceArchivedMessage({ name: "old" }) } });
      expect(deck.workspaces[1].name).toBe("old");
    });
  });
});
