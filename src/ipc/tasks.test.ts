import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The board write's wire (integration rows B12 and B26): `tasks_apply`
 * takes who made the change beside the change, and the store refuses a
 * writer the lifecycle has forgotten under its own lock. The writer crosses
 * as the Rust `Source` spells it — `workspaceId`, `team`, `pane`.
 */
const tauri = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: Record<string, unknown>): Promise<unknown> => ({})),
  /** A stand-in for Tauri's channel: what the page hears on it. */
  Channel: class<T> {
    onmessage: (message: T) => void = () => {};
  },
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, Channel: tauri.Channel }));

import type { Op } from "./generated/tasks/Op";
import type { Published } from "./generated/tasks/Published";
import { tasksApply, tasksFind, tasksIntent, tasksMeasure, tasksMeasureLabel, tasksOpen, tasksRead, tasksSubscribe, tasksTask } from "./tasks";

/**
 * The boards' machines' doors: each crosses under the name its Rust command
 * has, with the arguments it reads — the writer as the store's gate spells
 * it — so a renamed argument is caught here rather than refused at run time.
 */
describe("the boards' doors", () => {
  beforeEach(() => tauri.invoke.mockClear());
  const source = { workspace: "ws-1", team: "team-1", pane: "pane-1" };
  const wire = { workspaceId: "ws-1", team: "team-1", pane: "pane-1" };
  const actor = { kind: "user" } as const;

  it("asks and reads under their names, the writer beside what is asked", async () => {
    const op: Op = { kind: "change", id: "task-1", changes: [] };
    await tasksIntent(source, actor, ["lead"], op);
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_intent", { source: wire, actor, roster: ["lead"], op });
    await tasksRead(source, actor, "team-1", { kind: "brief" });
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_read", { source: wire, actor, team: "team-1", read: { kind: "brief" } });
    const search = { query: "word", filters: {}, limit: 5 };
    await tasksFind(source, actor, "team-1", search);
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_find", { source: wire, actor, team: "team-1", search });
    await tasksTask("ws-1", "task-1", { kind: "details" });
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_task", { workspace: "ws-1", id: "task-1", read: { kind: "details" } });
    await tasksOpen("ws-1");
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_open", { workspace: "ws-1" });
    await tasksMeasure("title", "A title");
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_measure", { field: "title", text: "A title" });
    await tasksMeasureLabel("Copy Edit");
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_measure_label", { text: "Copy Edit" });
  });

  it("subscribes a channel whose messages reach the page", async () => {
    const heard: Published[] = [];
    await tasksSubscribe((message) => heard.push(message));
    const calls = tauri.invoke.mock.calls;
    const [command, args] = calls[calls.length - 1] ?? [];
    expect(command).toBe("tasks_subscribe");
    const channel = args?.onPublished;
    if (!(channel instanceof tauri.Channel)) throw new Error("no channel crossed");
    const gone: Published = { kind: "gone", ws: "ws-1", life: 1 };
    channel.onmessage(gone);
    expect(heard).toEqual([gone]);
  });
});

describe("tasks_apply", () => {
  beforeEach(() => tauri.invoke.mockClear());

  it("sends the writer beside the change, as the store's door reads it", async () => {
    const change = { requestId: "r-1", boards: [] };
    await tasksApply({ workspace: "ws-1", team: "team-1", pane: "pane-1" }, change);
    expect(tauri.invoke).toHaveBeenCalledWith("tasks_apply", {
      source: { workspaceId: "ws-1", team: "team-1", pane: "pane-1" },
      change,
    });
  });

  it("a person's write names the workspace alone", async () => {
    const change = { requestId: "r-2", boards: [] };
    await tasksApply({ workspace: "ws-1" }, change);
    expect(tauri.invoke).toHaveBeenCalledWith("tasks_apply", {
      source: { workspaceId: "ws-1", team: null, pane: null },
      change,
    });
  });
});
