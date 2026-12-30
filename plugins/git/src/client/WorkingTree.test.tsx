// @vitest-environment happy-dom
import type { GitChange, GitSnapshot } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { FileSource, OpenFile } from "./filePreview";
import { gitName } from "./names";
import type { Session } from "./session";
import { WorkingTree } from "./WorkingTree";

const stage = { mode: 0o100644, oid: "a".repeat(40) };
const tracked = {
  kind: "tracked", sub: "N...", head: stage, index: stage, worktreeMode: stage.mode, movement: null,
} as const;

let root: Root;
let host: HTMLDivElement;
let restore: () => void;
const changeIndex = vi.fn<Session["changeIndex"]>();

beforeEach(() => {
  changeIndex.mockClear();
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

function show(changes: GitChange[], options: {
  resolved?: string[]; folder?: boolean; source?: FileSource; tipJump?: number; submodulesUnchecked?: boolean;
} = {}) {
  const { folder, source, tipJump = 0, submodulesUnchecked = false } = options;
  const snapshot: GitSnapshot = {
    scope: "scope", version: "snapshot",
    head: { kind: "branch", branch: "main", oid: "b".repeat(40) },
    changes, submodulesUnchecked,
    repository: folder ? null : {
      graphVersion: "history", ahead: null, behind: null, upstream: null, refs: [], resolved: options.resolved ?? [],
      operation: options.resolved ? { kind: "merge", heads: ["d".repeat(40)] } : { kind: "none" },
    },
  };
  const open = vi.fn<OpenFile>();
  const navigation = source && { source, close: vi.fn(), steps: { current: null } };
  act(() => root.render(<WorkingTree snapshot={snapshot} open={open} navigation={navigation} tipJump={tipJump}
    changeIndex={changeIndex} indexDisabled={false} />));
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

it("separates resolutions from conflicts and unrelated changes without inventing a diff for ours", () => {
  const changes: GitChange[] = [
    { path: "unrelated", staged: "M", unstaged: ".", detail: tracked },
    { path: "merged", staged: "M", unstaged: ".", detail: tracked },
    { path: "pending", staged: "U", unstaged: "U",
      detail: { kind: "unmerged", sub: "N...", base: stage, ours: stage, theirs: stage, worktreeMode: stage.mode } },
  ];
  const resolved = ["merged", "ours"];
  const open = show(changes, { resolved });
  const click = (selector: string) => present(host.querySelector<HTMLButtonElement>(selector), selector).click();
  expect([...host.querySelectorAll("h3")].map(node => node.textContent)).toEqual(["Conflicts 1", "Resolved 2", "Staged 1"]);
  expect(host.querySelector(".kdg-resolved")?.textContent).toContain("ours");
  expect(host.querySelectorAll("[data-change-index]")).toHaveLength(3);
  const staged = present(host.querySelector<HTMLElement>('[data-group="staged"]'), "unrelated");
  const resolvedRow = present(host.querySelector<HTMLElement>('[data-group="resolved"]'), "merged");
  const ours = present(host.querySelector<HTMLElement>(".kdg-resolved"), "ours");
  function arrow(from: HTMLElement, key: string, to: HTMLElement) {
    act(() => { from.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })); });
    expect(document.activeElement).toBe(to);
  }
  resolvedRow.focus();
  arrow(resolvedRow, "ArrowDown", ours);
  arrow(ours, "ArrowDown", staged);
  arrow(staged, "ArrowUp", ours);
  arrow(ours, "ArrowUp", resolvedRow);
  click('[data-group="resolved"]');
  const source = open.mock.calls[0][0];
  expect(source).toMatchObject({ index: 1, view: { kind: "staged" } });
  const next = show(changes, { resolved, source });
  click('[title="Next file"]');
  expect(next.mock.calls[0][0]).toMatchObject({ index: 0, path: "unrelated" });
  show([], { resolved: ["ours"] });
  expect(host.querySelector(".kdg-resolved")?.textContent).toContain("ours");
  expect(host.querySelector("[data-git-index]")).toBeNull();
  show([]);
  expect(host.querySelector(".kdg-resolved")).toBeNull();
});

it("links a resolved source to a staged rename but keeps the original path for a copy", () => {
  for (const code of ["R", "C"]) {
    show([{ path: "new", staged: code, unstaged: ".", detail: { ...tracked, movement: { code, from: "old", score: 100 } } }],
      { resolved: ["old"] });
    const row = present(host.querySelector<HTMLElement>("[data-change-index]"), "movement");
    expect(row.dataset.group).toBe(code === "R" ? "resolved" : "staged");
    expect(row.textContent).toContain("old → new");
    expect(!!host.querySelector(".kdg-resolved")).toBe(code === "C");
  }
});

it("submits only the clicked side of a file or group with its original native event", () => {
  const changes: GitChange[] = [
    { path: "conflict", staged: "U", unstaged: "U",
      detail: { kind: "unmerged", sub: "N...", base: stage, ours: stage, theirs: stage, worktreeMode: stage.mode } },
    { path: "renamed", staged: "R", unstaged: "M", detail: { ...tracked, movement: { code: "R", from: "old", score: 100 } } },
    { path: "removed", staged: "D", unstaged: ".", detail: tracked },
    { path: "added", staged: "?", unstaged: "?", detail: { kind: "untracked" } },
  ];
  const open = show(changes);
  const click = (name: string, action: string, indices: number[]) => {
    const button = present(host.querySelector<HTMLButtonElement>(`[aria-label="${name}"]`), name);
    expect(button.dataset.gitIndex).toBe(action);
    const event = new MouseEvent("click", { bubbles: true });
    button.dispatchEvent(event);
    expect(changeIndex).toHaveBeenLastCalledWith(expect.objectContaining({ changes }), action, { kind: "files", indices }, event);
    expect(changeIndex.mock.lastCall?.[3]).toBe(event);
  };
  expect(host.querySelector('[data-group="conflict"] + button')).toBeNull();
  click("Stage renamed", "stage", [1]);
  click("Unstage old → renamed", "unstage", [1]);
  click("Stage all", "stage", [1, 3]);
  click("Unstage all", "unstage", [1, 2]);
  expect(open).not.toHaveBeenCalled();
  show(changes, { folder: true });
  expect(host.querySelector("[data-git-index]")).toBeNull();
});

it("steps across the heading between the two sides of MM and returns focus to the last side", () => {
  const changes: GitChange[] = [{ path: "both", staged: "M", unstaged: "M", detail: tracked }];
  const button = (selector: string) => present(host.querySelector<HTMLButtonElement>(selector), selector);
  const first = show(changes);
  button('[data-group="unstaged"]').click();
  const working = first.mock.calls[0][0];
  const forward = show(changes, { source: working });
  expect(button('[title="Previous file"]').disabled).toBe(true);
  expect(button('[aria-current="true"]').dataset.group).toBe("unstaged");
  button('[title="Next file"]').click();
  const staged = forward.mock.calls[0][0];
  expect(staged).toMatchObject({ index: 0, view: { kind: "staged" } });
  const back = show(changes, { source: staged });
  expect(button('[title="Next file"]').disabled).toBe(true);
  expect(button('[aria-current="true"]').dataset.group).toBe("staged");
  button('[title="Previous file"]').click();
  expect(back).toHaveBeenCalledWith(working);
  show(changes);
  expect(document.activeElement).toBe(button('[data-group="staged"]'));
  act(() => {
    button('[data-group="staged"]').dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true }));
  });
  const unstaged = button('[data-group="unstaged"]');
  expect(document.activeElement).toBe(unstaged);
  const nextEdit = new KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true, cancelable: true });
  act(() => { unstaged.dispatchEvent(nextEdit); });
  expect(nextEdit.defaultPrevented).toBe(false);
  expect(document.activeElement).toBe(unstaged);
});

it("leaves focus with navigation while a tip loads and restores it on the next ordinary close", () => {
  const changes: GitChange[] = [{ path: "local", staged: ".", unstaged: "M", detail: tracked }];
  const open = show(changes);
  const file = present(host.querySelector<HTMLButtonElement>(".kdg-change"), "changed file");
  file.click();
  const source = open.mock.calls[0][0];
  show(changes, { source });
  const navigation = document.createElement("button");
  host.before(navigation);
  try {
    navigation.focus();
    show(changes, { tipJump: 1 });
    expect(document.activeElement).toBe(navigation);
    show(changes, { source, tipJump: 1 });
    show(changes, { tipJump: 1 });
    expect(document.activeElement).toBe(file);
  } finally {
    navigation.remove();
  }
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
  const changes: GitChange[] = Array.from({ length: 500 }, (_, i) => ({
    path: "file-" + i, staged: ".", unstaged: "M", detail: tracked,
  }));
  const open = show(changes, { submodulesUnchecked: true });
  const list = present(host.querySelector<HTMLElement>(".kdg-working"), "working tree");
  present(list.querySelector<HTMLElement>('[data-change-index="0"]'), "first file").click();
  expect(list.querySelectorAll("li").length).toBeLessThan(500);
  expect(list.querySelector('[data-change-index="499"]')).toBeNull();
  present(list.querySelector<HTMLButtonElement>('[aria-label="Stage all"]'), "whole group").click();
  expect(changeIndex.mock.calls[0][2]).toEqual({ kind: "files", indices: changes.map((_, index) => index) });
  act(() => {
    list.scrollTop = list.scrollHeight - list.clientHeight;
    list.dispatchEvent(new Event("scroll"));
  });
  const last = present(list.querySelector('[data-change-index="499"]'), "last file");
  expect(last.closest("li")?.getAttribute("aria-posinset")).toBe("501");
  expect(last.closest("li")?.getAttribute("aria-setsize")).toBe("501");
  expect(list.querySelectorAll('[tabindex="0"]')).toHaveLength(1);
  show(changes, { source: open.mock.calls[0][0] });
  expect(list.scrollTop).toBeLessThan(30);
  show([]);
  expect(host.querySelector("li")).toBeNull();
  expect(host.querySelector('[role="status"]')?.textContent).toBe("Working tree clean");
  show([], { folder: true });
  expect(host.querySelector('[role="status"]')?.textContent).toBe("No changes in this folder");
  for (const folder of [false, true]) {
    show([], { folder, submodulesUnchecked: true });
    const status = present(host.querySelector('[role="status"]'), "partial status");
    expect(status.textContent).toMatch(/submodule/i);
    expect(status.textContent).not.toMatch(/clean|no changes/i);
    expect(host.querySelector("li, [data-git-index]")).toBeNull();
  }
});
