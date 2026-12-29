// @vitest-environment happy-dom
import type { GitChange, GitSnapshot } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { gitName } from "./names";
import { WorkingTree } from "./WorkingTree";

const stage = { mode: 0o100644, oid: "a".repeat(40) };
const tracked = {
  kind: "tracked", sub: "N...", head: stage, index: stage, worktreeMode: stage.mode, movement: null,
} as const;

let root: Root;
let host: HTMLDivElement;
let restore: () => void;

beforeEach(() => {
  installResizeObserver();
  restore = pinListViewport("kdg-working", 300, 360, 28);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  restore();
});

function show(changes: GitChange[], folder = false) {
  const snapshot: GitSnapshot = {
    scope: "scope", version: "snapshot",
    head: { kind: "branch", branch: "main", oid: "b".repeat(40) },
    changes,
    repository: folder ? null : {
      graphVersion: "history", ahead: null, behind: null, upstream: null, refs: [], operation: { kind: "none" },
    },
  };
  const open = vi.fn();
  act(() => root.render(<WorkingTree snapshot={snapshot} open={open} />));
  return open;
}

it("keeps the snapshot index on both sides of MM and shows an unmerged file only once", () => {
  const open = show([
    { path: "both", staged: "M", unstaged: "M", detail: tracked },
    {
      path: "conflicted", staged: "U", unstaged: "U",
      detail: { kind: "unmerged", sub: "N...", base: stage, ours: stage, theirs: stage, worktreeMode: stage.mode },
    },
    { path: "new", staged: ".", unstaged: ".", detail: { kind: "untracked" } },
  ]);
  const files = [...host.querySelectorAll<HTMLElement>("[data-change-index]")];
  files.forEach(file => file.click());
  expect(open.mock.calls.map(([source]) => source)).toEqual([
    expect.objectContaining({ index: 1, view: { kind: "conflict", before: "ours", after: "theirs" } }),
    expect.objectContaining({ index: 0, view: { kind: "working" } }),
    expect.objectContaining({ index: 2, view: { kind: "working" } }),
    expect.objectContaining({ index: 0, view: { kind: "staged" } }),
  ]);
  expect(files.map((file) => [file.dataset.changeIndex, file.getAttribute("aria-label")])).toEqual([
    ["1", "Conflicts, Both modified, conflicted"],
    ["0", "Unstaged, Modified, both"],
    ["2", "Unstaged, Untracked, new"],
    ["0", "Staged, Modified, both"],
  ]);
});

it("shows the old byte path only on the renamed side of RM", () => {
  const from = { bytes: [97, 47, 254] };
  const path = { bytes: [97, 47, 255] };
  show([{
    path, staged: "R", unstaged: "M",
    detail: { ...tracked, movement: { code: "R", from, score: 100 } },
  }]);
  expect([...host.querySelectorAll(".kdg-path")].map((node) => node.textContent)).toEqual([
    "a/\\xff", "a/\\xfe → a/\\xff",
  ]);
  expect(gitName("a/\\xff")).not.toBe(gitName(path));
  expect(gitName("a/\t\n")).not.toBe(gitName("a/\\t\\n"));
});

it("keeps one keyboard entry in the visible window and discards old rows on a clean refresh", () => {
  show(Array.from({ length: 500 }, (_, i) => ({
    path: "file-" + i, staged: ".", unstaged: "M", detail: tracked,
  })));
  const list = present(host.querySelector<HTMLElement>(".kdg-working"), "working tree");
  expect(list.querySelectorAll("li").length).toBeLessThan(500);
  expect(list.querySelector('[data-change-index="499"]')).toBeNull();
  act(() => {
    list.scrollTop = list.scrollHeight - list.clientHeight;
    list.dispatchEvent(new Event("scroll"));
  });
  const last = present(list.querySelector('[data-change-index="499"]'), "last file");
  expect(last.closest("li")?.getAttribute("aria-posinset")).toBe("501");
  expect(last.closest("li")?.getAttribute("aria-setsize")).toBe("501");
  expect(list.querySelectorAll('[tabindex="0"]')).toHaveLength(1);
  show([]);
  expect(host.querySelector("li")).toBeNull();
  expect(host.querySelector('[role="status"]')?.textContent).toBe("Working tree clean");
  show([], true);
  expect(host.querySelector('[role="status"]')?.textContent).toBe("No changes in this folder");
});
