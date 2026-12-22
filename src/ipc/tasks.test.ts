import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The boards' wire: each door takes who asks beside what is asked, and the
 * writer crosses as the Rust `Source` spells it — `workspaceId`, `team`,
 * `pane`.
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
import { isEnabling, isNotRead, isStoreError, isUnread, tasksFind, tasksIntent, tasksMeasure, tasksMeasureLabel, tasksNewBlockers, tasksOpen, tasksRead, tasksSearch, tasksSubscribe, tasksTask } from "./tasks";

describe("the boards' refusal to go on", () => {
  it("is told by its kind, and nothing else is taken for it", () => {
    for (const refused of [{ kind: "claim", refusal: { kind: "held" } }, { kind: "closing" }, { kind: "store", error: { code: "busy" } }, { kind: "no-root" }]) {
      expect([refused, isEnabling(refused)]).toEqual([refused, true]);
    }
    for (const other of [new Error("transport down"), "refused", null, { kind: "off" }, { code: "busy" }]) {
      expect([other, isEnabling(other)]).toEqual([other, false]);
    }
  });
});

describe("a board's refusal to be opened, and a read's", () => {
  it("are each told by their own kinds", () => {
    for (const unread of [{ kind: "off" }, { kind: "refused", refusal: { kind: "forgotten" } }, { kind: "unpublished" }]) {
      expect([unread, isUnread(unread)]).toEqual([unread, true]);
    }
    for (const notRead of [{ kind: "board", refusal: { kind: "loading" } }, { kind: "read", refusal: { kind: "unknown-field" } }, { kind: "store", error: { code: "busy" } }]) {
      expect([notRead, isNotRead(notRead)]).toEqual([notRead, true]);
    }
    expect(isUnread({ kind: "board" })).toBe(false);
    expect(isNotRead({ kind: "off" })).toBe(false);
  });
});

describe("the store's refusal", () => {
  it("is told by a code the store names, not by any code at all", () => {
    expect(isStoreError({ code: "busy" })).toBe(true);
    expect(isStoreError({ code: "noSuchBackup", at: 5 })).toBe(true);
    expect(isStoreError({ code: "ENOENT" })).toBe(false);
    expect(isStoreError({ kind: "claim" })).toBe(false);
  });
});

/**
 * The boards' machines' doors: each crosses under the name its Rust command
 * has, with the arguments it reads — the writer as the store's gate spells
 * it — so a renamed argument is caught here rather than refused at run time.
 */
describe("the boards' doors", () => {
  beforeEach(() => tauri.invoke.mockClear());
  const source = { workspace: "ws-1", team: "team-1", pane: "pane-1" };
  const wire = { workspaceId: "ws-1", team: "team-1", pane: "pane-1" };
  const asker = { kind: "user" } as const;

  it("asks and reads under their names, the writer beside what is asked", async () => {
    const op: Op = { kind: "change", id: "task-1", changes: [] };
    await tasksIntent(source, asker, ["lead"], op);
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_intent", { source: wire, asker, roster: ["lead"], op });
    await tasksRead(source, asker, "team-1", { kind: "brief" });
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_read", { source: wire, asker, team: "team-1", read: { kind: "brief" } });
    const search = { query: "word", filters: {}, limit: 5 };
    await tasksFind(source, asker, "team-1", search);
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_find", { source: wire, asker, team: "team-1", search });
    await tasksSearch("ws-1", "word");
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_search", { workspace: "ws-1", query: "word" });
    await tasksTask("ws-1", "task-1", { kind: "details" });
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_task", { workspace: "ws-1", id: "task-1", read: { kind: "details" } });
    await tasksNewBlockers("ws-1", "team-1", "task-6");
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_new_blockers", { workspace: "ws-1", team: "team-1", epic: "task-6" });
    await tasksOpen("ws-1");
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_open", { workspace: "ws-1" });
    await tasksMeasure("title", "A title");
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_measure", { field: "title", text: "A title" });
    await tasksMeasureLabel("Copy Edit");
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_measure_label", { text: "Copy Edit" });
  });

  it("names the person's writes by the workspace alone, and a read of the caller's own team by none", async () => {
    const op: Op = { kind: "change", id: "task-1", changes: [] };
    await tasksIntent({ workspace: "ws-1" }, asker, [], op);
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_intent", { source: { workspaceId: "ws-1", team: null, pane: null }, asker, roster: [], op });
    await tasksRead(source, asker, null, { kind: "brief" });
    expect(tauri.invoke).toHaveBeenLastCalledWith("tasks_read", { source: wire, asker, team: null, read: { kind: "brief" } });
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
