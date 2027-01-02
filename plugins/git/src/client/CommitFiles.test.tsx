// @vitest-environment happy-dom
import type {
  GitChange, GitCommitChange, GitCommitPage, GitCommitRange, GitComparison, GitGraphPage, GitGraphRow, GitName, GitOperations,
  GitReference, GitResult,
} from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { CommitFiles, RangeFiles } from "./CommitFiles";
import { gitView } from "./view";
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
  return { kind: "commit", scope: "scope", version: "refs", oid: commit, selection, index, path: "file-" + index,
    location: { oid: commit, parent: null, key: JSON.stringify([null, "file-" + index]) } };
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
    branchSummary: vi.fn<GitOperations["branchSummary"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    syncOptions: vi.fn<GitOperations["syncOptions"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    startSync: vi.fn<GitOperations["startSync"]>().mockResolvedValue({ ok: false, error: "stale" }),
    cancelSync: vi.fn<GitOperations["cancelSync"]>().mockResolvedValue(undefined),
    changes, discover: vi.fn(), snapshot: vi.fn(), conflict: vi.fn(), applyConflict: vi.fn(), planIntegration: vi.fn(), planBranch: vi.fn(), worktrees: vi.fn(), pickWorktreeParent: vi.fn(), openWorktree: vi.fn(), planWorktree: vi.fn(),
    remotes: vi.fn(), planRemote: vi.fn(), tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(), stashes: vi.fn(), planStash: vi.fn(), discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(), resetPoints: vi.fn(), planReset: vi.fn(), reflog: vi.fn(), planContact: vi.fn(), inspectContact: vi.fn(), acknowledgePush: vi.fn(), cancelContact: vi.fn(), startPlan: vi.fn(), saveResolution: vi.fn(), commit: vi.fn(), commitRequirements: vi.fn(), waitForChange: vi.fn(), close: vi.fn(), graph: vi.fn(),
    search: vi.fn(), tree: vi.fn(), file: vi.fn(), fileTrace: vi.fn(), planCommit: vi.fn(), publishCommit: vi.fn(), cancelCommit: vi.fn(),
    range: vi.fn(), exportPatch: vi.fn(), compareCommit: vi.fn(), review: vi.fn(), reviewAccess: vi.fn(), compareLocal: vi.fn(), changeIndex: vi.fn(),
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
  const compare = (left: string, right: string, current?: FileSource) => act(async () => {
    root.render(<RangeFiles git={git} scope="scope" version="refs" choice={{ kind: "direct", left, right }}
      invalidate={invalidate} open={open} navigation={current && { source: current, close, steps }} />);
  });
  return { git, show, compare, changes, invalidate, open, close, steps };
}

it("opens and steps through a direct range without a history row or a parent bookmark", async () => {
  const { git, compare, changes, open, steps } = fixture();
  const range = { commit, parent: parents[0] };
  vi.mocked(git.range).mockResolvedValueOnce(page(range, [added(0)], "more", "release"))
    .mockResolvedValueOnce(page(range, [added(1)], null, "release"));
  await compare(parents[0], commit);
  expect(host.textContent).not.toContain("Parent");
  await click("Added, file-0");
  const first: FileSource = { kind: "commit", scope: "scope", version: "refs", oid: commit,
    selection: "release", index: 0, path: "file-0" };
  expect(open.mock.calls[0][0]).toStrictEqual(first);
  await compare(parents[0], commit, first);
  expect(host.querySelector('[aria-current="true"]')?.getAttribute("data-change-index")).toBe("0");
  act(() => steps.current?.next?.());
  const second = { ...first, index: 1, path: "file-1" };
  expect(open).toHaveBeenLastCalledWith(second);
  await compare(parents[0], commit, second);
  act(() => step("Previous").click());
  expect(open).toHaveBeenLastCalledWith(first);
  expect(changes).not.toHaveBeenCalled();
  expect(git.range).toHaveBeenCalledTimes(2);
  expect(git.range).toHaveBeenLastCalledWith("scope", "refs", { kind: "direct", left: parents[0], right: commit }, "more");
});

it("retires a late range when either endpoint changes and exports only the new selection", async () => {
  const { git, compare, invalidate } = fixture();
  let finish!: (value: GitResult<GitCommitPage>) => void;
  vi.mocked(git.range).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }))
    .mockResolvedValueOnce(page({ parent: parents[1], commit }, [added(0)], null, "new"))
    .mockResolvedValueOnce(page({ parent: parents[1], commit: parents[1] }, [], null, "empty"));
  vi.mocked(git.exportPatch).mockResolvedValue({ ok: true, value: "saved" });
  await compare(parents[0], commit);
  await compare(parents[1], commit);
  await act(async () => finish({ ok: false, error: "revoked" }));
  expect(invalidate).not.toHaveBeenCalled();
  await click("Export patch…");
  expect(git.exportPatch).toHaveBeenCalledExactlyOnceWith("scope", "refs", "new", expect.any(MouseEvent));
  await compare(parents[1], parents[1]);
  expect(host.textContent).toContain("No file changes");
  expect(host.querySelector(".kdg-change, [data-git-export]")).toBeNull();
  expect(host.textContent).not.toContain("Patch saved.");
});

it("rejects a stale base even when the target matches and retries the requested range", async () => {
  const { git, compare } = fixture();
  vi.mocked(git.range).mockResolvedValueOnce(page({ parent: parents[1], commit }, [added(0)]))
    .mockResolvedValueOnce(page({ parent: parents[0], commit }, [added(0)], null, "retried"));
  await compare(parents[0], commit);
  expect(host.querySelector(".kdg-change, [data-git-export]")).toBeNull();
  expect(host.textContent).toContain("File list expired.");
  await click("Retry");
  expect(host.querySelector("[data-git-export]")?.getAttribute("data-git-export")).toBe("retried");
});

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

function click(label: string) {
  const button = present([...host.querySelectorAll("button")].find(node => !node.closest("[inert]") &&
    (node.getAttribute("aria-label") === label || node.textContent === label)), label);
  return act(async () => button.click());
}

const original: GitGraphRow = {
  oid: commit, parents, subject: "Selected", author: "Alice", timestamp: 0, authorTruncated: false, subjectTruncated: false,
};
const origin = { ...original, oid: "e".repeat(40), parents: [], subject: "Original version", author: "Bob" };

async function inspectView(change: GitCommitChange, local: GitChange[] = [], rows = [original], solo?: GitReference) {
  const { git: operations, changes } = fixture();
  const git: GitOperations = { ...operations, ...(solo && { supportsBranchSolo: true as const }) };
  vi.mocked(git.remotes).mockResolvedValue({ ok: true, value: [] });
  vi.mocked(git.worktrees).mockResolvedValue({ ok: true, value: [] });
  const head = { kind: "detached" as const, oid: commit };
  let graphVersion = "refs";
  git.discover = async () => ({ ok: true, value: { scope: "scope", checkoutId: "checkout", head, extent: "checkout", linked: false } });
  git.snapshot = async () => ({ ok: true, value: {
    scope: "scope", version: "dirty", head, changes: local, submodulesUnchecked: false,
    repository: { graphVersion, refs: [
      ...(solo ? [solo] : []),
      ...(graphVersion === "updated" ? [{ name: "refs/tags/release", oid: commit, commit, upstream: null, symbolic: null }] : []),
    ],
      upstream: null, ahead: null, behind: null, resolved: [], operation: { kind: "none" } },
  } });
  git.waitForChange = () => new Promise(() => {});
  git.graph = async (_scope, version) => ({ ok: true, value: { scope: "scope", version: solo ? version : "refs", rows, next: null } });
  changes.mockImplementation(async (_scope, _version, range) => page(range, [change]));
  vi.mocked(git.file).mockImplementation(async (scope, version, _commit, path) => ({
    ok: true, value: { scope, version, file: { ...side(path), content: { kind: "text", text: "first\nsecond\n" } } },
  }));
  vi.mocked(git.compareCommit).mockResolvedValue({ ok: false, error: "unavailable" });
  const panel = {
    place: "panel" as const, interactive: true, selectedPaneId: null,
    workspace: { id: "ws", instance: "one", name: "Project", cwd: "/root", teams: [], panes: [] },
  };
  const view = gitView(git, { writeText: vi.fn() }).create(panel);
  const unpin = pinListViewport("kdg-commits", 204, 640, 34);
  const old = restore;
  restore = () => { view.dispose(); unpin(); old(); };
  await act(async () => root.render(<view.Component />));
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-commit"), "commit").click());
  return { git, view, panel, refresh: (version: string) => act(async () => {
    graphVersion = version;
    window.dispatchEvent(new Event("focus"));
  }) };
}

async function inspect(change: GitCommitChange, local: GitChange[] = [], rows = [original]) {
  return (await inspectView(change, local, rows)).git;
}

it("reopens the same merge file through the new selection and forgets a missing file", async () => {
  const { git, view, panel } = await inspectView(added(0));
  const range = { commit, parent: parents[1] };
  act(() => present(pickerNamed("Compare with", host), "parent picker").click());
  await act(async () => present(document.querySelectorAll<HTMLButtonElement>('[role="option"]')[1], "second parent").click());
  vi.mocked(git.compareCommit).mockReturnValueOnce(new Promise(() => {}));
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-change"), "changed file").click());
  const signal = vi.mocked(git.compareCommit).mock.calls[0][4];
  await act(async () => view.update({ place: "hidden" }));
  expect(signal?.aborted).toBe(true);
  expect(host.querySelector(".kdg-panel")).toBeNull();
  vi.mocked(git.changes).mockResolvedValueOnce(page(range, [{ ...added(1), index: 0 }, { ...added(0), index: 1 }], null, "fresh"));
  await act(async () => view.update(panel));
  expect(git.changes).toHaveBeenLastCalledWith("scope", "refs", range);
  expect(git.compareCommit).toHaveBeenLastCalledWith("scope", "refs", "fresh", 1, expect.any(AbortSignal));
  await act(async () => view.update({ place: "hidden" }));
  vi.mocked(git.changes).mockResolvedValueOnce(page(range, [added(1)], null, "other"));
  await act(async () => view.update(panel));
  expect(git.compareCommit).toHaveBeenCalledTimes(2);
  expect(host.querySelector(".kdg-preview")).toBeNull();
});

it.each(["restore", "refs reverted", "dismiss", "parent removed", "file removed"])("holds a historical diff through graph refresh: %s", async outcome => {
  const { git, refresh } = await inspectView(added(0));
  const range = { commit, parent: parents[1] };
  act(() => present(pickerNamed("Compare with", host), "parent picker").click());
  await act(async () => present(document.querySelectorAll<HTMLButtonElement>('[role="option"]')[1], "second parent").click());
  const comparison = (version: string): GitResult<GitComparison> => ({ ok: true, value: {
    scope: "scope", version, before: null, after: { ...side("file-0"), content: { kind: "text", text: "contents" } },
    edits: [{ before: 0, after: 0, removed: 0, added: 1 }],
  } });
  let finishDiff!: (value: GitResult<GitComparison>) => void;
  vi.mocked(git.compareCommit).mockResolvedValueOnce(comparison("refs"))
    .mockReturnValueOnce(new Promise(resolve => { finishDiff = resolve; }));
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-change"), "changed file").click());
  const previous = present(host.querySelector(".kdg-preview"), "diff");
  vi.mocked(git.changes).mockClear();
  await refresh("refs");
  expect(git.changes).not.toHaveBeenCalled();
  expect(git.compareCommit).toHaveBeenCalledOnce();
  let finishGraph!: (value: GitResult<GitGraphPage>) => void;
  git.graph = () => new Promise(resolve => { finishGraph = resolve; });
  await refresh("updated");
  expect(previous.isConnected).toBe(true);
  expect(previous.hasAttribute("inert")).toBe(true);
  expect(host.querySelector(".kdg-inspector")?.hasAttribute("inert")).toBe(true);
  expect(git.compareCommit).toHaveBeenCalledOnce();
  if (outcome === "dismiss") {
    await act(async () => { present(host.querySelector(".kdg-panel"), "panel")
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
  }
  const changes = outcome === "file removed" ? [] : [{ ...added(1), index: 0 }, { ...added(0), index: 1 }];
  vi.mocked(git.changes).mockImplementationOnce(async (scope, version, range) => ({
    ok: true, value: { scope, version, range, selection: "fresh", changes, next: null },
  }));
  const row = outcome === "parent removed" ? { ...original, parents: [parents[0]] } : original;
  const late = finishGraph;
  const version = outcome === "refs reverted" ? "refs" : "updated";
  if (outcome === "refs reverted") await refresh(version);
  await act(async () => finishGraph({ ok: true, value: { scope: "scope", version, rows: [origin, row], next: null } }));
  if (outcome !== "restore" && outcome !== "refs reverted") {
    expect(git.compareCommit).toHaveBeenCalledOnce();
    expect(host.querySelector(".kdg-preview")).toBeNull();
    return;
  }
  expect(git.changes).toHaveBeenLastCalledWith("scope", version, range);
  expect(git.compareCommit).toHaveBeenLastCalledWith("scope", version, "fresh", 1, expect.any(AbortSignal));
  expect(previous.isConnected && previous.hasAttribute("inert")).toBe(true);
  await act(async () => finishDiff(comparison(version)));
  if (outcome === "refs reverted") {
    await act(async () => late({ ok: true, value: { scope: "scope", version: "updated", rows: [origin], next: null } }));
    expect(git.compareCommit).toHaveBeenCalledTimes(2);
  }
  expect(host.querySelector(".kdg-preview")?.hasAttribute("inert")).toBe(false);
  expect(host.querySelector(".kdg-preview .kdg-target")?.textContent).toBe("file-0");
});

it("keeps Solo's chosen merge parent and reopens its diff after confirming the reading window", async () => {
  const tip = { ...origin, parents: [original.oid] };
  const reference = { name: "refs/heads/feature", oid: tip.oid, commit: tip.oid, symbolic: null, upstream: null };
  const unpin = pinListViewport("kdg-nav-list", 312, 240, 26);
  const old = restore;
  restore = () => { unpin(); old(); };
  const { git, refresh } = await inspectView(added(0), [], [tip], reference);
  const query = { kind: "branchSolo", name: reference.name, oid: tip.oid };
  const comparison = vi.mocked(git.compareCommit);
  const changes = vi.mocked(git.changes);
  const search = vi.mocked(git.search);
  changes.mockImplementation(async (scope, version, range) => ({ ok: true, value: {
    scope, version, range, next: null, selection: version,
    changes: version === "reordered" ? [{ ...added(1), index: 0 }, { ...added(0), index: 1 }] : [added(0)],
  } }));
  comparison.mockImplementation(async (scope, version) => ({ ok: true, value: {
    scope, version, before: null, after: { ...side("file-0"), content: { kind: "text", text: "contents" } },
    edits: [{ before: 0, after: 0, removed: 0, added: 1 }],
  } }));
  search.mockResolvedValueOnce({ ok: true, value: { scope: "scope", version: "refs", rows: [tip], next: "next" } })
    .mockResolvedValueOnce({ ok: true, value: { scope: "scope", version: "refs", rows: [original], next: null } });
  await click("Git navigation");
  act(() => present(host.querySelector('button[aria-label="feature"]'), "branch")
    .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })));
  await act(async () => present([...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')]
    .find(button => button.textContent === "Solo branch"), "Solo command").click());
  expect(search).toHaveBeenLastCalledWith("scope", "refs", query, "next");
  await act(async () => present([...host.querySelectorAll<HTMLButtonElement>(".kdg-commit")]
    .find(button => button.title.includes(original.oid)), "merge from the second page").click());
  act(() => present(pickerNamed("Compare with", host), "parent picker").click());
  await act(async () => present(document.querySelectorAll<HTMLButtonElement>('[role="option"]')[1], "second parent").click());

  const range = { commit, parent: parents[1] };
  const confirmation = { ...query, after: original.oid };
  search.mockResolvedValueOnce({ ok: true, value: { scope: "scope", version: "updated", rows: [], next: null } });
  await refresh("updated");
  expect(changes).toHaveBeenLastCalledWith("scope", "updated", range);
  await click("Added, file-0");
  expect(comparison).toHaveBeenLastCalledWith("scope", "updated", "updated", 0, expect.any(AbortSignal));

  async function revalidate(version: string) {
    let finish!: (value: GitResult<GitGraphPage>) => void;
    search.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    await refresh(version);
    expect(search).toHaveBeenLastCalledWith("scope", version, confirmation);
    return (outcome: GitResult<GitGraphPage> = { ok: true, value: { scope: "scope", version, rows: [], next: null } }) =>
      act(async () => finish(outcome));
  }
  const openDiff = present(host.querySelector(".kdg-preview"), "open comparison");
  const confirm = await revalidate("reordered");
  expect(openDiff.isConnected && openDiff.hasAttribute("inert")).toBe(true);
  expect(comparison).toHaveBeenCalledOnce();
  expect(changes).toHaveBeenLastCalledWith("scope", "updated", range);
  await confirm();
  expect(changes).toHaveBeenLastCalledWith("scope", "reordered", range);
  expect(comparison).toHaveBeenLastCalledWith("scope", "reordered", "reordered", 1, expect.any(AbortSignal));
  expect(host.querySelector(".kdg-preview .kdg-target")?.textContent).toBe("file-0");

  const dismissed = await revalidate("dismissed");
  await act(async () => present(host.querySelector(".kdg-panel"), "panel")
    .dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  await dismissed();
  expect(comparison).toHaveBeenCalledTimes(2);
  expect(host.querySelector(".kdg-preview")).toBeNull();
  await click("Added, file-0");
  const revoked = await revalidate("revoked");
  await revoked({ ok: false, error: "revoked" });
  expect(comparison).toHaveBeenCalledTimes(3);
  expect(host.querySelector(".kdg-preview")).toBeNull();
  expect(search.mock.calls.slice(2)).toEqual([
    ["scope", "updated", confirmation], ["scope", "reordered", confirmation],
    ["scope", "dismissed", confirmation], ["scope", "revoked", confirmation],
  ]);
});

async function commitAction(label: string, index = 0) {
  act(() => { present(host.querySelectorAll(".kdg-commit")[index], "commit")
    .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })); });
  const command = present([...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')]
    .find(node => node.textContent === label), label);
  await act(async () => command.click());
}

it("replaces the entire file list when comparing the same working tree twice", async () => {
  const git = await inspect(added(0));
  const range = { commit: "d".repeat(40), parent: commit };
  vi.mocked(git.range).mockResolvedValueOnce(page(range, [added(0)], null, "first"))
    .mockResolvedValueOnce(page(range, [added(0)], null, "second"));
  vi.mocked(git.exportPatch).mockResolvedValue({ ok: true, value: "cancelled" });
  await commitAction("Compare with working tree");
  await commitAction("Compare with working tree");
  expect(host.querySelectorAll(".kdg-detail .kdg-change")).toHaveLength(1);
  await click("Export patch…");
  expect(git.exportPatch).toHaveBeenCalledExactlyOnceWith("scope", "refs", "second", expect.any(MouseEvent));
});

it("leaves a comparison when showing details for the already selected target", async () => {
  const git = await inspect(added(0), [], [original, origin]);
  vi.mocked(git.range).mockResolvedValue(page({ commit, parent: origin.oid }, []));
  await commitAction("Select for comparison", 1);
  await commitAction("Compare " + origin.oid.slice(0, 10) + " → this commit");
  expect(host.textContent).toContain("End comparison");
  await commitAction("Show commit details");
  expect(host.textContent).not.toContain("End comparison");
  expect(host.querySelector(".kdg-meta code")?.textContent).toBe(commit);
  expect(git.changes).toHaveBeenCalledTimes(2);
});

it("mounts just the visible untracked paths while the list is expanded", async () => {
  const local: GitChange[] = Array.from({ length: 4097 }, (_, index) => ({
    path: "extra-" + index, staged: "?", unstaged: "?", detail: { kind: "untracked" as const },
  }));
  const git = await inspect(added(0), local);
  vi.mocked(git.range).mockResolvedValue(page({ commit: "d".repeat(40), parent: commit }, [added(0)]));
  const unpin = pinListViewport("kdg-untracked", 120, 360, 24);
  try {
    await commitAction("Compare with working tree");
    const details = present(host.querySelector(".kdg-range details"), "paths");
    expect(details.textContent).toContain("4097");
    expect(details.querySelectorAll("li")).toHaveLength(0);
    const summary = present(details.querySelector("summary"), "untracked files");
    await act(async () => summary.click());
    const list = present(details.querySelector<HTMLElement>(".kdg-untracked"), "list");
    expect(list.textContent).toContain("extra-0");
    expect(list.querySelectorAll("li").length).toBeLessThan(100);
    await act(async () => {
      list.scrollTop = (local.length - 5) * 24;
      list.dispatchEvent(new Event("scroll"));
    });
    expect(list.textContent).toContain("extra-4096");
    await act(async () => summary.click());
    expect(details.querySelectorAll("li")).toHaveLength(0);
    expect(git.range).toHaveBeenCalledOnce();
  } finally {
    unpin();
  }
});

it("compares tracked WIP first and exports only the newly selected list after opting in", async () => {
  const git = await inspect(added(0), [{ path: "extra.txt", staged: "?", unstaged: "?", detail: { kind: "untracked" } }]);
  const range = { commit: "d".repeat(40), parent: commit };
  vi.mocked(git.range).mockResolvedValueOnce(page(range, [added(0)], null, "tracked"))
    .mockResolvedValueOnce(page(range, [added(0), added(1)], null, "all"));
  vi.mocked(git.exportPatch).mockResolvedValue({ ok: true, value: "cancelled" });
  await commitAction("Compare with working tree");
  const choice = { kind: "working", left: commit, version: "dirty", untracked: false };
  expect(git.range).toHaveBeenCalledWith("scope", "refs", choice, undefined);
  expect(host.querySelector(".kdg-range")?.textContent).toContain("Untracked files (1)");
  await act(async () => present(host.querySelector("summary"), "untracked files").click());
  await act(async () => present(host.querySelector<HTMLInputElement>(".kdg-range input"), "untracked").click());
  expect(git.range).toHaveBeenLastCalledWith("scope", "refs", { ...choice, untracked: true }, undefined);
  // The host checks the selection on the clicked button during this exact event.
  const save = present(host.querySelector<HTMLButtonElement>('button[data-git-export="all"]'), "export selection");
  const gesture = new MouseEvent("click", { bubbles: true });
  await act(async () => { save.dispatchEvent(gesture); });
  expect(git.exportPatch).toHaveBeenCalledWith("scope", "refs", "all", gesture);
  expect(vi.mocked(git.exportPatch).mock.calls[0][3]).toBe(gesture);
  expect(host.textContent).toContain("Export cancelled.");
  vi.mocked(git.compareCommit).mockReturnValueOnce(new Promise(() => {}));
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-change"), "change").click());
  expect(git.compareCommit).toHaveBeenCalledWith("scope", "refs", "all", 0, expect.any(AbortSignal));
  const signal = vi.mocked(git.compareCommit).mock.calls[0][4];
  expect(signal?.aborted).toBe(false);
  await click("Close diff");
  expect(signal?.aborted).toBe(true);
  await click("End comparison");
  expect(host.querySelector(".kdg-meta code")?.textContent).toBe(commit);
});

it("returns from an off-graph blame commit to the same byte path, page and scroll position", async () => {
  const git = await inspect(added(0));
  const path = { bytes: [100, 47, 255] };
  const entry = { ...side("d"), kind: "tree" as const, size: null };
  vi.mocked(git.tree).mockImplementation(async (scope, version, directory) => ({
    ok: true, value: { scope, version, commit: directory.commit, tree: "tree", next: null,
      entries: directory.path === "" ? [entry] : [{ ...entry, path, kind: "blob" }] },
  }));
  vi.mocked(git.fileTrace).mockImplementation(async (scope, version, _commit, _path, _mode, offset) => ({
    ok: true, value: { scope, version, rows: [origin], lines: [0], nextOffset: offset ? null : 1 },
  }));
  await click("Browse files");
  await click("Folder d");
  await click("File d/\\xff");
  await click("Blame");
  await click("Next page");
  expect(git.fileTrace).toHaveBeenLastCalledWith("scope", "refs", commit, path, "blame", 1);
  const list = present(host.querySelector<HTMLElement>('[aria-label="Line authors"]'), "attributions");
  const viewport = present(list.parentElement, "file history viewport");
  viewport.scrollLeft = 42;
  expect(list.textContent).toContain("second");
  const line = present(list.querySelector("button"), "line");
  await act(async () => line.click());
  expect(host.querySelector(".kdg-meta code")?.textContent).toBe(origin.oid);
  expect(list.closest("[inert]")).toBeTruthy();
  await click("Back to file");
  expect(host.querySelector(".kdg-meta code")?.textContent).toBe(commit);
  expect(list.closest("[inert]")).toBeNull();
  expect(viewport.scrollLeft).toBe(42);
  expect(document.activeElement).toBe(line);
  expect(git.file).toHaveBeenCalledExactlyOnceWith("scope", "refs", commit, path);
  expect(git.fileTrace).toHaveBeenCalledTimes(2);
  await click("Previous page");
  expect(host.querySelector('[aria-label="Line authors"]')?.textContent).toContain("first");
});

it("keeps the last readable history rows and explains why paging stopped", async () => {
  const git = await inspect(added(0));
  vi.mocked(git.fileTrace).mockResolvedValueOnce({
    ok: true, value: { scope: "scope", version: "refs", rows: [origin], lines: [], nextOffset: null, limited: true },
  });
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-change"), "change").click());
  await click("Open file");
  await click("History");
  const browser = present(host.querySelector(".kdg-revision"), "revision");
  expect(browser.textContent).toContain("Original version");
  expect(browser.textContent).toContain("File history limit reached");
  expect([...browser.querySelectorAll("button")].find(button => button.textContent === "Next page")?.disabled).toBe(true);
});

it("offers retry only for temporary file history and blame failures", async () => {
  const git = await inspect(added(0));
  vi.mocked(git.fileTrace)
    .mockResolvedValueOnce({ ok: false, error: "unavailable" })
    .mockResolvedValueOnce({ ok: false, error: "traceTooLarge" })
    .mockResolvedValueOnce({ ok: false, error: "traceUnsupported" });
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-change"), "change").click());
  await click("Open file");
  await click("History");
  const browser = present(host.querySelector(".kdg-revision"), "revision");
  await click("Retry");
  expect(browser.textContent).toContain("exceeds the size limit");
  expect(browser.textContent).not.toContain("Retry");
  await click("Blame");
  expect(browser.textContent).toContain("isn’t available for this file");
  expect(browser.textContent).not.toContain("Retry");
});

it("opens the deleted file and traces history and blame from the chosen merge parent", async () => {
  const git = await inspect({ ...added(0), kind: "deleted", after: null, before: side("gone") });
  vi.mocked(git.fileTrace).mockImplementation(async (scope, version) => ({
    ok: true, value: { scope, version, rows: [origin], lines: [0], nextOffset: null },
  }));
  act(() => present(pickerNamed("Compare with", host), "parent picker").click());
  await act(async () => present(document.querySelectorAll<HTMLButtonElement>('[role="option"]')[1], "second parent").click());
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-change"), "deletion").click());
  await click("Before deletion");
  expect(document.activeElement?.getAttribute("aria-label")).toBe("Close revision browser");
  expect(git.file).toHaveBeenCalledWith("scope", "refs", parents[1], "gone");
  await click("History");
  expect(git.fileTrace).toHaveBeenCalledWith("scope", "refs", parents[1], "gone", "history", 0);
  expect(host.querySelector(".kdg-revision")?.textContent).toContain("Deleted at " + commit.slice(0, 9));
  expect(host.querySelector('[aria-label="File history"]')?.textContent).toContain("Original version");
  await click("Blame");
  expect(git.fileTrace).toHaveBeenLastCalledWith("scope", "refs", parents[1], "gone", "blame", 0);
  const list = present(host.querySelector('[aria-label="Line authors"]'), "blame");
  await act(async () => present(list.querySelector("button"), "prior commit").click());
  expect(host.querySelector(".kdg-meta code")?.textContent).toBe(origin.oid);
  await click("Back to file");
  expect(host.querySelector('[aria-label="Line authors"]')).toBe(list);
  expect(document.activeElement?.closest(".kdg-revision")).toBeTruthy();
  expect(git.changes).toHaveBeenLastCalledWith("scope", "refs", { commit, parent: parents[1] });
  expect(pickerNamed("Compare with", host)?.textContent).toContain("Parent 2");
  await act(async () => {
    document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  });
  expect(host.querySelector(".kdg-revision")).toBeNull();
  expect(host.querySelector(".kdg-meta code")?.textContent).toBe(commit);
  expect(document.activeElement?.textContent).toBe("Browse files");
});

it.each(["once", "twice", "revoked", "replaced"])("restores a second-page commit file after hiding at scroll zero (%s)", async mode => {
  const { git, view, panel } = await inspectView(added(0), [], [origin]);
  const discover = git.discover;
  await act(async () => view.update({ place: "hidden" }));
  let next = "old";
  let finishAbandoned: (() => void) | undefined;
  const walk = vi.fn<GitOperations["graph"]>().mockImplementation(async (scope, version, cursor) => {
    const result = { ok: true, value: {
      scope, version, rows: cursor === next ? [original] : [origin], next: cursor ? null : next,
    } } as const;
    if (cursor === "abandoned") {
      if (mode === "revoked") return { ok: false, error: "revoked" };
      return new Promise(resolve => { finishAbandoned = () => resolve(result); });
    }
    return result;
  });
  git.graph = walk;
  await act(async () => view.update(panel));
  const second = present(host.querySelectorAll<HTMLButtonElement>(".kdg-commit")[1], "second row");
  await act(async () => second.click());
  expect(host.querySelector(".kdg-meta code")?.textContent).toBe(commit);
  act(() => present(pickerNamed("Compare with", host), "parent picker").click());
  await act(async () => present(document.querySelectorAll<HTMLButtonElement>('[role="option"]')[1], "second parent").click());
  vi.mocked(git.compareCommit).mockResolvedValue({ ok: true, value: {
    scope: "scope", version: "refs", before: null, after: { ...side("file-0"), content: { kind: "text", text: "contents" } },
    edits: [{ before: 0, after: 0, removed: 0, added: 1 }],
  } });
  await click("Added, file-0");
  expect(host.querySelector(".kdg-preview .kdg-target")?.textContent).toBe("file-0");
  expect(host.querySelector(".kdg-commits")?.scrollTop).toBe(0);
  await act(async () => view.update({ place: "hidden" }));
  if (mode !== "once") {
    next = "abandoned";
    await act(async () => view.update(panel));
    expect(walk).toHaveBeenLastCalledWith("scope", "refs", next);
    expect(host.querySelector(".kdg-preview")).toBeNull();
    await act(async () => view.update({ place: "hidden" }));
    const reads = walk.mock.calls.length;
    const comparisons = vi.mocked(git.compareCommit).mock.calls.length;
    await act(async () => finishAbandoned?.());
    expect(walk).toHaveBeenCalledTimes(reads);
    expect(git.compareCommit).toHaveBeenCalledTimes(comparisons);
    if (mode === "replaced") {
      git.discover = async (...args) => {
        const result = await discover(...args);
        return result.ok ? { ok: true, value: { ...result.value, checkoutId: "replacement" } } : result;
      };
    }
  }
  next = "fresh";
  vi.mocked(git.changes).mockImplementation(async (_scope, _version, range) => page(range, [added(0)], null, "new"));
  await act(async () => view.update(panel));
  expect(host.querySelector(".kdg-commits")?.scrollTop).toBe(0);
  if (mode === "revoked" || mode === "replaced") {
    expect(host.querySelector(".kdg-preview")).toBeNull();
    expect(git.compareCommit).toHaveBeenCalledOnce();
    return;
  }
  expect(host.querySelector(".kdg-meta code")?.textContent).toBe(commit);
  expect(host.querySelector(".kdg-preview .kdg-target")?.textContent).toBe("file-0");
  expect(git.changes).toHaveBeenLastCalledWith("scope", "refs", { commit, parent: parents[1] });
  expect(git.compareCommit).toHaveBeenLastCalledWith("scope", "refs", "new", 0, expect.any(AbortSignal));
  if (mode === "twice") {
    await act(async () => { present(host.querySelector(".kdg-panel"), "panel")
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-commit"), "first row").click());
    await act(async () => view.update({ place: "hidden" }));
    await act(async () => view.update(panel));
    expect(host.querySelector(".kdg-meta code")?.textContent).toBe(origin.oid);
    expect(host.querySelector(".kdg-preview")).toBeNull();
    expect(git.compareCommit).toHaveBeenCalledTimes(2);
    return;
  }
  await act(async () => view.update({ place: "hidden" }));
  git.graph = async (scope, version) => ({ ok: true, value: { scope, version, rows: [origin], next: null } });
  await act(async () => view.update(panel));
  expect(host.querySelector(".kdg-preview")).toBeNull();
  expect(host.querySelector(".kdg-meta code")).toBeNull();
});
