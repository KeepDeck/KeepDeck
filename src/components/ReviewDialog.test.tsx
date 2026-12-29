// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { boardsShut, teamedWorkspaces } from "../app/testing";
import type { ReviewDestination } from "../app/reviewNotices";
import { ReviewDialog } from "./ReviewDialog";

it("selects the original lines, pages replies and hides the entire discussion on revocation", async () => {
  const workspace = teamedWorkspaces()[0];
  const root = createRoot(document.createElement("div"));
  let live = true;
  let wake = () => {};
  const review: ReviewDestination = {
    workspace, number: 7,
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
    await act(async () => root.render(<ReviewDialog review={review} workspace={workspace} tasks={boardsShut()} onOpenTask={vi.fn()} onClose={vi.fn()} canClose />));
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
