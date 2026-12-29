import { expect, it, vi } from "vitest";
import { seatOnRoot } from "../../domain/deck/teams/testSupport";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import { handleMcpLine, toolNameOf } from "../../domain/mcp";
import type { McpRequest } from "../../ipc/mcpBridge";
import { createCommandRegistry } from "../commands/registry";
import { bindCommands, type BuiltinAccess } from "./builtinAccess";
import { builtinTools } from "./builtinTools";
import { createMcpRequestPump } from "./pump";
import { reviewSeats } from "./reviewSeats";

it("admits a native Git request only for a live assignment and returns no page result", async () => {
  const workspace = seatOnRoot({
    id: "ws", instance: createWorkspaceInstance(), name: "test", cwd: "/repo", worktreeBaseDir: null,
    panes: [{ id: "p", agentType: "cli" }],
  });
  const pane = workspace.panes[0];
  pane.team.assignmentUuid = "11111111-1111-4111-8111-111111111111";
  let token: symbol | undefined = Symbol();
  const access: BuiltinAccess = {
    workspaces: () => [workspace], liveSession: () => 11, reachOf: () => ({ kind: "running" }),
    shared: () => true, activation: id => id === "keepdeck.git" ? token : undefined,
  };
  const publish = vi.fn(async () => {});
  const seats = reviewSeats(1, access, publish);
  seats.refresh();
  const registry = createCommandRegistry();
  const bind = (caller: McpRequest | Parameters<typeof bindCommands>[1]) => bindCommands(
    registry, caller, { id: "p", workspaceId: "ws", label: "P" }, { ...access, epoch: seats.epoch },
  );
  const caller = { pane: "p", session: 11, viaService: true };
  expect(bind({ ...caller, session: null }).list()).toEqual([]);
  expect(bind({ ...caller, viaService: false }).list()).toEqual([]);
  expect(bind(caller).list().map(c => toolNameOf(c.id))).toEqual(builtinTools.map(c => toolNameOf(c.id)));
  const respond = vi.fn(async () => {});
  let deliver!: (request: McpRequest) => void;
  let finish!: (value: [string | null, string | null]) => void;
  const pump = createMcpRequestPump(
    (line, admission) => handleMcpLine({ bind }, () => ({ name: "test", version: "1" }), line, admission),
    { subscribe: async handler => { deliver = handler; return () => {}; }, respond,
      admit: async (id, nonce, name, epoch) => {
        expect([id, nonce]).toEqual([81, "private"]);
        finish([name, epoch]);
      } },
  );
  await pump.ready;
  function call(args: object, id: unknown = 3) {
    return new Promise<[string | null, string | null]>(resolve => {
      finish = resolve;
      deliver({ ...caller, id: 81, challenge: "private",
        line: JSON.stringify({ id, method: "tools/call", params: { name: "keepdeck_git_changes", arguments: args } }) });
    });
  }
  expect(await call({ author: "other" })).toEqual([null, null]);
  for (const id of [true, {}, [], 0.1, 2 ** 53, null]) {
    expect(await call({}, id)).toEqual([null, null]);
  }
  const present = bind(caller).list().find(c => c.id === "keepdeck.git.present");
  expect(present?.args).toContainEqual(expect.objectContaining({ name: "assignmentEpoch", required: true }));
  const [name, epoch] = await call({});
  expect(name).toBe("keepdeck_git_changes");
  expect(epoch).toBeTruthy();
  const late = call({});
  token = undefined;
  seats.refresh();
  token = Symbol();
  seats.refresh();
  expect(await late).toEqual([null, null]);
  expect((await call({}))[1]).not.toBe(epoch);
  expect(respond).not.toHaveBeenCalled();
  expect(registry.journal()).toEqual([]);
  pump.dispose();
  seats.dispose();
});
