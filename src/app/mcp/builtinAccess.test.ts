import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentLifecycle } from "../../domain/deck";
import { seatOnRoot } from "../../domain/deck/teams/testSupport";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import type { McpCaller } from "../../domain/mcp";
import type { McpRequest } from "../../ipc/mcpBridge";
import { commandFailed, CommandRefusal, toolAccessDenied } from "../../presentation/commandFailure";
import { createCommandRegistry } from "../commands/registry";
import type { BuiltinTool } from "./builtinToolCatalog";
import { createPaneIdentity } from "./paneIdentity";
import { createMcpService } from "./service";

const { run, permission, visible } = vi.hoisted(() => ({
  run: vi.fn<BuiltinTool["run"]>(),
  permission: vi.fn<BuiltinTool["authorize"]>(),
  visible: vi.fn<BuiltinTool["visible"]>(),
}));

vi.mock("./builtinTools", async () => {
  const { defineBuiltinTools } = await import("./builtinToolCatalog");
  return { builtinTools: defineBuiltinTools([{
    id: "files.preview", owner: "keepdeck.files", title: "Preview",
    args: [{ name: "target", type: "string", required: true, description: "Workspace" }],
    visible,
    authorize: permission,
    run,
  }]) };
});

const local = { pane: "p", session: 11, viaService: false };
const name = "files_preview";

function harness() {
  const workspace = seatOnRoot({
    id: "ws", instance: createWorkspaceInstance(), name: "web", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null,
    panes: [{ id: "p", agentType: "opencode" }, { id: "q", agentType: "opencode" }],
  });
  const [pane] = workspace.panes;
  pane.team.roleId = "reviewer";
  const state: { activation?: symbol; session: number | null; shared: boolean; reach: AgentLifecycle } = {
    activation: Symbol(), session: 11, shared: false, reach: { kind: "running" },
  };
  const registry = createCommandRegistry();
  registry.register({ id: "deck.base", title: "Base", args: [], run: () => 1 });
  const workspaces = () => [workspace];
  const pending = new Map<number, (line: string) => void>();
  let deliver!: (request: McpRequest) => void;
  let next = 0;
  const service = createMcpService({
    registry,
    identify: createPaneIdentity({ workspaces, agents: () => [] }),
    builtinAccess: {
      workspaces,
      activation: (id) => id === "keepdeck.files" ? state.activation : undefined,
      liveSession: (id) => id === "p" ? state.session : 12,
      reachOf: () => state.reach,
      shared: () => state.shared,
    },
    pumpPorts: {
      subscribe: async (handler) => { deliver = handler; return () => {}; },
      respond: async (id, line) => { pending.get(id)?.(line); pending.delete(id); },
    },
    transport: { enable: async () => "/socket", disable: async () => {} },
    library: { serversFor: async () => [] },
    identitySource: async () => ({ name: "Deck", version: "1" }),
  });
  const request = async (caller: McpCaller, method: string, params: object) => {
    const id = ++next;
    const line = JSON.stringify({ id, method, params, caller: local, session: 11, viaService: true });
    const answer = new Promise<string>((resolve) => pending.set(id, resolve));
    deliver({ id, line, ...caller });
    return JSON.parse(await answer);
  };
  return {
    registry, state, pane, workspace, service,
    inbox: (caller: McpCaller) => request(caller, "tools/call", { name: "mail_inbox" }),
    base: () => request(local, "tools/call", { name: "deck_base" }),
    list: async (caller: McpCaller = local) =>
      (await request(caller, "tools/list", {})).result.tools.map((tool: { name: string }) => tool.name),
    call: (caller: McpCaller = local, args: object = { target: "ws" }) =>
      request(caller, "tools/call", { name, arguments: args, caller: local }),
  };
}

beforeEach(() => {
  visible.mockReset().mockImplementation((caller) => caller.roleId === "reviewer");
  run.mockReset().mockReturnValue("ok");
  permission.mockReset().mockImplementation((caller, args) => caller.workspaceId === args.target);
});

describe("agent tools over the host request pump", () => {
  it("uses only the admitted session for mail and leaves it out of the journal", async () => {
    const h = harness();
    const inbox = vi.fn(() => "ok");
    h.registry.register({ id: "mail.inbox", title: "Inbox", args: [], run: inbox });
    await h.inbox({ ...local, session: 31 });
    await h.inbox({ pane: local.pane });
    expect(inbox).toHaveBeenNthCalledWith(1, {}, expect.objectContaining({ session: 31 }));
    expect(inbox).toHaveBeenNthCalledWith(2, {}, expect.not.objectContaining({ session: expect.anything() }));
    expect(h.registry.journal()[0].source).not.toHaveProperty("session");
    h.service.dispose();
  });

  it("isolates a throwing visibility check from the list and unrelated calls", async () => {
    const h = harness();
    visible.mockImplementation(() => { throw new Error("private"); });
    expect(await h.list()).toEqual(["deck_base"]);
    expect((await h.base()).result.isError).toBe(false);
    expect((await h.call()).error.code).toBe(-32602);
    expect(run).not.toHaveBeenCalled();
    h.service.dispose();
  });

  it("uses the current seat without an open view and never invokes an identically named UI command", async () => {
    const h = harness();
    const ui = vi.fn();
    h.registry.register({ id: "files.preview", plugin: "files", title: "UI", args: [], run: ui });
    expect(await h.list()).toEqual(["deck_base", name]);
    expect((await h.call()).result.isError).toBe(false);
    expect(run).toHaveBeenCalledWith({ target: "ws" }, expect.objectContaining({
      paneId: "p", session: 11, workspaceId: "ws", workspaceInstance: h.workspace.instance,
      teamId: "root-ws", role: "p", roleId: "reviewer",
    }), expect.any(Function));
    expect(ui).not.toHaveBeenCalled();
    expect(h.registry.journal()).toEqual([]);
    h.service.dispose();
  });

  it("checks the resource, rejects forged arguments and sanitizes unexpected failures", async () => {
    const h = harness();
    expect((await h.call(local, { target: "other" })).result.content[0].text).toBe(toolAccessDenied);
    const forged = await h.call(local, { target: "ws", caller: "private" });
    expect(forged.error.code).toBe(-32602);
    expect(JSON.stringify(forged)).not.toContain("private");
    expect(run).not.toHaveBeenCalled();
    run.mockImplementationOnce(() => { throw new Error("private"); });
    expect((await h.call()).result.content[0].text).toBe(commandFailed);
    run.mockImplementationOnce(() => { throw new CommandRefusal("Unavailable"); });
    expect((await h.call()).result.content[0].text).toBe("Unavailable");
    h.service.dispose();
  });

  it("isolates pending discovery, stale terminals, stopped agents and a verified live service", async () => {
    const h = harness();
    h.state.shared = true;
    const service = { ...local, viaService: true };
    for (const caller of [{ pane: "p" }, { ...service, session: null }, { ...service, session: 10 }]) {
      expect(await h.list(caller)).toEqual(["deck_base"]);
      expect((await h.call(caller)).error.code).toBe(-32602);
    }
    expect(await h.list(service)).toContain(name);
    h.state.session = 13;
    expect((await h.call(service)).error.code).toBe(-32602);
    h.state.reach = { kind: "stopping" };
    expect((await h.call({ ...service, session: 13 })).error.code).toBe(-32602);
    expect(run).not.toHaveBeenCalled();
    h.service.dispose();
  });

  it("keeps both shared terminals on the common set regardless of list order or forged service flags", async () => {
    const h = harness();
    h.state.shared = true;
    const other = { pane: "q", session: 12, viaService: false };
    for (const caller of [local, other, other, local]) {
      expect(await h.list(caller)).toEqual(["deck_base"]);
      expect((await h.call(caller)).error.code).toBe(-32602);
    }
    expect(run).not.toHaveBeenCalled();
    h.service.dispose();
  });

  it("suppresses both sides of a system collision even after a prior successful list", async () => {
    const h = harness();
    expect(await h.list()).toContain(name);
    const system = vi.fn();
    h.registry.register({ id: "files.preview", title: "System", args: [], run: system });
    expect(await h.list()).toEqual(["deck_base"]);
    expect((await h.call()).error.code).toBe(-32602);
    expect(system).not.toHaveBeenCalled();
    expect(run).not.toHaveBeenCalled();
    h.service.dispose();
  });

  it("rechecks the seat and the active owner on every call", async () => {
    const h = harness();
    expect(await h.list()).toContain(name);
    h.pane.team = { ...h.pane.team, roleId: null };
    expect((await h.call()).error.code).toBe(-32602);
    h.pane.team.roleId = "reviewer";
    delete h.state.activation;
    expect(await h.list()).toEqual(["deck_base"]);
    expect((await h.call()).error.code).toBe(-32602);
    expect(run).not.toHaveBeenCalled();
    h.service.dispose();
  });

  it.each(["session", "team", "role", "workspace", "resource", "disable", "restart", "stop"])(
    "revokes a suspended effect when %s changes",
    async (change) => {
      const h = harness();
      const effect = vi.fn();
      let resume!: () => void;
      const wait = new Promise<void>((resolve) => { resume = resolve; });
      run.mockImplementationOnce(async (_args, _caller, assertCurrent) => {
        await wait;
        assertCurrent();
        effect();
      });
      const reply = h.call();
      expect(run).toHaveBeenCalledOnce();
      switch (change) {
        case "session": h.state.session = 12; break;
        case "team":
          h.workspace.teams = [...(h.workspace.teams ?? []), { id: "new", name: "new", location: { kind: "attached", cwd: "/repo" } }];
          h.pane.team = { ...h.pane.team, teamId: "new" };
          break;
        case "role": h.pane.team.role = "other"; break;
        case "workspace": h.workspace.archived = { at: "now", phase: "archived" }; break;
        case "resource": permission.mockReturnValue(false); break;
        case "disable": delete h.state.activation; break;
        case "restart": h.state.activation = Symbol(); break;
        case "stop": h.state.reach = { kind: "stopped" }; break;
      }
      resume();
      expect((await reply).result.content[0].text).toBe(toolAccessDenied);
      expect(effect).not.toHaveBeenCalled();
      h.service.dispose();
    },
  );

  it("withholds a late result after revocation even for a handler without an effect", async () => {
    const h = harness();
    run.mockImplementationOnce(async () => { delete h.state.activation; return "private"; });
    expect((await h.call()).result.content[0].text).toBe(toolAccessDenied);
    h.service.dispose();
  });

  it("projects the list against the activation still live at handoff", async () => {
    const h = harness();
    const listing = h.list();
    delete h.state.activation;
    expect(await listing).toEqual(["deck_base"]);
    h.service.dispose();
  });

  it("checks again after the handler settles, at the transport handoff", async () => {
    const h = harness();
    let finish!: (value: string) => void;
    run.mockReturnValueOnce(new Promise<string>((resolve) => { finish = resolve; }));
    const reply = h.call();
    finish("private");
    queueMicrotask(() => { delete h.state.activation; });
    expect((await reply).result.content[0].text).toBe(toolAccessDenied);
    h.service.dispose();
  });
});
