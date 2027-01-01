import { expect, it, vi } from "vitest";
import { seatOnRoot } from "../../domain/deck/teams/testSupport";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import { handleMcpLine, toolNameOf } from "../../domain/mcp";
import type { McpRequest, ReviewSeat } from "../../ipc/mcpBridge";
import { createCommandRegistry } from "../commands/registry";
import { bindCommands, type BuiltinAccess } from "./builtinAccess";
import { builtinTools } from "./builtinTools";
import { createMcpRequestPump } from "./pump";
import { reviewSeats } from "./reviewSeats";

it("admits a native Git request only for a live assignment and returns no page result", async () => {
  const workspace = seatOnRoot({
    id: "ws", instance: createWorkspaceInstance(), name: "test", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null,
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
  const drafts = bind(caller).list().find(c => c.id === "keepdeck.git.drafts");
  expect(drafts?.args).toEqual([
    expect.objectContaining({ name: "file", required: false }),
    expect.objectContaining({ name: "before", type: "number", required: false }),
    expect.objectContaining({ name: "snapshot", type: "string", required: false }),
    expect.objectContaining({ name: "review", required: false }),
  ]);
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

function placement() {
  const workspace = seatOnRoot({
    id: "ws", instance: createWorkspaceInstance(), name: "test", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null,
    panes: [{ id: "p", agentType: "cli" }],
  });
  const activation = Symbol();
  const pane = workspace.panes[0];
  pane.team.assignmentUuid = "11111111-1111-4111-8111-111111111111";
  let live: number | null = null;
  const access: BuiltinAccess = {
    workspaces: () => [workspace], liveSession: () => live, reachOf: () => ({ kind: "running" }),
    shared: () => true, activation: () => activation,
  };
  const publish = vi.fn(async (_page: number, _sequence: number, _seats: ReviewSeat[]) => {});
  const seats = reviewSeats(1, access, publish);
  return { publish, seats, session: (value: number | null) => { live = value; seats.refresh(); } };
}

it("publishes a late live terminal with no change of deck or lifecycle and withdraws it on exit", () => {
  const { publish, seats, session } = placement();
  seats.refresh();
  expect(publish).toHaveBeenLastCalledWith(1, 1, []);
  session(17);
  expect(publish).toHaveBeenLastCalledWith(1, 2, [expect.objectContaining({ pane: "p", session: 17 })]);
  session(17);
  expect(publish).toHaveBeenCalledTimes(2);
  session(null);
  expect(publish).toHaveBeenLastCalledWith(1, 3, []);
  seats.dispose();
});

it("retries the latest failed publication with the same epoch without duplicating an in-flight retry", async () => {
  vi.useFakeTimers();
  const { publish, seats, session } = placement();
  try {
    let finish!: () => void;
    publish.mockRejectedValueOnce(new Error()).mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve; }));
    session(17);
    const sent = publish.mock.calls[0][2];
    await vi.advanceTimersByTimeAsync(500);
    expect(publish).toHaveBeenLastCalledWith(1, 2, sent);
    seats.refresh();
    finish();
    await vi.runAllTimersAsync();
    seats.refresh();
    expect(publish).toHaveBeenCalledTimes(2);
  } finally {
    seats.dispose();
    vi.useRealTimers();
  }
});

it("bounds delivery attempts and retries on a new signal, never after revocation or disposal", async () => {
  vi.useFakeTimers();
  const { publish, seats, session } = placement();
  try {
    publish.mockRejectedValue(new Error());
    session(17);
    await vi.runAllTimersAsync();
    expect(publish).toHaveBeenCalledTimes(4);
    seats.refresh();
    expect(publish).toHaveBeenCalledTimes(5);
    await vi.advanceTimersByTimeAsync(1);
    publish.mockResolvedValue(undefined);
    session(null);
    await vi.runAllTimersAsync();
    expect(publish).toHaveBeenLastCalledWith(1, 6, []);
    publish.mockRejectedValueOnce(new Error());
    session(18);
    await vi.advanceTimersByTimeAsync(1);
    seats.dispose();
    await vi.runAllTimersAsync();
    seats.refresh();
    expect(publish).toHaveBeenLastCalledWith(1, 8, []);
  } finally {
    seats.dispose();
    vi.useRealTimers();
  }
});
