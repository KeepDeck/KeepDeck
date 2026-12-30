// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { boardRig, boardsShut, teamedWorkspaces } from "../app/testing";
import type { ReviewDestination } from "../app/reviewNotices";
import { heldAt, shownAt } from "../presentation/tasks/published.test-support";
import { ReviewDialog } from "./ReviewDialog";

it("selects the original lines, pages replies and hides the entire discussion on revocation", async () => {
  const workspace = teamedWorkspaces()[0];
  const root = createRoot(document.createElement("div"));
  let live = true;
  let wake = () => {};
  const review: ReviewDestination = {
    workspace, selection: Symbol(), number: 7,
    choices: [
      { thread: "first", location: null },
      { thread: "second", location: { path: "old.rs", side: "Before", lines: { start: 5, end: 7 } } },
    ],
    current: () => live,
    subscribe(listener) { wake = listener; return () => {}; },
    link: vi.fn(),
    thread: vi.fn(async (id: string, after: number) => ({
      tasks: [],
      root: { id, body: id + " comment", round: 1 },
      quote: id === "second" ? "old code" : null,
      replies: after ? [{ id: "m", body: "new reply", round: 2 }] : [],
      next: after ? null : 16,
    })),
  };
  try {
    await act(async () => root.render(<ReviewDialog review={review} workspace={workspace} tasks={boardsShut()} onOpenTask={vi.fn()} pushAlert={vi.fn()} onClose={vi.fn()} canClose />));
    expect(document.body.textContent).toContain("first comment");
    const select = present(document.querySelector("select"), "discussion selector");
    await act(async () => {
      select.selectedIndex = 1;
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(document.querySelector("h3")?.textContent).toBe("old.rs · Before · lines 6–7");
    expect(document.querySelector("pre")?.textContent).toBe("old code");
    expect(document.body.textContent).not.toContain("first comment");
    const more = present(document.querySelector<HTMLButtonElement>("section button"), "more replies");
    await act(async () => more.click());
    expect(review.thread).toHaveBeenLastCalledWith("second", 16);
    expect(document.body.textContent).toContain("new reply");
    act(() => { live = false; wake(); });
    expect(document.querySelector("section")).toBeNull();
    expect(document.body.textContent).not.toContain("old.rs");
    expect(document.body.textContent).toContain("original working directory");
  } finally {
    act(() => root.unmount());
  }
});

it("keeps a removed task unavailable even before the board replaces its number", async () => {
  const workspace = teamedWorkspaces()[0];
  const { access, publish } = boardRig();
  const { snapshot } = heldAt(1, 3);
  const sample = snapshot.tasks[0];
  publish(shownAt(1, 3));
  const review: ReviewDestination = {
    workspace, selection: Symbol(), number: 7, choices: [{ thread: "thread", location: null }],
    current: () => true, subscribe: () => () => {},
    link: async () => "unavailable",
    thread: async () => ({
      tasks: [], root: { id: "original", body: "comment", round: 1 }, quote: null, replies: [], next: null,
    }),
  };
  const root = createRoot(document.createElement("div"));
  const onOpenTask = vi.fn();
  try {
    await act(async () => root.render(<ReviewDialog review={review} workspace={workspace} tasks={access}
      onOpenTask={onOpenTask} pushAlert={vi.fn()} onClose={vi.fn()} canClose />));
    const input = present(document.querySelector<HTMLInputElement>('input[aria-label="Existing task"]'), "task key");
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, sample.head.id);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const button = present(document.querySelector<HTMLButtonElement>("footer button"), "link task");
    await act(async () => button.click());
    expect(document.body.textContent).toContain("Linked task unavailable");
    const replacement = { ...sample, head: { ...sample.head, uid: "other", title: "Replacement" } };
    act(() => publish({
      kind: "board", ws: workspace.id, life: 2, version: 1,
      stage: { kind: "ready", board: { ...snapshot, tasks: [replacement] } },
    }));
    expect(document.body.textContent).toContain("Linked task unavailable");
    expect(document.body.textContent).not.toContain("Replacement");
    expect(onOpenTask).not.toHaveBeenCalled();
  } finally {
    act(() => root.unmount());
  }
});
