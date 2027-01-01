import { describe, expect, it } from "vitest";
import {
  followRootSelection,
  initialRootSelection,
  workspaceRoots,
  type RootSelectionInput,
} from "./rootSelection";

const panes = [
  { id: "p1", cwd: "/wt/one" },
  { id: "p2", cwd: "/wt/two" },
  { id: "p3" }, // still provisioning: no directory yet
];
const input = (over: Partial<RootSelectionInput>): RootSelectionInput => ({
  selectedPaneId: null,
  panes,
  fallback: "/repo",
  roots: ["/wt/one", "/wt/two", "/repo"],
  ...over,
});

describe("rootSelection", () => {
  it("offers each pane folder once, labels branches and paths, and puts the workspace last", () => {
    const { targets, input } = workspaceRoots({
      workspace: { cwd: "/repo", panes: [
        { id: "main", cwd: "/repo", branch: "main" },
        ...panes,
        { id: "shared", cwd: "/wt/one", branch: "topic" },
      ] },
      selectedPaneId: "shared",
    });
    expect(targets).toEqual([
      { value: "/wt/one", label: "topic" },
      { value: "/wt/two", label: "wt/two" },
      { value: "/repo", label: "Workspace folder" },
    ]);
    expect(initialRootSelection(input).target).toBe("/wt/one");
  });

  it("shows a pane's own folder or none when no single folder stands for the project", () => {
    const old = { id: "old", cwd: "/a" };
    const at = (cwd: string | undefined, selectedPaneId: string | null, open = [old]) =>
      workspaceRoots({ workspace: { cwd, panes: open }, selectedPaneId }).input;
    expect(initialRootSelection(at(undefined, null, []))).toEqual({ target: undefined, seenSelected: null });
    // Another folder joins /a: nothing falls back on either of them.
    const alone = initialRootSelection(at("/a", null, []));
    expect(alone.target).toBe("/a");
    expect(followRootSelection(alone, at(undefined, null, [])).target).toBeUndefined();
    // The team moved to /b. Its earlier pane still shows where it runs.
    const moved = [old, { id: "new", cwd: "/b" }];
    const shown = initialRootSelection(at(undefined, "old", moved));
    expect(shown.target).toBe("/a");
    expect(followRootSelection(shown, at(undefined, "new", moved)).target).toBe("/b");
    expect(followRootSelection(shown, at(undefined, "old", [...moved].reverse())).target).toBe("/a");
  });

  it("starts on the highlight's directory, or the workspace folder", () => {
    expect(initialRootSelection(input({ selectedPaneId: "p1" }))).toEqual({
      target: "/wt/one",
      seenSelected: "p1",
    });
    expect(initialRootSelection(input({}))).toEqual({ target: "/repo", seenSelected: null });
    // A highlighted pane with no directory yet lands on the workspace folder.
    expect(initialRootSelection(input({ selectedPaneId: "p3" })).target).toBe("/repo");
  });

  it("follows a CHANGED highlight and keeps a hand pick until it changes", () => {
    const start = initialRootSelection(input({ selectedPaneId: "p1" }));
    // A hand pick.
    const picked = { ...start, target: "/wt/two" };
    // Same highlight re-rendered: the pick holds, and the object is the same.
    expect(followRootSelection(picked, input({ selectedPaneId: "p1" }))).toBe(picked);
    // The highlight moves: the tab follows it.
    expect(followRootSelection(picked, input({ selectedPaneId: "p1" }))).toBe(picked);
    const followed = followRootSelection(picked, input({ selectedPaneId: "p2" }));
    expect(followed).toEqual({ target: "/wt/two", seenSelected: "p2" });
    const again = followRootSelection(followed, input({ selectedPaneId: "p1" }));
    expect(again.target).toBe("/wt/one");
  });

  it("a highlight without a directory leaves the target where it was", () => {
    const start = initialRootSelection(input({ selectedPaneId: "p1" }));
    const next = followRootSelection(start, input({ selectedPaneId: "p3" }));
    expect(next).toEqual({ target: "/wt/one", seenSelected: "p3" });
  });

  it("a root that vanished snaps to the highlight's directory, else the folder", () => {
    // The team was disbanded and its worktree removed: the dropdown no
    // longer offers it, and the status read would fail forever on it.
    const start = { target: "/wt/gone", seenSelected: "p1" };
    expect(
      followRootSelection(start, input({ selectedPaneId: "p1", roots: ["/wt/one", "/repo"] })),
    ).toEqual({ target: "/wt/one", seenSelected: "p1" });
    expect(
      followRootSelection(start, input({ selectedPaneId: null, roots: ["/repo"] })),
    ).toEqual({ target: "/repo", seenSelected: null });
  });
});
