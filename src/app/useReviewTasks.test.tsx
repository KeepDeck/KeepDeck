// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { heldAt, shownAt } from "../presentation/tasks/published.test-support";
import type { ReviewDestination } from "./reviewNotices";
import { appliedAs, boardRig, teamedWorkspaces } from "./tasks/testSupport";
import { useReviewTasks } from "./useReviewTasks";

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
    workspace, number: 7, choices: [], current: () => true, subscribe: () => () => {}, link,
    thread: async () => ({
      root: { id: "original", body: "private to review", round: 1 },
      quote: "code", tasks: [], replies: [], next: null,
    }),
  };
  const denied = vi.fn();
  const onOpenTask = vi.fn();
  let view: ReturnType<typeof useReviewTasks>;
  function Probe() {
    view = useReviewTasks({ workspace, tasks: access, onOpenTask }, review, "thread", [], denied);
    return null;
  }
  const root = createRoot(document.createElement("div"));
  try {
    await act(async () => root.render(<Probe />));
    expect(intents).toEqual([]);
    expect(link).not.toHaveBeenCalled();
    act(() => view.setKey(sample.head.id));
    await act(async () => view.attach());
    expect(link).toHaveBeenCalledWith("thread", { task: sample.head.id, uid: sample.head.uid, life: 1 });
    expect(intents).toEqual([]);
    act(() => view.open(sample.head.uid));
    expect(onOpenTask).toHaveBeenCalledWith({ workspaceId: workspace.id, taskId: sample.head.id, expanded: true });
    act(() => view.setTitle("Check rendering"));
    await act(async () => { await Promise.all([view.create(), view.create()]); });
    expect(intents).toEqual([{ kind: "create", uid: expect.any(String), task: { title: "Check rendering" } }]);
    expect(link).toHaveBeenLastCalledWith("thread", { task: "task-42", uid: expect.any(String), life: 1 });
    const read = () => view;
    expect(read().issue).toBe("link");
    expect(read().key).toBe("task-42");
    expect(read().title).toBe("");
    review.thread = async () => null;
    act(() => view.setTitle("No longer allowed"));
    await act(async () => view.create());
    expect(denied).toHaveBeenCalledWith(true);
    expect(intents).toHaveLength(1);
  } finally {
    act(() => root.unmount());
  }
});
