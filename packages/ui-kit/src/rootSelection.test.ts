import { describe, expect, it } from "vitest";
import {
  followRootSelection,
  initialRootSelection,
  pickRoot,
  projectRoots,
  type RootSelectionInput,
} from "./rootSelection";

const panes = [
  { id: "p1", root: "/wt/one" },
  { id: "p2", root: "/wt/two" },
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
  it("labels the host's places and lands on the highlight's, by id", () => {
    const { targets, input } = projectRoots({
      places: [{ id: "one#1", cwd: "/wt/one", branch: "topic" }, { id: "two#1", cwd: "/wt/two" }, { id: "repo#1", cwd: "/repo" }],
      workspace: { cwd: "/repo", panes: [{ id: "shared", cwd: "/wt/one" }] },
      selectedPaneId: "shared",
    });
    expect(targets.map(({ value, label }) => [value, label])).toEqual([["one#1", "topic"], ["two#1", "wt/two"], ["repo#1", "Workspace folder"]]);
    expect(initialRootSelection(input).target).toBe("one#1");
  });

  it("falls back on a project's only folder, never on one of several, and drops an ended attachment", () => {
    const a = { id: "a#1", cwd: "/a" }, b = { id: "b#1", cwd: "/b" };
    const at = (cwd: string | undefined, selectedPaneId: string | null, places = [a, b]) => projectRoots({
      places, workspace: { cwd, panes: [{ id: "old", cwd: "/a" }, { id: "new", cwd: "/b" }] }, selectedPaneId,
    }).input;
    const alone = initialRootSelection(at("/a", null, [a]));
    expect(alone.target).toBe("a#1");
    // Another folder joins it. Only a pick by hand stays.
    expect(followRootSelection(alone, at(undefined, null)).target).toBeUndefined();
    const kept = pickRoot(alone, "a#1");
    expect(followRootSelection(kept, at(undefined, null))).toBe(kept);
    expect(initialRootSelection(at(undefined, null)).target).toBeUndefined();
    expect(followRootSelection(initialRootSelection(at(undefined, "old")), at(undefined, "new")).target).toBe("b#1");
    const picked = { target: "b#1", seenSelected: null };
    expect(followRootSelection(picked, at(undefined, null, [b, a]))).toBe(picked);
    expect(followRootSelection(picked, at(undefined, null, [a, { ...b, id: "b#2" }])).target).toBeUndefined();
  });

  it("starts on the highlight's directory, or the workspace folder", () => {
    expect(initialRootSelection(input({ selectedPaneId: "p1" }))).toEqual({
      target: "/wt/one",
      seenSelected: "p1",
    });
    expect(initialRootSelection(input({}))).toMatchObject({ target: "/repo", seenSelected: null });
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
    ).toMatchObject({ target: "/repo", seenSelected: null });
  });
});
