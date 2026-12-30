// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { heldAt, shownAt } from "../presentation/tasks/published.test-support";
import type { ReviewDestination } from "./reviewNotices";
import { appliedAs, boardRig, teamedWorkspaces } from "./tasks/testSupport";
import { useReviewTasks, type TaskDoors } from "./useReviewTasks";

async function mountTasks(workspace: TaskDoors["workspace"], review: ReviewDestination, tasks: TaskDoors["tasks"]) {
  const denied = vi.fn();
  const onOpenTask = vi.fn();
  const pushAlert = vi.fn();
  let view: ReturnType<typeof useReviewTasks>;
  function Probe() {
    view = useReviewTasks({ workspace, tasks, onOpenTask, pushAlert }, review, "thread", [], denied);
    return null;
  }
  const root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  return { read: () => view, denied, onOpenTask, pushAlert, close: () => act(() => root.unmount()) };
}

it("confirms a lost receipt only when the thread contains the selected UID", async () => {
  const { access, publish } = boardRig();
  publish(shownAt(1, 3));
  const task = heldAt(1, 3).snapshot.tasks[0].head;
  const link = vi.fn<ReviewDestination["link"]>().mockResolvedValue(false);
  const links = [task.id];
  const workspace = teamedWorkspaces()[0];
  const { read, close } = await mountTasks(workspace, {
    workspace, selection: Symbol(), number: 7, choices: [], current: () => true, subscribe: () => () => {}, link,
    thread: async () => ({
      root: { id: "original", body: "comment", round: 1 }, quote: null, tasks: links, replies: [], next: null,
    }),
  }, access);
  try {
    act(() => read().setKey(task.id));
    await act(async () => read().attach());
    expect(read().issue).toBe("link");
    expect(read().linked).toEqual([]);
    const { snapshot } = heldAt(1, 3);
    const replacement = { ...snapshot.tasks[0], head: { ...task, uid: "other" } };
    act(() => publish({
      kind: "board", ws: workspace.id, life: 1, version: 4,
      stage: { kind: "ready", board: { ...snapshot, tasks: [replacement] } },
    }));
    await act(async () => read().attach());
    expect(link).toHaveBeenCalledTimes(1);
    act(() => publish({ kind: "board", ws: workspace.id, life: 1, version: 5, stage: { kind: "ready", board: snapshot } }));
    links.push(task.uid);
    await act(async () => read().attach());
    expect(read().issue).toBeNull();
    expect(read().key).toBe("");
    expect(read().linked).toEqual([task]);
    expect(link).toHaveBeenCalledTimes(2);
  } finally {
    close();
  }
});

it("rechecks an unavailable link on fresh board data and never follows a recycled number", async () => {
  const workspace = teamedWorkspaces()[0];
  const { snapshot } = heldAt(1, 3);
  const sample = snapshot.tasks[0];
  const { id, uid } = sample.head;
  const task = { id, uid, body: "", bodyV: 1, briefs: [], comments: [], log: [], handIn: null };
  const lookup = vi.fn<TaskDoors["tasks"]["doors"]["task"]>()
    .mockRejectedValueOnce(new Error("offline"))
    .mockResolvedValueOnce({ life: 1, version: 5, rev: null,
      answer: { kind: "details", task: { ...task, uid: "other" } } })
    .mockResolvedValueOnce({ life: 1, version: 6, rev: null, answer: { kind: "details", task } });
  const { access, publish } = boardRig({ task: lookup });
  const show = (version: number, life = 1, head = sample.head) => publish({
    kind: "board", ws: workspace.id, life, version,
    stage: { kind: "ready", board: { ...snapshot, tasks: [{ ...sample, head }] } },
  });
  show(3);
  const { read, close, onOpenTask } = await mountTasks(workspace, {
    workspace, selection: Symbol(), number: 7, choices: [], current: () => true, subscribe: () => () => {},
    link: async () => "unavailable", thread: vi.fn(),
  }, access);
  try {
    act(() => read().setKey(id));
    await act(async () => read().attach());
    expect(lookup).not.toHaveBeenCalled();
    for (const version of [4, 5]) {
      await act(async () => show(version));
      expect(read().linked).toEqual([undefined]);
      read().open(uid);
      expect(onOpenTask).not.toHaveBeenCalled();
    }
    await act(async () => show(6));
    expect(lookup).toHaveBeenCalledTimes(3);
    expect(read().linked).toEqual([sample.head]);
    const open = read().open;
    open(uid);
    expect(onOpenTask).toHaveBeenCalledWith({ workspaceId: workspace.id, taskId: id, expanded: true });
    act(() => show(7, 1, { ...sample.head, uid: "other" }));
    expect(read().linked).toEqual([undefined]);
    open(uid);
    act(() => show(1, 2));
    expect(read().linked).toEqual([undefined]);
    open(uid);
    expect(onOpenTask).toHaveBeenCalledTimes(1);
  } finally {
    close();
  }
});

it("only links the selected UID, creates from a typed title once and keeps the key on a failed link", async () => {
  const workspace = teamedWorkspaces()[0];
  const sample = heldAt(1, 3).snapshot.tasks[0];
  const { access, intents, publish } = boardRig({
    intent: async (_source, asker, _roster, op, guard) => {
      expect(asker).toEqual({ kind: "user" });
      expect(guard).toEqual({ life: 1, uid: null });
      if (op.kind !== "create") throw new Error();
      return appliedAs("task-42", { ...sample, head: { ...sample.head, uid: op.uid } });
    },
  });
  publish(shownAt(1, 3));
  const link = vi.fn<ReviewDestination["link"]>().mockResolvedValueOnce(true).mockResolvedValue(false);
  const review: ReviewDestination = {
    workspace, selection: Symbol(), number: 7, choices: [], current: () => true, subscribe: () => () => {}, link,
    thread: async () => ({
      root: { id: "original", body: "private to review", round: 1 },
      quote: "code", tasks: [], replies: [], next: null,
    }),
  };
  const { read, denied, onOpenTask, close } = await mountTasks(workspace, review, access);
  try {
    expect(intents).toEqual([]);
    expect(link).not.toHaveBeenCalled();
    act(() => read().setKey(sample.head.id));
    await act(async () => read().attach());
    expect(link).toHaveBeenCalledWith("thread", { task: sample.head.id, uid: sample.head.uid, life: 1 });
    expect(intents).toEqual([]);
    act(() => read().open(sample.head.uid));
    expect(onOpenTask).toHaveBeenCalledWith({ workspaceId: workspace.id, taskId: sample.head.id, expanded: true });
    act(() => read().setTitle("Check rendering"));
    await act(async () => { await Promise.all([read().create(), read().create()]); });
    expect(intents).toEqual([{ kind: "create", uid: expect.any(String), task: { title: "Check rendering" } }]);
    expect(link).toHaveBeenLastCalledWith("thread", { task: "task-42", uid: expect.any(String), life: 1 });
    expect(read().issue).toBe("link");
    expect(read().key).toBe("task-42");
    expect(read().title).toBe("");
    review.thread = async () => null;
    act(() => read().setTitle("No longer allowed"));
    await act(async () => read().create());
    expect(denied).toHaveBeenCalledWith(true);
    expect(intents).toHaveLength(1);
  } finally {
    close();
  }
});

it.each(["linked", "missing", "revoked"] as const)("reports %s after closing during task creation", async outcome => {
  const workspace = teamedWorkspaces()[0];
  const sample = heldAt(1, 3).snapshot.tasks[0];
  let finish!: () => void;
  let live = true;
  const { access, intents, publish } = boardRig({
    intent: async (_source, _asker, _roster, op) => {
      if (op.kind !== "create") throw new Error();
      await new Promise<void>(resolve => { finish = resolve; });
      return appliedAs("task-42", { ...sample, head: { ...sample.head, uid: op.uid } });
    },
  });
  publish(shownAt(1, 3));
  const link = vi.fn<ReviewDestination["link"]>().mockResolvedValue(false);
  const thread = vi.fn<ReviewDestination["thread"]>(async () => ({
    root: { id: "original", body: "private comment", round: 1 }, quote: null,
    tasks: outcome === "linked" ? link.mock.calls.map(([, task]) => task.uid) : [],
    replies: [], next: null,
  }));
  const selection = Symbol();
  const { read, close, pushAlert } = await mountTasks(workspace, {
    workspace, selection, number: 7, choices: [], current: () => live, subscribe: () => () => {}, link, thread,
  }, access);
  let pending!: Promise<void>;
  act(() => read().setTitle("Private title"));
  await act(async () => { pending = read().create(); });
  close();
  live = outcome !== "revoked";
  finish();
  await pending;
  expect(intents).toHaveLength(1);
  expect(link).toHaveBeenCalledTimes(live ? 1 : 0);
  expect(thread).toHaveBeenCalledTimes(live ? 2 : 1);
  expect(pushAlert).toHaveBeenCalledTimes(1);
  expect(pushAlert).toHaveBeenCalledWith({
    workspace: { id: workspace.id, instance: workspace.instance }, selection, number: 7,
    result: outcome === "missing" ? "link" : outcome,
    ...(live ? { task: "task-42" } : {}),
  });
  expect(JSON.stringify(pushAlert.mock.calls)).not.toMatch(/private/i);
  if (!live) expect(JSON.stringify(pushAlert.mock.calls)).not.toContain("task-42");
});

it("clears the submitted title on an unanswered create so another click cannot create twice", async () => {
  const workspace = teamedWorkspaces()[0];
  const { access, intents, publish } = boardRig({ intent: async () => ({ kind: "unanswered" }) });
  publish(shownAt(1, 3));
  const { read, close } = await mountTasks(workspace, {
    workspace, selection: Symbol(), number: 7, choices: [], current: () => true, subscribe: () => () => {}, link: vi.fn(),
    thread: async () => ({
      root: { id: "original", body: "comment", round: 1 }, quote: null, tasks: [], replies: [], next: null,
    }),
  }, access);
  try {
    act(() => read().setTitle("Check rendering"));
    await act(async () => read().create());
    expect(read().issue).toBe("uncertain");
    expect(read().title).toBe("");
    await act(async () => read().create());
    expect(intents).toHaveLength(1);
  } finally {
    close();
  }
});
