// @vitest-environment happy-dom
import type {
  GitCommitChange, GitCommitPage, GitCommitRange, GitGraphRow, GitName, GitOperations, GitResult,
} from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { CommitFiles } from "./CommitFiles";
import type { FileSource, OpenFile } from "./filePreview";
import type { Steps } from "./FileSteps";

const commit = "c".repeat(40);
const parents = ["a".repeat(40), "b".repeat(40)];
const side = (path: GitName) => ({ path, mode: 0o100644, oid: "d".repeat(40) });
const added = (index: number): GitCommitChange => ({
  kind: "added", index, score: null, before: null, after: side("file-" + index),
});
function page(range: GitCommitRange, changes: GitCommitChange[], next: string | null = null, selection = "list"): GitResult<GitCommitPage> {
  return { ok: true, value: { scope: "scope", version: "refs", range, selection, changes, next } };
}

function source(index: number, selection = "list"): FileSource {
  return { kind: "commit", scope: "scope", version: "refs", oid: commit, selection, index, path: "file-" + index };
}

function step(direction: "Previous" | "Next") {
  return present(host.querySelector<HTMLButtonElement>('[title="' + direction + ' file"]'), direction);
}

let root: Root;
let host: HTMLDivElement;
let restore: () => void;

beforeEach(() => {
  installResizeObserver();
  restore = pinListViewport("kdg-working", 280, 360, 28);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  restore();
});

function fixture() {
  const changes = vi.fn<GitOperations["changes"]>();
  const git: GitOperations = {
    changes, discover: vi.fn(), snapshot: vi.fn(), conflict: vi.fn(), applyConflict: vi.fn(), planIntegration: vi.fn(), planBranch: vi.fn(), remotes: vi.fn(), planRemote: vi.fn(), startPlan: vi.fn(), saveResolution: vi.fn(), commit: vi.fn(), commitRequirements: vi.fn(), waitForChange: vi.fn(), close: vi.fn(), graph: vi.fn(),
    search: vi.fn(), tree: vi.fn(), file: vi.fn(), fileTrace: vi.fn(), compareCommit: vi.fn(), compareLocal: vi.fn(), changeIndex: vi.fn(),
  };
  const invalidate = vi.fn();
  const open = vi.fn<OpenFile>();
  const close = vi.fn();
  const steps: { current: Steps | null } = { current: null };
  const show = (parents: string[], current?: FileSource) => act(async () => {
    const row: GitGraphRow = {
      oid: commit, parents, subject: "Commit", timestamp: 0, author: "A", subjectTruncated: false, authorTruncated: false,
    };
    root.render(<CommitFiles git={git} scope="scope" version="refs" row={row} invalidate={invalidate} open={open}
      navigation={current && { source: current, close, steps }} />);
  });
  return { show, changes, invalidate, open, close, steps };
}

it("steps across a loading page once and back through the same file selection", async () => {
  const { changes, show, open, steps } = fixture();
  const range = { commit, parent: null };
  let resolve!: (result: GitResult<GitCommitPage>) => void;
  changes.mockResolvedValueOnce(page(range, Array.from({ length: 128 }, (_, i) => added(i)), "next"))
    .mockReturnValueOnce(new Promise(done => { resolve = done; }));
  await show([], source(127));
  expect(host.querySelector('[aria-current="true"] .kdg-path')?.textContent).toBe("file-127");
  expect(changes.mock.calls[1]).toEqual(["scope", "refs", range, "next"]);
  act(() => step("Next").click());
  expect(open).not.toHaveBeenCalled();
  await act(async () => resolve(page(range, [added(128)])));
  expect(open.mock.calls).toEqual([[source(128)]]);
  await show([], source(128));
  expect(step("Next").disabled).toBe(true);
  expect(steps.current?.next).toBeUndefined();
  act(() => step("Previous").click());
  expect(open).toHaveBeenLastCalledWith(source(127));
  expect(changes).toHaveBeenCalledTimes(2);
});

it("does not jump to a late page after choosing another file", async () => {
  const { show, changes, open, steps } = fixture();
  const range = { commit, parent: null };
  let resolve!: (result: GitResult<GitCommitPage>) => void;
  changes.mockResolvedValueOnce(page(range, [added(0), added(1)], "next"))
    .mockReturnValueOnce(new Promise(done => { resolve = done; }));
  await show([], source(1));
  act(() => step("Next").click());
  await show([], source(0));
  await act(async () => resolve(page(range, [added(2)])));
  expect(open).not.toHaveBeenCalled();
  expect(step("Previous").disabled).toBe(true);
  act(() => steps.current?.next?.());
  expect(open).toHaveBeenCalledWith(source(1));
  await show([], source(0, "another-selection"));
  expect(host.querySelector('[aria-current="true"]')).toBeNull();
  expect(steps.current).toBeNull();
});

it("returns to the unmounted file on close only within the same selection", async () => {
  const { show, changes } = fixture();
  const range = { commit, parent: null };
  changes.mockResolvedValueOnce(page(range, Array.from({ length: 128 }, (_, i) => added(i))));
  const first = source(0);
  await show([], first);
  const list = present(host.querySelector<HTMLElement>(".kdg-working"), "changed files");
  const scrollAway = () => act(() => {
    list.scrollTop = 3080;
    list.dispatchEvent(new Event("scroll"));
  });
  scrollAway();
  await show([], first);
  expect(list.querySelector('[data-change-index="0"]')).toBeNull();
  await show([]);
  expect(list.scrollTop).toBe(0);
  expect(document.activeElement?.getAttribute("data-change-index")).toBe("0");

  await show([], first);
  step("Next").focus();
  scrollAway();
  await show([], source(0, "another-selection"));
  await show([]);
  expect(list.scrollTop).toBe(3080);
  expect(list.querySelector('[data-change-index="0"]')).toBeNull();
});

it("paginates a root from the empty tree without replacing earlier files", async () => {
  const { changes, show } = fixture();
  const range = { commit, parent: null };
  changes.mockResolvedValueOnce(page(range, Array.from({ length: 128 }, (_, i) => added(i)), "next"))
    .mockResolvedValueOnce(page(range, [added(128)]));
  await show([]);
  expect(changes.mock.calls).toEqual([["scope", "refs", range]]);
  const list = present(host.querySelector<HTMLElement>(".kdg-working"), "changed files");
  expect(list.querySelectorAll("li").length).toBeLessThan(128);
  await act(async () => {
    list.scrollTop = list.scrollHeight - list.clientHeight;
    list.dispatchEvent(new Event("scroll"));
  });
  expect(changes.mock.calls[1]).toEqual(["scope", "refs", range, "next"]);
  expect(list.querySelector('[data-change-index="127"]')?.textContent).toContain("file-127");
  expect(list.querySelector('[data-change-index="128"]')?.textContent).toContain("file-128");
});

it("keeps the chosen merge parent through WIP and ignores the retired parent's late failure", async () => {
  const { show, changes, invalidate, close } = fixture();
  let resolve!: (result: GitResult<GitCommitPage>) => void;
  const second = { commit, parent: parents[1] };
  changes.mockReturnValueOnce(new Promise(done => { resolve = done; })).mockResolvedValueOnce(page(second, [{
    kind: "renamed", index: 0, score: 100, before: side({ bytes: [254] }), after: side({ bytes: [255] }),
  }]));
  await show(parents, source(0));
  act(() => present(pickerNamed("Compare with", host), "parent picker").click());
  await act(async () => {
    present(document.querySelectorAll<HTMLButtonElement>('[role="option"]')[1], "second parent").click();
  });
  expect(close).toHaveBeenCalledTimes(1);
  await show([...parents]);
  await act(async () => resolve({ ok: false, error: "revoked" }));
  expect(invalidate).not.toHaveBeenCalled();
  expect(changes.mock.calls).toEqual([
    ["scope", "refs", { commit, parent: parents[0] }], ["scope", "refs", second],
  ]);
  expect(host.querySelector(".kdg-path")?.textContent).toBe("\\xfe → \\xff");
});

it.each(["expired", "replaced"])("restarts a comparison when the next page is %s", async reason => {
  const { show, changes, invalidate, close } = fixture();
  const range = { commit, parent: parents[0] };
  changes.mockResolvedValueOnce(page(range, [added(0)], "expired"))
    .mockResolvedValueOnce(reason === "expired" ? { ok: false, error: "stale" } : page(range, [added(1)], null, "other"))
    .mockResolvedValueOnce({ ok: false, error: "changed" });
  await show([parents[0]], source(0));
  expect(invalidate).not.toHaveBeenCalled();
  expect(host.querySelector('[data-change-index="1"]')).toBeNull();
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-note button"), "retry").click());
  expect(close).toHaveBeenCalledTimes(1);
  expect(changes.mock.calls[2]).toEqual(["scope", "refs", range]);
  expect(host.querySelector(".kdg-change")).toBeNull();
  expect(invalidate).toHaveBeenCalledWith("scope", "changed");
});
