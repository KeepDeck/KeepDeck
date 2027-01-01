import { expect, it, vi } from "vitest";
import type { PluginSessions, PluginTerminalHandle } from "@keepdeck/plugin-api";
import { createShellManager } from "./manager";

const workspace = { id: "project", instance: "first" };
const reopened = { ...workspace, instance: "next" };
const log = { info: vi.fn(), warn: vi.fn(), error: vi.fn() };
const handle = (id: string) => ({ id, stop: vi.fn(async () => {}), close: vi.fn(async () => {}) });
const spawn = () => vi.fn<NonNullable<PluginSessions["spawnTerminal"]>>();

it("starts only on request, keeps selection by lifetime and releases each terminal once", async () => {
  const open = spawn();
  const a = handle("one"), b = handle("two"), c = handle("three");
  open.mockResolvedValueOnce(a).mockResolvedValueOnce(b).mockResolvedValueOnce(c);
  const manager = createShellManager(open, log);
  expect(manager.read(workspace).shells).toEqual([]);
  expect(open).not.toHaveBeenCalled();
  const id = manager.open(workspace, { cwd: "/repo", place: "/repo#1" }, "Workspace folder");
  const other = manager.open(workspace, { cwd: "/wt", place: "/wt#1" }, "branch");
  manager.select(workspace, id);
  manager.open(reopened, { cwd: "/repo", place: "/repo#1" }, "Workspace folder");
  await Promise.resolve();
  expect(open.mock.calls[0][0]).toEqual({ cwd: "/repo", place: "/repo#1", cols: 120, rows: 30, expectedWorkspace: workspace });
  expect(manager.read(workspace).selected).toBe(id);
  expect(manager.read(reopened).shells).toHaveLength(1);
  manager.close(workspace, id);
  expect(manager.read(workspace).selected).toBe(other);
  manager.closeWorkspace(workspace);
  expect(manager.read(workspace).shells).toEqual([]);
  expect(c.close).not.toHaveBeenCalled();
  manager.dispose();
  for (const terminal of [a, b, c]) expect(terminal.close).toHaveBeenCalledOnce();
});

it("keeps the log when exit precedes the handle, even without an exit code", async () => {
  const open = spawn().mockImplementation(async (_, exit) => {
    exit(null);
    return handle("history");
  });
  const manager = createShellManager(open, log);
  manager.open(workspace, { cwd: "/repo", place: "/repo#1" }, "main");
  await Promise.resolve();
  expect(manager.read(workspace).shells[0]).toMatchObject({
    terminal: "history", status: { kind: "exited", code: null },
  });
});

it.each(["close", "closeWorkspace", "dispose"] as const)("releases a late handle after %s", async (action) => {
  let land!: (terminal: PluginTerminalHandle) => void;
  const open = spawn().mockReturnValue(new Promise((resolve) => { land = resolve; }));
  const manager = createShellManager(open, log);
  const id = manager.open(workspace, { cwd: "/repo", place: "/repo#1" }, "main");
  manager[action](workspace, id);
  const terminal = handle("late");
  land(terminal);
  await Promise.resolve();
  open.mock.calls[0][1](1);
  expect(terminal.close).toHaveBeenCalledOnce();
  expect(manager.read(workspace).shells).toEqual([]);
});

it("surfaces a synchronous host refusal without claiming a live terminal", () => {
  const manager = createShellManager(spawn().mockImplementation(() => { throw new Error("refused"); }), log);
  manager.open(workspace, { cwd: "/repo", place: "/repo#1" }, "main");
  expect(manager.read(workspace).shells[0].status).toEqual({ kind: "failed", message: "refused" });
});
