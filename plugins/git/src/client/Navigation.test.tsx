// @vitest-environment happy-dom
import type { GitSetupAccess, GitPendingPush, GitAdvertisement, GitBranchPlan, GitContact, GitNotice, GitOperations, GitProjectWorktrees, GitReference, GitRemote, GitResult, GitSnapshot, GitWorktree, VisibleView, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { pickerName, pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Navigation } from "./Navigation";
import { operationOptions } from "./resolutionOptions";
import { referenceIndex } from "./navigationModel";
import { readGroupHeights, type GroupHeights } from "./groupHeights";
import { gitView } from "./view";
import { NavigationForm } from "./NavigationForm";
import { IntegrationPreview } from "./IntegrationPreview";

const workspace: WorkspaceSnapshot = {
  id: "ws", instance: "one", name: "Project", cwd: "/root",
  teams: [{ id: "one", name: "First", cwd: "/team", branch: "topic" }, { id: "two", name: "Pending" }],
  panes: [{ id: "other", name: "Other", agentType: "test", cwd: "/unassigned" }],
};
const ref = (name: GitReference["name"]): GitReference => ({
  name, oid: "c".repeat(40), commit: "c".repeat(40), symbolic: null, upstream: null,
});
const snapshot = (refs: GitReference[]): GitSnapshot => ({
  submodulesUnchecked: false,
  scope: "scope", version: "status", changes: [], head: { kind: "branch", branch: "topic", oid: "c".repeat(40) },
  repository: { graphVersion: "v", refs, resolved: [], operation: { kind: "none" }, upstream: null, ahead: null, behind: null },
});

let host: HTMLDivElement;
let root: Root;
let restore: () => void;
let dispose: (() => void) | undefined;

beforeEach(() => {
  installResizeObserver();
  restore = pinListViewport("kdg-nav-list", 312, 240, 26);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  dispose?.();
  dispose = undefined;
  host.remove();
  restore();
});

function show(state?: GitSnapshot, teamId?: string) {
  const handlers = { onFold: vi.fn(), onTarget: vi.fn(), onReference: vi.fn(), onMenu: vi.fn() };
  const { groups } = referenceIndex(state);
  act(() => root.render(<Navigation {...handlers} workspace={workspace} teamId={teamId} referenceGroups={groups} />));
  return handlers;
}

function item(name: string) {
  return present([...host.querySelectorAll<HTMLButtonElement>(".kdg-nav-item")]
    .find(button => button.getAttribute("aria-label") === name), name);
}

function key(target: Element, value: string, shiftKey = false) {
  act(() => { target.dispatchEvent(new KeyboardEvent("keydown", { key: value, shiftKey, bubbles: true, cancelable: true })); });
}

function filter(text: string) {
  const input = present(host.querySelector<HTMLInputElement>(".kdg-nav-filter input"), "navigation filter");
  const set = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
  act(() => {
    set.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  return input;
}

it("allows switching only between assigned directories even without a repository snapshot", () => {
  const { onTarget, onMenu } = show();
  expect([...host.querySelectorAll(".kdg-nav-item")].map(el => el.getAttribute("aria-label"))).toEqual(["Project", "First"]);
  act(() => item("First").click());
  expect(item("First").getAttribute("aria-pressed")).toBe("true");
  expect(item("Project").getAttribute("aria-current")).toBe("true");
  expect(onTarget).not.toHaveBeenCalled();
  key(item("First"), "F10", true);
  expect(onMenu).toHaveBeenCalledWith({ x: 12, y: 312 }, { teamId: "one" });
  key(item("First"), "Enter");
  expect(onTarget).toHaveBeenCalledWith("one");
  const next = show(undefined, "one");
  act(() => { item("Project").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  expect(next.onTarget).toHaveBeenCalledWith(undefined);
});

it.each(["click", "contextmenu"])("moves Enter from the filter to the second result on %s", event => {
  const second = ref("refs/heads/fix-two");
  const { onReference, onMenu } = show(snapshot([ref("refs/heads/fix-one"), second]));
  const input = filter("fix-");
  const button = item("fix-two");
  let menuTarget: Element | null = null;
  onMenu.mockImplementation(() => { menuTarget = document.activeElement; });
  act(() => {
    input.focus();
    button.dispatchEvent(new MouseEvent(event, { bubbles: true, cancelable: true }));
  });
  if (event === "contextmenu") expect(menuTarget).toBe(button);
  expect(onReference).not.toHaveBeenCalled();
  key(present(document.activeElement, "keyboard target"), "Enter");
  expect(onReference).toHaveBeenCalledExactlyOnceWith(second);
});

it("groups nested tags at the commit and keeps tags without a local commit available to copy", () => {
  const inner = { ...ref("refs/tags/inner"), oid: "a".repeat(40) };
  const outer = { ...ref("refs/tags/outer"), oid: "b".repeat(40) };
  const tree = { ...ref("refs/tags/tree"), oid: "d".repeat(40), commit: null };
  const state = snapshot([inner, outer, tree]);
  const { labels } = referenceIndex(state);
  expect([...labels]).toEqual([["c".repeat(40), ["HEAD", "tag inner", "tag outer"]]]);
  const { onReference, onMenu } = show(state);
  key(item("outer"), "Enter");
  expect(onReference).toHaveBeenCalledExactlyOnceWith(outer);
  const target = item("tree");
  expect(target.textContent).toContain("No local commit");
  key(target, "Enter");
  expect(onReference).toHaveBeenCalledTimes(1);
  key(target, "ContextMenu");
  expect(onMenu).toHaveBeenCalledWith(expect.anything(), tree);
});

it("indexes each raw name once for both the graph badges and the sidebar", () => {
  const names = ["refs/heads/topic", "refs/remotes/origin/topic", "refs/tags/release"];
  const read = vi.fn((name: string) => name);
  const state = snapshot(names.map(name => ({ ...ref(name), get name() { return read(name); } })));
  present(state.repository, "repository").upstream = "origin/topic";
  const { labels, groups } = referenceIndex(state);
  expect(labels.get("c".repeat(40))).toEqual(["HEAD", "topic", "↑ origin/topic", "tag release"]);
  expect(groups.branches[0].current).toBe(true);
  expect(read).toHaveBeenCalledTimes(names.length);
});

it("uses the original raw Git reference for selection, menus and activation across groups", () => {
  const raw = ref({ bytes: [...new TextEncoder().encode("refs/heads/topic-"), 255] });
  const remote = ref("refs/remotes/origin/topic");
  const tag = ref("refs/tags/release");
  const { onReference, onMenu } = show(snapshot([raw, ref("refs/heads/topic"), remote, tag, ref("refs/stash")]));
  expect(host.textContent).not.toContain("stash");
  expect(item("topic").getAttribute("aria-current")).toBe("true");
  const button = item("topic-\\xff");
  act(() => button.click());
  expect(onReference).not.toHaveBeenCalled();
  const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 45, clientY: 72 });
  act(() => { button.dispatchEvent(event); });
  expect(event.defaultPrevented).toBe(true);
  expect(onMenu).toHaveBeenCalledWith({ x: 45, y: 72 }, raw);
  key(button, "Enter");
  expect(onReference.mock.calls[0][0]).toBe(raw);
  key(item("origin/topic"), "Enter");
  expect(onReference.mock.calls[1][0]).toBe(remote);
  act(() => { item("release").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  expect(onReference.mock.calls[2][0]).toBe(tag);
});

it("animates only manual folds and reverses a fast keyboard and mouse toggle in place", () => {
  vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame", "performance"] });
  try {
    const box = () => host.querySelector<HTMLElement>(".kdg-nav-rows > [style*='overflow: clip']");
    const height = () => Number.parseFloat(present(box(), "moving group").style.height);
    const refs = [ref("refs/heads/topic"), ref("refs/heads/next"),
      ...Array.from({ length: 60 }, (_, i) => ref("refs/remotes/origin/other-" + i))];
    show(snapshot([ref("refs/heads/removed"), ...refs]));
    show(snapshot(refs));
    expect(box()).toBeNull();
    const list = present(host.querySelector('[data-nav-area="remoteBranches"] .kdg-nav-list'), "remote list");
    act(() => {
      list.scrollTop = 52;
      list.dispatchEvent(new Event("scroll"));
    });
    const group = present([...host.querySelectorAll<HTMLButtonElement>(".kdg-nav-group")]
      .find(button => button.textContent?.includes("Local branches")), "branches");
    group.focus();
    key(group, "ArrowLeft");
    const start = height();
    act(() => { vi.advanceTimersByTime(48); });
    const midway = height();
    expect(midway).toBeGreaterThan(0);
    expect(midway).toBeLessThan(start);
    act(() => group.click());
    expect(height()).toBeCloseTo(midway);
    act(() => { vi.advanceTimersByTime(300); });
    expect(box()).toBeNull();
    expect(document.activeElement).toBe(group);
    expect(list.scrollTop).toBe(52);
    expect(item("topic").closest("[inert]")).toBeNull();
    filter("next");
    expect(box()).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

it("resizes two visible lists across a folded heading without committing intermediate or cancelled sizes", () => {
  const refs = Array.from({ length: 1000 }, (_, i) => ref("refs/heads/feature-" + i));
  const trees = Array.from({ length: 10 }, (_, i) => ({ ...linked, id: "tree-" + i, path: "/copy/" + i }));
  const { groups } = referenceIndex(snapshot([...refs, ref("refs/remotes/origin/one"), ref("refs/tags/release")]));
  const save = vi.fn<(heights: GroupHeights) => void>();
  const render = (heights: GroupHeights) => act(() => root.render(
    <Navigation workspace={workspace} referenceGroups={groups} initialFolded={new Set(["remoteBranches"])}
      worktrees={{ list: { ok: true, value: trees }, visible: vi.fn(), open: vi.fn() }}
      onTarget={vi.fn()} onReference={vi.fn()} onMenu={vi.fn()} onFold={vi.fn()}
      groupHeights={heights} onGroupHeights={save} />,
  ));
  render({});
  const divider = present(host.querySelector<HTMLElement>('[role="separator"][aria-label="Resize Local branches and Tags"]'), "divider");
  const area = (group: string) => present(host.querySelector<HTMLElement>('[data-nav-area="' + group + '"]'), group);
  const branches = area("branches");
  const tags = area("tags");
  const other = area("directories");
  const initial = branches.style.flexGrow;
  const fixed = other.style.flexGrow;
  expect(host.querySelectorAll(".kdg-nav-item").length).toBeLessThan(100);
  expect(Number.parseFloat(area("remoteBranches").style.flexBasis)).toBe(0);
  // happy-dom has no pointer capture or flex layout.
  for (const pane of [branches, tags]) {
    vi.spyOn(pane, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 200, 156));
  }
  const capture = vi.fn();
  const release = vi.fn();
  Object.assign(divider, { setPointerCapture: capture, hasPointerCapture: () => true, releasePointerCapture: release });
  function pointer(type: string, clientY: number) {
    act(() => { divider.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 7, button: 0, clientY })); });
  }
  pointer("pointerdown", 120);
  pointer("pointermove", 68);
  expect(capture).toHaveBeenCalledWith(7);
  expect(Number(branches.style.flexGrow)).toBeLessThan(Number(initial));
  expect(other.style.flexGrow).toBe(fixed);
  expect(branches.hasAttribute("inert")).toBe(true);
  key(divider, "Escape");
  expect(branches.style.flexGrow).toBe(initial);
  expect(release).toHaveBeenCalledExactlyOnceWith(7);
  pointer("pointerdown", 120);
  pointer("pointermove", 68);
  pointer("lostpointercapture", 68);
  expect(branches.style.flexGrow).toBe(initial);
  expect(release).toHaveBeenCalledOnce();
  pointer("pointerdown", 120);
  pointer("pointercancel", 68);
  pointer("pointerup", 68);
  expect(release).toHaveBeenCalledTimes(2);
  pointer("pointerdown", 120);
  pointer("pointermove", 68);
  render({});
  pointer("pointerup", 68);
  expect(release).toHaveBeenCalledTimes(3);
  expect(branches.style.flexGrow).toBe(initial);
  pointer("pointerdown", 120);
  pointer("pointermove", 94);
  pointer("pointermove", 68);
  expect(save).not.toHaveBeenCalled();
  pointer("pointerup", 68);
  expect(save).toHaveBeenCalledOnce();
  const stored = readGroupHeights({ ...save.mock.calls[0][0], directories: -1, remotes: Infinity, unknown: 1 });
  expect(stored).toEqual(save.mock.calls[0][0]);
  render(stored);
  expect(Number(branches.style.flexGrow)).toBeLessThan(Number(initial));
  key(divider, "ArrowDown");
  expect(save.mock.calls[1][0].branches).toBeGreaterThan(present(stored.branches, "saved weight"));
  act(() => { divider.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  expect(save).toHaveBeenLastCalledWith({});
  filter("feature-99");
  expect(host.querySelector('[role="separator"]')).toBeNull();
  expect(save).toHaveBeenCalledTimes(3);
});

it("collapses without motion when reduced motion is requested", () => {
  const media = window.matchMedia("(prefers-reduced-motion: reduce)");
  Object.defineProperty(media, "matches", { value: true });
  const preference = vi.spyOn(window, "matchMedia").mockReturnValue(media);
  try {
    show();
    const group = present(host.querySelector<HTMLButtonElement>(".kdg-nav-group"), "directories");
    act(() => group.click());
    expect(group.getAttribute("aria-expanded")).toBe("false");
    expect(host.querySelector(".kdg-nav-item")).toBeNull();
  } finally {
    preference.mockRestore();
  }
});

it("moves focus beyond the rendered window and finds refs inside a folded group", () => {
  const refs = Array.from({ length: 2000 }, (_, i) => ref("refs/heads/feature-" + i));
  const { onReference } = show(snapshot(refs));
  // happy-dom does not dispatch scroll after the list moves scrollTop.
  const list = present(host.querySelector('[data-nav-area="branches"] .kdg-nav-list'), "branch list");
  expect(host.querySelectorAll(".kdg-nav-item").length).toBeLessThan(100);
  key(item("Project"), "End");
  act(() => { list.dispatchEvent(new Event("scroll")); });
  expect(document.activeElement).toBe(item("feature-1999"));
  key(item("feature-1999"), "Enter");
  expect(onReference).toHaveBeenCalledWith(refs[1999]);
  key(item("feature-1999"), "ArrowLeft");
  act(() => { list.dispatchEvent(new Event("scroll")); });
  const group = present(document.activeElement, "branch group");
  key(group, "ArrowLeft");
  expect(group.getAttribute("aria-expanded")).toBe("false");
  expect(host.querySelectorAll(".kdg-nav-item").length).toBeLessThan(100);
  const input = filter("FEATURE-1976");
  key(input, "ArrowDown");
  expect(document.activeElement).toBe(item("feature-1976"));
  key(item("feature-1976"), "Enter");
  expect(onReference).toHaveBeenLastCalledWith(refs[1976]);
  key(item("feature-1976"), "Escape");
  expect(input.value).toBe("");
  expect(document.activeElement).toBe(input);
});

async function client(refs: GitReference[] = [], configured: GitRemote[] = [], registered: GitWorktree[] = [],
  pendingPushes?: GitPendingPush[], setup?: GitSetupAccess, parents?: string[], projectWorktrees?: GitOperations["projectWorktrees"]) {
  const panel: VisibleView = { place: "panel", interactive: true, selectedPaneId: null,
    workspace: { ...workspace, teams: [{ ...workspace.teams[0], branch: "feature" }, { id: "two", name: "Pending", branch: "other" }] } };
  const state = snapshot(refs);
  const planBranch = vi.fn<GitOperations["planBranch"]>().mockImplementation(async (scope, version, action, target, reference) => ({
    ok: true, value: { kind: "branch", token: "fresh", scope, version, action, reference, target, branch: "topic", head: "c".repeat(40) },
  }));
  const startPlan = vi.fn<GitOperations["startPlan"]>().mockResolvedValue({ ok: true, value: "completed" });
  const discover = vi.fn<GitOperations["discover"]>().mockResolvedValue({
    ok: true, value: { scope: state.scope, checkoutId: "checkout", head: state.head, linked: false, extent: "checkout", pendingPushes },
  });
  if (setup) discover.mockResolvedValueOnce({ ok: false, error: "notCheckout", setup });
  const remotes = vi.fn<GitOperations["remotes"]>().mockResolvedValue({ ok: true, value: configured });
  const planRemote = vi.fn<GitOperations["planRemote"]>().mockImplementation(async (scope, version, action) => {
    if (!("name" in action)) {
      const branch = "branch" in action ? refs.find(r => r.name === "refs/heads/" + action.branch) : undefined;
      const reference = "merge" in action ? "refs/remotes/" + action.remote + "/" + action.merge.slice(11) : null;
      const tip = (name: string) => ({ reference: name, oid: refs.find(r => r.name === name)?.oid ?? null });
      const before = action.kind === "forgetTracking" ? reference : branch?.upstream;
      return { ok: true, value: {
        kind: "remote", action, scope, version, token: "tracking-plan", oldUrl: null, oldPush: null,
        tracking: { localOid: branch?.oid ?? null, before: typeof before === "string" ? tip(before) : null,
          after: action.kind === "setUpstream" && reference ? tip(reference) : null },
        branches: action.kind === "forgetTracking" ? ["topic"] : [], refs: [],
      } };
    }
    const old = configured.find(remote => remote.name === action.name);
    const clears = action.kind === "remove" || (action.kind === "setUrl" && action.url !== old?.url);
    return { ok: true, value: {
      kind: "remote", action, scope, version, token: "remote-plan", oldUrl: old?.url ?? null, oldPush: old?.push ?? null,
      branches: old && (action.kind !== "setUrl" || clears) ? ["topic"] : [], refs: clears ? ["refs/remotes/origin/topic"] : [],
    } };
  });
  const worktrees = vi.fn<GitOperations["worktrees"]>().mockResolvedValue({ ok: true, value: registered });
  const openWorktree = vi.fn<GitOperations["openWorktree"]>().mockResolvedValue({ ok: true, value: undefined });
  const pickWorktreeParent = vi.fn<GitOperations["pickWorktreeParent"]>().mockResolvedValue({ ok: true, value: "/parent" });
  const planWorktree = vi.fn<GitOperations["planWorktree"]>().mockImplementation(async (scope, version, action) => {
    const tree = "id" in action ? registered.find(t => t.id === action.id) : undefined;
    return { ok: true, value: {
      kind: "worktree", scope, version, action, token: "worktree-plan",
      path: "commit" in action ? action.path : tree?.path ?? "",
      branch: action.kind === "create" ? action.branch : tree?.branch ?? null,
      head: "commit" in action ? action.commit : tree?.head ?? "",
    } };
  });
  let token = 0;
  const planContact = vi.fn<GitOperations["planContact"]>().mockImplementation(async (scope, version, name, direction, access, purpose) => ({
    ok: true, value: { scope, version, name, direction, access, purpose, token: "check-" + ++token,
      address: access === "sshAgent" ? "ssh://example.test/normalized" : "https://example.test/normalized" },
  }));
  const inspectContact = vi.fn<GitOperations["inspectContact"]>();
  const cancelContact = vi.fn<GitOperations["cancelContact"]>().mockResolvedValue(undefined);
  const reflog = vi.fn<GitOperations["reflog"]>();
  let changed!: (notice: GitNotice) => void;
  const git: GitOperations = {
    branchSummary: vi.fn<GitOperations["branchSummary"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    syncOptions: vi.fn<GitOperations["syncOptions"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    startSync: vi.fn<GitOperations["startSync"]>().mockResolvedValue({ ok: false, error: "stale" }),
    cancelSync: vi.fn<GitOperations["cancelSync"]>().mockResolvedValue(undefined),
    tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(), stashes: vi.fn(), planStash: vi.fn(), discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(), resetPoints: vi.fn(), planReset: vi.fn(), reflog, worktrees, openWorktree, pickWorktreeParent, planWorktree,
    remotes, planRemote, planContact, inspectContact, cancelContact, acknowledgePush: vi.fn(),
    planBranch, startPlan, discover, snapshot: vi.fn<GitOperations["snapshot"]>().mockResolvedValue({ ok: true, value: state }),
    graph: async () => ({ ok: true, value: { scope: state.scope, version: "v", rows: parents ? [{
      oid: "d".repeat(40), parents, subject: "Selected change", subjectTruncated: false, author: "Test", authorTruncated: false, timestamp: 1,
    }] : [], next: null } }),
    projectWorktrees,
    waitForChange: () => new Promise(resolve => { changed = value => resolve({ ok: true, value }); }),
    close: vi.fn(), planIntegration: vi.fn(), commit: vi.fn(),
    commitRequirements: vi.fn(), applyConflict: vi.fn(), conflict: vi.fn(), saveResolution: vi.fn(),
    changeIndex: vi.fn(), search: vi.fn(), tree: vi.fn(), changes: vi.fn(), file: vi.fn(), fileTrace: vi.fn(), planCommit: vi.fn(), publishCommit: vi.fn(), cancelCommit: vi.fn(),
    range: vi.fn(), exportPatch: vi.fn(), compareCommit: vi.fn(), review: vi.fn(), reviewAccess: vi.fn(), compareLocal: vi.fn(),
  };
  const writeText = vi.fn();
  const view = gitView(git, { writeText }).create(panel);
  dispose = () => view.dispose();
  await act(async () => root.render(<view.Component />));
  const add = () => present(host.querySelector<HTMLButtonElement>('[data-create="branch"]'), "add branch");
  const confirm = () => host.querySelector<HTMLButtonElement>("button[data-git-plan]");
  const open = async () => {
    const toggle = present(host.querySelector<HTMLButtonElement>('[aria-label="Git navigation"]'), "toggle");
    if (toggle.getAttribute("aria-expanded") !== "true") await act(async () => toggle.click());
  };
  await open();
  function menu(label: string) {
    act(() => { item(label).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })); });
    return (command: string) => present([...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')]
      .find(button => button.textContent?.startsWith(command)), command);
  }
  async function review(name: string) {
    const input = present(host.querySelector<HTMLInputElement>(".kdg-branch-form input"), "branch name");
    const set = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
    act(() => {
      set.call(input, name);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(confirm()).toBeNull();
    await act(async () => formReviewButton().click());
  }
  return { add, confirm, menu, review, open, panel, view, reflog, planBranch, startPlan, discover, remotes, planRemote,
    worktrees, openWorktree, pickWorktreeParent, planWorktree, git, writeText, planContact, inspectContact, cancelContact,
    changed: (notice: GitNotice = "changed") => changed(notice) };
}

it("creates from HEAD with no listed branches, discards edited plans and consumes a real click once", async () => {
  const { add, review, planBranch, confirm, startPlan } = await client();
  expect(add().closest(".kdg-nav-group")).toBeNull();
  act(() => add().click());
  expect(host.querySelector("nav")?.hasAttribute("inert")).toBe(true);
  let finish!: (result: GitResult<GitBranchPlan>) => void;
  planBranch.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  await review("one");
  expect(planBranch).toHaveBeenCalledWith("scope", "status", { kind: "create", name: "one" }, "c".repeat(40), "refs/heads/topic");
  await review("two");
  expect(confirm()?.dataset.gitPlan).toBe("fresh");
  await review("three");
  await act(async () => finish({ ok: true, value: {
    kind: "branch", token: "late", scope: "scope", version: "status", action: { kind: "create", name: "one" },
    target: "c".repeat(40), reference: "refs/heads/topic", branch: "topic", head: "c".repeat(40),
  } }));
  const button = present(confirm(), "confirmed plan");
  const click = new MouseEvent("click", { bubbles: true });
  await act(async () => { button.dispatchEvent(click); button.click(); });
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "fresh", click);
  expect(confirm()).toBeNull();
});

it("retries the selected reflog source after a failed read without opening a branch plan", async () => {
  const { menu, reflog, planBranch } = await client([ref("refs/heads/topic")]);
  reflog.mockResolvedValueOnce({ ok: false, error: "unavailable" })
    .mockResolvedValueOnce({ ok: true, value: { truncated: false, entries: [] } });
  const show = menu("topic")("Show branch reflog");
  await act(async () => show.click());
  const retry = present([...host.querySelectorAll<HTMLButtonElement>(".kdg-reflog button")]
    .find(node => node.textContent === "Retry"), "retry");
  await act(async () => retry.click());
  expect(reflog.mock.calls).toEqual([["scope", "refs/heads/topic"], ["scope", "refs/heads/topic"]]);
  expect(host.textContent).toContain("No reflog entries available.");
  expect(planBranch).not.toHaveBeenCalled();
});

it("saves the old side of a reset on a new branch and disables missing objects", async () => {
  const { menu, reflog, planBranch, review, confirm, startPlan } = await client([ref("refs/heads/topic")]);
  const previous = "d".repeat(40);
  reflog.mockResolvedValue({ ok: true, value: {
    truncated: true, entries: [{ previous, previousAvailable: true, oid: "c".repeat(40), available: false,
      timestamp: 1234567890, author: "Example", reason: "reset" },
    { previous, previousAvailable: true, oid: "0".repeat(40), available: false,
      timestamp: 1234567880, author: "Example", reason: "branch" }],
  } });
  const show = menu("topic")("Show branch reflog");
  await act(async () => show.click());
  expect(reflog).toHaveBeenCalledWith("scope", "refs/heads/topic");
  expect(host.textContent).toContain("Only recent entries");
  expect(host.textContent).toContain("Removed");
  expect(host.querySelectorAll('[aria-label^="After "]')).toHaveLength(1);
  const missing = present(host.querySelector<HTMLButtonElement>('[aria-label^="After "]'), "missing");
  expect(missing.disabled).toBe(true);
  const old = present(host.querySelector<HTMLButtonElement>('[aria-label^="Before "]'), "old tip");
  await act(async () => old.click());
  await review("rescued");
  expect(planBranch).toHaveBeenCalledWith("scope", "status", { kind: "restore", name: "rescued" },
    previous, "refs/heads/topic");
  expect(startPlan).not.toHaveBeenCalled();
  await act(async () => present(confirm(), "save").click());
  expect(startPlan).toHaveBeenCalledTimes(1);
});

async function doubleClick(name: string) {
  await act(async () => { item(name).dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
}

it("reviews a local checkout from the list or keyboard menu and leaves Enter for history", async () => {
  const feature = ref("refs/heads/feature");
  const { git, planBranch, confirm, startPlan } = await client([feature]);
  act(() => item("feature").click());
  expect(planBranch).not.toHaveBeenCalled();
  await doubleClick("feature");
  expect(planBranch).toHaveBeenCalledExactlyOnceWith("scope", "status", { kind: "switch" }, feature.commit, feature.name);
  const form = present(host.querySelector(".kdg-branch-form"), "checkout");
  expect(form.textContent).toContain("/root");
  key(form, "Escape");
  expect(confirm()).toBeNull();
  key(item("feature"), "F10", true);
  const first = present(document.querySelector<HTMLButtonElement>('[role="menuitem"]'), "checkout action");
  await act(async () => first.click());
  expect(planBranch.mock.calls[1]).toEqual(planBranch.mock.calls[0]);
  key(present(confirm(), "checkout"), "Escape");
  vi.mocked(git.search).mockResolvedValue({ ok: false, error: "unavailable" });
  await act(async () => key(item("feature"), "Enter"));
  expect(git.search).toHaveBeenCalledWith("scope", "v", { kind: "tip", oid: feature.commit }, undefined);
  expect(startPlan).not.toHaveBeenCalled();
});

it("uses the unique tracking branch's own name and commit even when local and remote tips differ", async () => {
  const upstream = "refs/remotes/origin/fix";
  const local = { ...ref("refs/heads/mine"), upstream, oid: "b".repeat(40), commit: "b".repeat(40) };
  const { menu, planBranch, confirm, startPlan } = await client([local, ref(upstream)], [origin]);
  const groups = [...host.querySelectorAll<HTMLButtonElement>(".kdg-nav-group")];
  const settings = present(groups.find(b => b.textContent?.includes("Remotes")), "settings");
  act(() => settings.click());
  expect(settings.getAttribute("aria-expanded")).toBe("false");
  expect([...host.querySelectorAll('.kdg-nav-item[aria-label="origin"]')].some(row => !row.closest("[inert]"))).toBe(false);
  expect(item("origin/fix").closest("[inert]")).toBeNull();
  await doubleClick("origin/fix");
  const form = present(host.querySelector(".kdg-branch-form"), "checkout");
  expect(form.textContent).toContain(upstream);
  expect(form.textContent).toContain(local.name);
  expect(planBranch).toHaveBeenCalledExactlyOnceWith("scope", "status", { kind: "switch" }, local.commit, local.name);
  key(form, "Escape");
  const checkout = menu("origin/fix")("Check out local branch “mine”");
  await act(async () => checkout.click());
  expect(planBranch.mock.calls[1]).toEqual(planBranch.mock.calls[0]);
  expect(startPlan).not.toHaveBeenCalled();
  await act(async () => present(confirm(), "checkout").click());
  expect(startPlan).toHaveBeenCalledOnce();
});

it.each([0, 2])("offers creation from a remote with %i tracking branches and detaches only on request", async count => {
  const upstream = "refs/remotes/team/fork/fix/ui";
  const remote = ref(upstream);
  const locals = Array.from({ length: count }, (_, i) => ({ ...ref("refs/heads/local-" + i), upstream }));
  const { menu, planBranch, startPlan } = await client([...locals, remote], [{ ...origin, name: "team/fork" }]);
  if (!count) act(() => present(host.querySelector<HTMLButtonElement>('[data-nav-heading="remotes"]'), "Remotes").click());
  await doubleClick("team/fork/fix/ui");
  const input = present(host.querySelector<HTMLInputElement>(".kdg-branch-form input"), "local name");
  expect(input.value).toBe("fix/ui");
  expect(planBranch).not.toHaveBeenCalled();
  await act(async () => key(input, "Enter"));
  expect(planBranch).toHaveBeenCalledExactlyOnceWith("scope", "status", { kind: "create", name: "fix/ui" }, remote.commit, upstream);
  key(input, "Escape");
  const detach = menu("team/fork/fix/ui")("Check out detached");
  await act(async () => detach.click());
  expect(planBranch).toHaveBeenLastCalledWith("scope", "status", { kind: "detach" }, remote.commit, upstream);
  expect(startPlan).not.toHaveBeenCalled();
});

it.each(["folder", "merge", "symbolic", "current"] as const)("keeps %s entries on the history path", async mode => {
  const branch = mode === "symbolic" ? { ...ref("refs/remotes/origin/HEAD"), symbolic: "refs/remotes/origin/main" }
    : ref("refs/heads/" + (mode === "current" ? "topic" : "feature"));
  const name = mode === "symbolic" ? "origin/HEAD" : mode === "current" ? "topic" : "feature";
  const { open, git, discover, menu, planBranch } = await client([branch]);
  if (mode === "folder" || mode === "merge") {
    const state = snapshot([branch]);
    if (mode === "merge") present(state.repository, "repository").operation = { kind: "merge", heads: [branch.oid] };
    discover.mockResolvedValueOnce({ ok: true, value: { scope: state.scope, head: state.head,
      linked: true, extent: mode === "folder" ? "folder" : "checkout" } });
    vi.mocked(git.snapshot).mockResolvedValueOnce({ ok: true, value: state });
    await doubleClick("First");
    await open();
  }
  vi.mocked(git.search).mockResolvedValue({ ok: false, error: "unavailable" });
  await doubleClick(name);
  expect(git.search).toHaveBeenCalledWith("scope", "v", { kind: "tip", oid: branch.commit }, undefined);
  await open();
  const showCommit = menu(name)("Show target commit");
  expect([...document.querySelectorAll('[role="menuitem"]:not([aria-disabled="true"])')]
    .some(button => button.textContent?.startsWith("Check out"))).toBe(false);
  await act(async () => showCommit.click());
  expect(planBranch).not.toHaveBeenCalled();
});

it("protects the current branch and routes occupied branches to their working directories", async () => {
  const { menu, discover, planBranch, startPlan, openWorktree } = await client([
    ref("refs/heads/topic"), ref("refs/heads/other"), ref("refs/heads/feature"),
  ], [], [
    { ...linked, id: "unassigned", path: "/unassigned", branch: "other", head: "c".repeat(40) },
    { ...linked, path: "/team", branch: "feature", head: "c".repeat(40) },
  ]);
  const active = menu("topic");
  expect(active("Delete branch").getAttribute("aria-disabled")).toBe("true");
  expect(active("Check out branch").getAttribute("aria-disabled")).toBe("true");
  key(active("Delete branch"), "Escape");
  planBranch.mockResolvedValueOnce({ ok: false, error: "branchOccupied", occupied: "unassigned" })
    .mockResolvedValueOnce({ ok: false, error: "branchOccupied", occupied: "linked" });
  await doubleClick("other");
  expect(host.textContent).toContain("another working directory");
  expect(host.querySelector(".kdg-branch-form")?.textContent).toContain("/unassigned");
  const separate = present([...host.querySelectorAll("button")].find(b => b.textContent === "Open in Git…"), "open in Git");
  await act(async () => separate.click());
  expect(openWorktree).not.toHaveBeenCalled();
  key(present(host.querySelector('[data-git-open="unassigned"]'), "open worktree"), "Escape");
  const feature = menu("feature")("Check out branch");
  await act(async () => feature.click());
  const visit = present([...host.querySelectorAll("button")].find(button => button.textContent === "Open First"), "worktree");
  await act(async () => visit.click());
  expect(startPlan).not.toHaveBeenCalled();
  expect(discover.mock.calls[1][1]).toBe("one");
});

it("discards a late worktree lookup after refresh and opens the current owner's workspace root", async () => {
  const owner = { ...linked, head: "c".repeat(40), branch: "feature", path: "/root", main: true };
  const { worktrees, planBranch, discover, open, changed } = await client([ref("refs/heads/feature")], [], [owner]);
  await doubleClick("First");
  await open();
  let finish!: (value: GitResult<GitWorktree[]>) => void;
  worktrees.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  planBranch.mockResolvedValue({ ok: false, error: "branchOccupied", occupied: owner.id });
  await doubleClick("feature");
  const form = present(host.querySelector(".kdg-branch-form"), "occupied");
  expect(form.textContent).not.toContain("Open ");
  await act(async () => changed());
  // Navigation and the shortcut share one host slot. A second request here
  // would be rejected as busy until the previous read has returned.
  expect(form.textContent).not.toContain("Open Project");
  await act(async () => finish({ ok: true, value: [{ ...owner, path: "/retired" }] }));
  expect(form.textContent).toContain("Open Project");
  expect(form.textContent).not.toContain("/retired");
  const visit = present([...form.querySelectorAll("button")].find(b => b.textContent === "Open Project"), "root");
  await act(async () => visit.click());
  expect(discover.mock.calls[2][1]).toBeUndefined();
});

it.each(["no ID", "duplicate ID", "bare", "prunable", "shared directory", "moved tip", "changed branch"])(
  "withholds a checkout shortcut with %s", async mode => {
    const row = { ...linked, path: "/team", branch: mode === "changed branch" ? "other" : "feature",
      head: mode === "moved tip" ? linked.head : "c".repeat(40), bare: mode === "bare", prunable: mode === "prunable" };
    const { menu, panel, view, planBranch, worktrees, startPlan } = await client([ref("refs/heads/feature")],
      [], mode === "duplicate ID" ? [row, { ...row, path: "/another", prunable: true }] : [row]);
    if (mode === "shared directory") {
      await act(async () => view.update({ ...panel, workspace: { ...panel.workspace, teams: [
        ...panel.workspace.teams, { id: "three", name: "Third", cwd: "/team", branch: "feature" },
      ] } }));
    }
    const calls = worktrees.mock.calls.length;
    planBranch.mockResolvedValueOnce(mode === "no ID" ? { ok: false, error: "branchOccupied" }
      : { ok: false, error: "branchOccupied", occupied: "linked" });
    const change = menu("feature")("Check out branch");
    await act(async () => change.click());
    const form = present(host.querySelector(".kdg-branch-form"), "switch");
    expect(form.textContent).toContain("another working directory");
    expect(form.textContent).not.toContain("Open ");
    if (mode === "no ID") expect(worktrees).toHaveBeenCalledTimes(calls);
    expect(startPlan).not.toHaveBeenCalled();
  },
);

it("offers the new branch checkout on create and no ambiguous shortcut on rename", async () => {
  const { add, menu, panel, view, planBranch, review, startPlan } = await client([ref("refs/heads/feature")],
    [], [{ ...linked, path: "/third", branch: "new" }]);
  await act(async () => view.update({ ...panel, workspace: { ...panel.workspace, teams: [
    ...panel.workspace.teams, { id: "three", name: "Third", cwd: "/third", branch: "new" },
  ] } }));
  planBranch.mockResolvedValueOnce({ ok: false, error: "branchOccupied", occupied: "linked" })
    .mockResolvedValueOnce({ ok: false, error: "branchOccupied", occupied: null });
  act(() => add().click());
  await review("new");
  const form = () => present(host.querySelector(".kdg-branch-form"), "branch form");
  expect(form().textContent).toContain("Open Third");
  key(form(), "Escape");
  const rename = menu("feature")("Rename branch");
  await act(async () => rename.click());
  await review("new");
  expect(form().textContent).toContain("another working directory");
  expect(form().textContent).not.toContain("Open ");
  expect(startPlan).not.toHaveBeenCalled();
});

it("uses the native worktree ID for Rename and never guesses when two checkouts conflict", async () => {
  const owner = { ...linked, path: "/third", branch: "new/sub" };
  const { menu, panel, view, planBranch, review, worktrees, startPlan, changed } = await client(
    [ref("refs/heads/feature")], [], [owner]);
  await act(async () => view.update({ ...panel, workspace: { ...panel.workspace, teams: [
    ...panel.workspace.teams, { id: "three", name: "Third", cwd: "/third", branch: "new/sub" },
  ] } }));
  planBranch.mockResolvedValueOnce({ ok: false, error: "branchOccupied", occupied: null })
    .mockResolvedValueOnce({ ok: false, error: "branchOccupied", occupied: "linked" })
    .mockResolvedValueOnce({ ok: false, error: "branchOccupied", occupied: "replacement" })
    .mockResolvedValueOnce({ ok: false, error: "branchOccupied", occupied: "retired" });
  const rename = menu("feature")("Rename branch");
  await act(async () => rename.click());
  const form = () => present(host.querySelector(".kdg-branch-form"), "branch form");
  const calls = worktrees.mock.calls.length;
  await review("new");
  expect(form().textContent).not.toContain("Open ");
  expect(worktrees).toHaveBeenCalledTimes(calls);
  await review("NEW");
  expect(form().textContent).toContain("Open Third");
  expect(form().textContent).not.toContain("Open First");
  worktrees.mockResolvedValue({ ok: true, value: [{ ...owner, id: "replacement" }] });
  await act(async () => changed());
  expect(form().textContent).toContain("Open Third");
  await review("New");
  expect(form().textContent).not.toContain("Open ");
  expect(startPlan).not.toHaveBeenCalled();
});

it("keeps conflicting names and dirty switches out of the write path", async () => {
  const { menu, planBranch, review, confirm, startPlan } = await client([ref("refs/heads/feature")]);
  const rename = menu("feature")("Rename branch");
  await act(async () => rename.click());
  expect(host.querySelector<HTMLInputElement>(".kdg-branch-form input")?.value).toBe("feature");
  planBranch.mockResolvedValueOnce({ ok: false, error: "branchExists" });
  await review("topic");
  expect(host.textContent).toContain("already exists");
  expect(confirm()).toBeNull();
  key(present(host.querySelector(".kdg-branch-form input"), "rename"), "Escape");
  planBranch.mockResolvedValueOnce({ ok: false, error: "operationDirty" });
  const change = menu("feature")("Check out branch");
  await act(async () => change.click());
  expect(host.textContent).toContain("Local edits");
  expect(confirm()).toBeNull();
  expect(startPlan).not.toHaveBeenCalled();
});

it("copies the peeled commit and compares two reference targets from their common base", async () => {
  const tag = { ...ref("refs/tags/release"), oid: "a".repeat(40) };
  const right = "d".repeat(40);
  const { menu, git, writeText } = await client([tag, { ...ref("refs/heads/next"), commit: right, oid: right }]);
  const choose = async (label: string, command: string) => {
    const button = menu(label)(command);
    await act(async () => button.click());
  };
  await choose("release", "Copy commit SHA");
  expect(writeText).toHaveBeenCalledWith(tag.commit);
  await choose("release", "Select for comparison");
  vi.mocked(git.search).mockResolvedValue({ ok: true, value: { scope: "scope", version: "v", next: null,
    rows: [{ oid: right, parents: [], subject: "target", subjectTruncated: false, timestamp: 0, author: "A", authorTruncated: false }] } });
  vi.mocked(git.range).mockResolvedValue({ ok: true, value: { scope: "scope", version: "v", next: null,
    range: { commit: right, parent: "e".repeat(40) }, changes: [], selection: "base" } });
  await choose("next", "Compare from common base");
  expect(git.range).toHaveBeenCalledWith("scope", "v", { kind: "mergeBase", left: tag.commit, right }, undefined);
  expect(host.textContent).toContain("Common base · eeeeeeeeee");
});

it("plans a detached checkout from the peeled tag and drops its late reply when moved to a window", async () => {
  const tag = { ...ref("refs/tags/release"), oid: "a".repeat(40) };
  const { menu, planBranch, confirm, view, panel, startPlan } = await client([tag]);
  let finish!: (result: GitResult<GitBranchPlan>) => void;
  planBranch.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  const detach = menu("release")("Detach HEAD");
  await act(async () => detach.click());
  expect(planBranch).toHaveBeenCalledWith("scope", "status", { kind: "detach" }, tag.commit, tag.name);
  await act(async () => view.update({ ...panel, place: "window" }));
  await act(async () => finish({ ok: true, value: {
    kind: "branch", token: "late", scope: "scope", version: "status", action: { kind: "detach" },
    target: "c".repeat(40), reference: "refs/tags/release", branch: "topic", head: "c".repeat(40),
  } }));
  expect(confirm()).toBeNull();
  expect(host.querySelector(".kdg-form-sheet")).toBeNull();
  expect(startPlan).not.toHaveBeenCalled();
});

it("replaces a pending form during exit and lets cancellation win before the next mount", async () => {
  const showForm = (target?: { label: string }) => act(() => root.render(
    <NavigationForm target={target}>{item => <button>{item.label}</button>}</NavigationForm>,
  ));
  function holdExit() {
    const sheet = present(host.querySelector(".kdg-form-sheet"), "sheet");
    let finish!: () => void;
    const finished = new Promise<void>(resolve => { finish = resolve; });
    const animate = vi.fn(() => ({ finished, cancel: vi.fn() }));
    Object.defineProperty(sheet, "animate", { value: animate });
    return { finish, animate };
  }
  showForm({ label: "A" });
  const first = holdExit();
  showForm({ label: "B" });
  showForm({ label: "C" });
  expect(host.querySelector("[inert] button")?.textContent).toBe("A");
  expect(first.animate).toHaveBeenCalledOnce();
  await act(async () => first.finish());
  expect(host.textContent).toBe("C");
  const second = holdExit();
  showForm({ label: "D" });
  showForm();
  await act(async () => second.finish());
  expect(host.querySelector("button")).toBeNull();
});

const origin = { name: "origin", url: "https://example.test/team", push: "ssh://example.test/publish" };

it("replaces a late submodule list after a watcher change with the same parent version", async () => {
  const { git, changed } = await client();
  vi.mocked(git.snapshot).mockResolvedValue({ ok: true, value: { ...snapshot([]), submodulesUnchecked: true } });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  let finish!: (value: Awaited<ReturnType<GitOperations["submodules"]>>) => void;
  const row = { path: "lib", head: null, index: "a".repeat(40), state: { kind: "uninitialized" } as const };
  vi.mocked(git.submodules).mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
    .mockResolvedValue({ ok: true, value: [row] });
  await act(async () => fetchButton("Submodules").click());
  await act(async () => changed());
  expect(git.submodules).toHaveBeenCalledTimes(2);
  await act(async () => finish({ ok: true, value: [{ ...row, path: "late" }] }));
  expect(host.querySelector(".kdg-submodules strong bdi")?.textContent).toBe("lib");
});

it.each([true, false])("rechecks the selected submodule on focus and keeps the download only for the same target (%s)", async same => {
  const { git, cancelContact, inspectContact, startPlan, confirm } = await client();
  const scope = "scope", version = "status", address = "https://example.test/lib", index = "a".repeat(40);
  vi.mocked(git.snapshot).mockResolvedValue({ ok: true, value: { ...snapshot([]), submodulesUnchecked: true } });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  const row = { path: "lib", index, head: index, state: { kind: "uninitialized" } as const };
  vi.mocked(git.submodules).mockResolvedValueOnce({ ok: true, value: [row] })
    .mockResolvedValue({ ok: true, value: [{ ...row, index: same ? index : "b".repeat(40) }] });
  vi.mocked(git.planSubmodule).mockResolvedValue({ ok: true, value: {
    scope, version, purpose: "submodule", direction: "fetch", name: row.path, address, access: "anonymous", token: "contact",
  } });
  let finish!: () => void;
  inspectContact.mockImplementationOnce(() => new Promise(resolve => {
    finish = () => resolve({ ok: true, value: { kind: "submodule", scope, version, path: row.path,
      current: null, address, index, token: "apply" } });
  }));
  await act(async () => fetchButton("Submodules").click());
  await act(async () => fetchButton("Review initialization").click());
  await act(async () => fetchButton("Download for review").click());
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  expect(git.submodules).toHaveBeenCalledTimes(2);
  if (same) {
    expect(host.textContent).toContain("Downloading into temporary storage");
    expect(cancelContact).not.toHaveBeenCalled();
  } else expect(cancelContact).toHaveBeenCalledExactlyOnceWith(scope, "contact");
  await act(async () => finish());
  expect(confirm()?.dataset.gitPlan).toBe(same ? "apply" : undefined);
  expect(git.planSubmodule).toHaveBeenCalledOnce();
  expect(inspectContact).toHaveBeenCalledOnce();
  expect(startPlan).not.toHaveBeenCalled();
});

it("reviews a clean index gitlink, requests contact once and confirms its checkout separately", async () => {
  const { git, startPlan, confirm } = await client();
  const index = "a".repeat(40);
  const scope = "scope", version = "modules", address = "https://example.test/lib";
  vi.mocked(git.snapshot).mockResolvedValue({ ok: true, value: { ...snapshot([]), version, submodulesUnchecked: true } });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  vi.mocked(git.submodules).mockResolvedValue({ ok: true, value: [
    { path: "lib", index, head: index, state: { kind: "uninitialized" } },
    { path: "ready", index, head: index, state: { kind: "checkout", staged: false, unstaged: false,
      untracked: false, conflicted: false, nested: false, absorbed: true, oid: index } },
    { path: "other", index, head: index, state: { kind: "checkout", staged: false, unstaged: false,
      untracked: false, conflicted: false, nested: false, absorbed: true, oid: "c".repeat(40) } },
    { path: "conflicted", index: null, head: index, state: { kind: "uninitialized" } },
    { path: "inside", index, head: index, state: { kind: "checkout", staged: false, unstaged: false,
      untracked: false, conflicted: true, nested: false, absorbed: false, oid: "c".repeat(40) } },
  ] });
  vi.mocked(git.planSubmodule).mockResolvedValue({ ok: true, value: {
    scope, version, purpose: "submodule", direction: "fetch", name: "lib", address, access: "anonymous", token: "contact",
  } });
  vi.mocked(git.inspectContact).mockResolvedValue({ ok: true, value: {
    kind: "submodule", scope, version, path: "lib", current: null, address, index, token: "apply",
  } });
  await act(async () => fetchButton("Submodules").click());
  const modules = host.querySelectorAll(".kdg-submodules .kdg-plan-source");
  expect(modules[1].textContent).toContain("No update needed");
  expect(modules[1].querySelector("button")).toBeNull();
  expect(modules[2].querySelector("button")?.textContent).toBe("Review update");
  expect(modules[3].textContent).toContain("Gitlink conflict in the parent index");
  expect(modules[3].querySelector("button")).toBeNull();
  expect(modules[4].textContent).toContain("Checkout conflicts");
  expect(modules[4].querySelector("button")).toBeNull();
  await act(async () => fetchButton("Review initialization").click());
  expect(git.planSubmodule).toHaveBeenCalledExactlyOnceWith(scope, version, { path: "lib", index, current: null, access: null });
  expect(host.querySelector(".kdg-submodules")?.textContent).toContain(address);
  expect(git.inspectContact).not.toHaveBeenCalled();
  const contact = fetchButton("Download for review");
  await act(async () => { contact.click(); contact.click(); });
  expect(git.inspectContact).toHaveBeenCalledOnce();
  expect(startPlan).not.toHaveBeenCalled();
  expect(confirm()?.dataset.gitPlan).toBe("apply");
  await act(async () => fetchButton("Initialize submodule").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith(scope, "apply", expect.any(MouseEvent));
});

it("makes the Activity hint conditional when the shared stash list is stale", async () => {
  const { git, startPlan } = await client();
  vi.mocked(git.stashes).mockResolvedValue({ ok: false, error: "stale" });
  await act(async () => fetchButton("Stash").click());
  const alert = host.querySelector('.kdg-stash [role="alert"]');
  expect(alert?.textContent).toContain("Check refs/stash and its reflog");
  expect(alert?.textContent).toContain("Activity may show the saved commit in the working directory where you started");
  expect(startPlan).not.toHaveBeenCalled();
});

it("keeps an untracked stash selection tied to its snapshot when rows move", async () => {
  const { git, confirm, startPlan } = await client();
  const files = (version: string, paths: string[]): GitSnapshot => ({
    ...snapshot([]), version,
    changes: paths.map(path => ({ path, staged: "?", unstaged: "?", detail: { kind: "untracked" } })),
  });
  vi.mocked(git.snapshot).mockResolvedValueOnce({ ok: true, value: files("before", ["keep", "selected"]) });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  vi.mocked(git.stashes).mockResolvedValue({ ok: true, value: [] });
  vi.mocked(git.planStash).mockResolvedValue({ ok: true, value: {
    kind: "stash", scope: "scope", version: "before", token: "save", oid: "c".repeat(40),
    operation: "saveStash", retains: false, conflicts: [],
    files: [{ path: "selected", base: null, index: null, working: { mode: 33188, oid: "a".repeat(40) }, untracked: true }],
  } });
  await act(async () => fetchButton("Stash").click());
  const message = present(host.querySelector<HTMLInputElement>(".kdg-stash input"), "message");
  const set = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
  act(() => {
    set.call(message, "draft");
    message.dispatchEvent(new Event("input", { bubbles: true }));
    host.querySelectorAll<HTMLInputElement>(".kdg-stash input[type=checkbox]")[1].click();
  });
  await act(async () => fetchButton("Review selected (1)").click());
  expect(git.planStash).toHaveBeenCalledExactlyOnceWith("scope", "before", { kind: "save", indices: [1], message: "draft" });
  expect(confirm()?.dataset.gitPlan).toBe("save");
  vi.mocked(git.snapshot).mockResolvedValueOnce({ ok: true, value: files("after", ["new", "keep", "selected"]) });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  expect(confirm()).toBeNull();
  expect(host.querySelector<HTMLInputElement>(".kdg-stash input")?.value).toBe("draft");
  expect(host.querySelector(".kdg-stash input:checked")).toBeNull();
  expect(git.planStash).toHaveBeenCalledOnce();
  expect(startPlan).not.toHaveBeenCalled();
});

it("withdraws stash approval on a conflicting pop and shows a retained staged version before applying", async () => {
  const { git, startPlan, confirm } = await client();
  const key = { position: 0, oid: "a".repeat(40), stamp: new Array<number>(32).fill(0) };
  vi.mocked(git.stashes).mockResolvedValue({ ok: true, value: [{ key, message: "partial", timestamp: 0 }] });
  vi.mocked(git.planStash).mockImplementation(async (scope, version, action) => {
    if (action.kind === "drop") return { ok: true, value: {
      kind: "stash", scope, version, token: "drop", oid: key.oid, operation: "dropStash",
      retains: false, files: [], conflicts: [],
    } };
    if (action.kind !== "apply") throw Error("expected apply or pop");
    const stage = (oid: string) => ({ mode: 33188, oid: oid.repeat(40) });
    return { ok: true, value: {
      kind: "stash", scope, version, token: action.index ? "full" : "working", oid: key.oid,
      operation: action.pop && action.index ? "popStash" : "applyStash", retains: !action.index,
      files: [{ path: { bytes: [255] }, base: stage("b"), index: stage("c"), working: stage("d"), untracked: false }],
      conflicts: action.pop && action.index ? [{ bytes: [255] }] : [],
    } };
  });
  await act(async () => fetchButton("Stash").click());
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-stash-entry"), "entry").click());
  expect(confirm()?.dataset.gitPlan).toBe("full");
  expect(host.textContent).toContain("Staged and unstaged");
  await act(async () => fetchButton("Pop").click());
  expect(confirm()).toBeNull();
  expect(host.querySelector(".kdg-stash [role=alert]")?.textContent).toContain("\\xff");
  expect(startPlan).not.toHaveBeenCalled();
  await act(async () => present(host.querySelector<HTMLInputElement>(".kdg-stash input"), "index").click());
  expect(git.planStash).toHaveBeenLastCalledWith("scope", "status", { kind: "apply", key, pop: true, index: false });
  await act(async () => fetchButton("Drop").click());
  expect(confirm()?.dataset.gitPlan).toBe("drop");
  await act(async () => fetchButton("Apply").click());
  expect(git.planStash).toHaveBeenLastCalledWith("scope", "status", { kind: "apply", key, pop: false, index: false });
  await act(async () => fetchButton("Pop").click());
  expect(host.querySelector<HTMLInputElement>(".kdg-stash input")?.checked).toBe(false);
  await act(async () => fetchButton("Apply and keep stash").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "working", expect.any(MouseEvent));
  expect(host.textContent).toContain("Stash applied and kept");
});

it("orders all tag aliases before virtualization and toggles date order without changing the filter or fold", async () => {
  const tags = Array.from({ length: 118 }, (_, i) => ({ ...ref("refs/tags/v" + i), tagDate: i + 1 }));
  const { git } = await client([...tags, ref("refs/tags/release/a"), { ...ref("refs/tags/release/z"), tagDate: 0 },
    { ...ref("refs/tags/release/c"), tagDate: 120 }, { ...ref("refs/tags/release/b"), tagDate: 120 }]);
  const heading = present(host.querySelector('[data-nav-heading="tags"]'), "Tags");
  const trigger = present(host.querySelector<HTMLButtonElement>('button.kdg-tag-order'), "Sort tags");
  const shown = () => [...host.querySelectorAll('[data-nav-area="tags"] .kdg-nav-item')].map(row => row.getAttribute("aria-label"));
  expect(heading.textContent).toContain("122");
  expect(shown().length).toBeLessThan(122);
  expect(shown().slice(0, 3)).toEqual(["release/b", "release/c", "v117"]);
  await act(async () => { filter("release/"); });
  expect(shown()).toEqual(["release/b", "release/c", "release/z", "release/a"]);
  await act(async () => trigger.click());
  expect(shown()).toEqual(["release/z", "release/b", "release/c", "release/a"]);
  await act(async () => trigger.click());
  expect(shown()).toEqual(["release/b", "release/c", "release/z", "release/a"]);
  expect(heading.getAttribute("aria-expanded")).toBe("true");
  expect(host.querySelector<HTMLInputElement>(".kdg-nav-filter input")?.value).toBe("release/");
  expect(git.search).not.toHaveBeenCalled();
});

it("opens the first tag from its section and binds annotated content to confirmation", async () => {
  let resize!: (width: number) => void;
  const Original = globalThis.ResizeObserver;
  globalThis.ResizeObserver = class extends Original {
    override observe(target: Element) {
      if (target.classList.contains("kdg-panel")) {
        resize = width => {
          Object.defineProperty(target, "clientWidth", { configurable: true, value: width });
          super.observe(target);
        };
        resize(1200);
      } else super.observe(target);
    }
  };
  const { git, startPlan, confirm, add, changed } = await client().finally(() => { globalThis.ResizeObserver = Original; });
  const plan = vi.mocked(git.planTag);
  plan.mockImplementation(async (scope, version, action) => {
    if (action.kind !== "create") throw Error("expected a tag creation");
    return { ok: true, value: { scope, version, kind: "tag", token: "tag-approval", deleting: false,
      tag: { name: action.name, commit: action.commit, oid: "d".repeat(40), message: action.message } } };
  });
  const control = present(host.querySelector<HTMLButtonElement>('[data-create="tag"]'), "tag control");
  act(() => add().click());
  await act(async () => control.click());
  expect(host.querySelectorAll(".kdg-form-sheet")).toHaveLength(1);
  function type(selector: string, value: string) {
    const field = present(host.querySelector(".kdg-tag-form " + selector), selector);
    const set = present(Object.getOwnPropertyDescriptor(Object.getPrototypeOf(field), "value")?.set, "input setter");
    act(() => {
      set.call(field, value);
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
  }
  type("input", "v2");
  await act(async () => fetchButton("Annotated").click());
  expect(formReviewButton().disabled).toBe(true);
  type("textarea", "first");
  await act(async () => formReviewButton().click());
  expect(confirm()?.dataset.gitPlan).toBe("tag-approval");
  const annotation = present(host.querySelector<HTMLTextAreaElement>(".kdg-tag-form textarea"), "annotation");
  vi.mocked(git.snapshot).mockResolvedValue({ ok: true, value: { ...snapshot([]), version: "wip" } });
  await act(async () => changed());
  expect(confirm()).toBeNull();
  expect(plan).toHaveBeenCalledOnce();
  expect(annotation.isConnected).toBe(true);
  expect(annotation.value).toBe("first");
  await act(async () => formReviewButton().click());
  expect(confirm()?.dataset.gitPlan).toBe("tag-approval");
  act(() => resize(1079));
  expect(confirm()).toBeNull();
  expect(plan).toHaveBeenCalledTimes(2);
  expect(annotation.isConnected).toBe(true);
  expect(annotation.value).toBe("first");
  expect(host.querySelector<HTMLInputElement>(".kdg-tag-form input")?.value).toBe("v2");
  await act(async () => formReviewButton().click());
  type("textarea", "next");
  expect(confirm()).toBeNull();
  await act(async () => formReviewButton().click());
  expect(plan).toHaveBeenLastCalledWith("scope", "wip",
    { kind: "create", name: "v2", commit: "c".repeat(40), message: "next" });
  await act(async () => present(confirm(), "create tag").click());
  expect(startPlan).toHaveBeenCalledTimes(1);
});

it("reads an annotation and refuses deletion of a replacement with the same peeled commit", async () => {
  const commit = "c".repeat(40);
  const oid = "d".repeat(40);
  const { git, menu, confirm, startPlan } = await client([{ ...ref("refs/tags/release"), oid }]);
  const tag = { name: "release", oid, commit, message: "notes\n" };
  vi.mocked(git.tag).mockResolvedValue({ ok: true, value: tag });
  const show = menu("release")("Show tag details");
  await act(async () => show.click());
  expect(host.querySelector(".kdg-tag-message")?.textContent).toBe("notes\n");
  expect(confirm()).toBeNull();
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-tag-form header button"), "close").click());
  vi.mocked(git.planTag).mockResolvedValue({ ok: true, value: {
    scope: "scope", version: "status", token: "replacement", kind: "tag", deleting: true,
    tag: { ...tag, oid: "e".repeat(40) },
  } });
  const remove = menu("release")("Delete local tag");
  await act(async () => remove.click());
  expect(git.planTag).toHaveBeenCalledWith("scope", "status", { kind: "delete", name: "release", oid });
  expect(confirm()).toBeNull();
  expect(startPlan).not.toHaveBeenCalled();
});

it("tracks a nested remote branch and discards approval when the selection changes", async () => {
  const { menu, planRemote, startPlan, confirm } = await client([
    ref("refs/heads/topic"), ref("refs/remotes/team/fork/fix/ui"),
  ], [{ ...origin, name: "team/fork" }]);
  const set = menu("topic")("Set upstream");
  await act(async () => set.click());
  const field = present(host.querySelector<HTMLInputElement>('input[aria-label="Track remote branch"]'), "upstream");
  function choose(name: string) {
    act(() => {
      present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter").call(field, name);
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
  }
  choose("team/fork/fix/ui");
  await act(async () => formReviewButton().click());
  expect(planRemote).toHaveBeenCalledWith("scope", "status",
    { kind: "setUpstream", branch: "topic", remote: "team/fork", merge: "refs/heads/fix/ui" });
  expect(confirm()?.dataset.gitPlan).toBe("tracking-plan");
  choose("team/fork/missing");
  expect(confirm()).toBeNull();
  expect(formReviewButton().disabled).toBe(true);
  expect(startPlan).not.toHaveBeenCalled();
});

it("keeps the full local upstream name before reviewing tracking changes", async () => {
  const { menu, planRemote } = await client([
    { ...ref("refs/heads/topic"), upstream: "refs/heads/main" }, ref("refs/heads/main"),
  ]);
  const unset = menu("topic")("Unset upstream");
  await act(async () => unset.click());
  expect(host.textContent).toContain("Current upstream · refs/heads/main");
  expect(planRemote).not.toHaveBeenCalled();
});

it("unsets a gone upstream without deleting a branch or contacting its remote", async () => {
  const { menu, planRemote, planContact, startPlan, confirm } = await client([
    { ...ref("refs/heads/topic"), upstream: "refs/remotes/origin/old" },
  ]);
  const unset = menu("topic")("Unset upstream");
  await act(async () => unset.click());
  await act(async () => formReviewButton().click());
  expect(host.textContent).toContain("Gone");
  expect(planRemote).toHaveBeenCalledWith("scope", "status", { kind: "unsetUpstream", branch: "topic" });
  await act(async () => present(confirm(), "unset").click());
  expect(startPlan).toHaveBeenCalledTimes(1);
  expect(planContact).not.toHaveBeenCalled();
});

it("checks the exact push destination before removing a server branch without changing tracking", async () => {
  const name = "team/fork";
  const { menu, planRemote, startPlan, planContact, inspectContact } = await client([
    ref("refs/remotes/team/fork/fix/ui"),
  ], [{ ...origin, name }, origin]);
  const remove = menu("team/fork/fix/ui")("Delete remote branch");
  await act(async () => remove.click());
  const reference = "refs/heads/fix/ui";
  const oid = "c".repeat(40);
  expect(planContact).toHaveBeenCalledWith("scope", "status", name, "push", "sshAgent",
    { deleteBranch: { reference, oid } });
  expect(inspectContact).not.toHaveBeenCalled();
  inspectContact.mockResolvedValueOnce({ ok: true, value: {
    scope: "scope", version: "status", name, token: "remove", reference, before: oid, after: null,
  } });
  await act(async () => contactButton("Inspect destination").click());
  expect(host.querySelector(".kdg-contact-form")?.textContent).toContain(reference);
  expect(host.textContent).toContain("delete a different branch or tag");
  expect(startPlan).not.toHaveBeenCalled();
  await act(async () => contactButton("Delete remote branch").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "remove", expect.any(MouseEvent));
  expect(planRemote).not.toHaveBeenCalled();
});

it("refuses ambiguous remote branch deletion before contacting either server", async () => {
  const { menu, planContact } = await client([ref("refs/remotes/team/fork/fix/ui")],
    [{ ...origin, name: "team" }, { ...origin, name: "team/fork" }]);
  const remove = menu("team/fork/fix/ui")("Delete remote branch");
  await act(async () => remove.click());
  expect(host.querySelector(".kdg-plan-form [role=alert]")).not.toBeNull();
  expect(planContact).not.toHaveBeenCalled();
});

it("separates local tracking ref deletion from server actions and shows affected branches", async () => {
  const { menu, planRemote, startPlan, confirm, planContact } = await client([
    ref("refs/remotes/origin/topic"),
  ], [origin]);
  const remove = menu("origin/topic")("Delete local tracking ref");
  await act(async () => remove.click());
  await act(async () => formReviewButton().click());
  expect(planRemote).toHaveBeenCalledWith("scope", "status", {
    kind: "forgetTracking", remote: "origin", merge: "refs/heads/topic",
  });
  expect(host.textContent).toContain("The server branch stays intact");
  expect(host.textContent).toContain("gone for topic");
  expect(startPlan).not.toHaveBeenCalled();
  await act(async () => present(confirm(), "delete ref").click());
  expect(startPlan).toHaveBeenCalledTimes(1);
  expect(planContact).not.toHaveBeenCalled();
});

function contactButton(label: string) {
  return present([...host.querySelectorAll<HTMLButtonElement>(".kdg-contact-form button")]
    .find(button => button.textContent === label), label);
}

function formReviewButton(form = ".kdg-form-sheet:not([inert])") {
  const buttons = host.querySelectorAll<HTMLButtonElement>(form + " button");
  return present([...buttons].find(button => button.textContent === "Review"), "Review in the open form");
}

function fetchButton(label: string) {
  return present([...host.querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === label), label);
}

function syncButton(label: string) {
  return present([...host.querySelectorAll<HTMLButtonElement>(".kdg-sync button")]
    .find(button => button.getAttribute("aria-label") === label), label);
}

async function openReview(kind: "Fetch" | "Pull" | "Push") {
  await act(async () => syncButton(kind + " options").click());
  await act(async () => fetchButton(kind === "Push" ? "Review outgoing commits" : "Review " + kind.toLowerCase()).click());
}

async function quickPull() {
  const actions = await client();
  const option = { remote: "origin", address: "https://example.test/a", access: "anonymous", reference: "refs/heads/topic",
    primary: true, reason: null } as const;
  vi.mocked(actions.git.syncOptions).mockImplementation(async (scope, version, settings) => ({
    ok: true, value: { scope, version, fetch: [], push: [], fetchAll: null, pull: [{ ...option, intentId: settings.pull }] },
  }));
  await act(async () => present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh").click());
  return actions;
}

it("explains a diverged fast-forward pull without changing strategy or retrying", async () => {
  const { git, planContact, startPlan } = await quickPull();
  vi.mocked(git.startSync).mockResolvedValueOnce({ ok: true, value: {
    outcome: "partial", updated: 1, fetched: ["origin"], failure: "pullDiverged",
  } });
  await act(async () => syncButton("Pull").click());
  const status = host.querySelector(".kdg-activity-bar [role=status]")?.textContent;
  expect(status).toContain("Fetched origin");
  expect(status).toContain("Branches have diverged");
  expect(status).toContain("Choose Merge or Rebase under the Pull arrow, then click Pull.");
  expect(status).toContain("Review pull is optional.");
  expect(host.querySelector(".kdg-sync-panel")).toBeNull();
  await act(async () => syncButton("Pull options").click());
  expect(fetchButton("Fast-forward only").getAttribute("aria-checked")).toBe("true");
  await act(async () => fetchButton("Merge").click());
  expect(syncButton("Pull").dataset.gitSync).toBe("merge");
  expect(fetchButton("Review pull").disabled).toBe(false);
  expect(git.startSync).toHaveBeenCalledExactlyOnceWith("scope", "status", "ffOnly", expect.any(MouseEvent));
  expect(planContact).not.toHaveBeenCalled();
  expect(startPlan).not.toHaveBeenCalled();
  expect(git.planIntegration).not.toHaveBeenCalled();
  await act(async () => syncButton("Pull").click());
  expect(git.startSync).toHaveBeenLastCalledWith("scope", "status", "merge", expect.any(MouseEvent));
  expect(git.startSync).toHaveBeenCalledTimes(2);
  expect(planContact).not.toHaveBeenCalled();
});

it("keeps the arrows available while checking local settings and opens options for an absent target", async () => {
  const { git } = await client();
  let finish!: (value: Awaited<ReturnType<GitOperations["syncOptions"]>>) => void;
  vi.mocked(git.syncOptions).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  await act(async () => present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh").click());
  for (const kind of ["Fetch", "Pull", "Push"]) {
    const main = syncButton(kind);
    expect(main.disabled).toBe(true);
    expect(main.title).toBe("Checking local settings…");
    act(() => main.click());
    expect(host.querySelector(".kdg-sync-panel")).toBeNull();
    const arrow = syncButton(kind + " options");
    expect(arrow.disabled).toBe(false);
    act(() => arrow.click());
    expect(host.querySelector(".kdg-sync-panel [role=status]")?.textContent).toBe(main.title);
    act(() => arrow.click());
  }
  await act(async () => finish({ ok: true, value: {
    scope: "scope", version: "status", fetch: [], pull: [], push: [], fetchAll: null,
  } }));
  expect(syncButton("Pull").disabled).toBe(false);
  act(() => syncButton("Pull").click());
  expect(fetchButton("Set upstream").disabled).toBe(false);
  expect(git.startSync).not.toHaveBeenCalled();
});

it("suggests Fetch after a successful quick Push without fetching automatically", async () => {
  const { git, planContact, inspectContact } = await client();
  const option = { remote: "origin", address: "https://example.test/a", access: "systemCredentials",
    reference: "refs/heads/topic", primary: true, reason: null, intentId: "send" } as const;
  vi.mocked(git.syncOptions).mockResolvedValue({ ok: true, value: {
    scope: "scope", version: "status", fetch: [{ ...option, intentId: "read", remote: "backup",
      address: "https://example.test/backup", reference: null }], pull: [], push: [option], fetchAll: null,
  } });
  vi.mocked(git.startSync).mockResolvedValueOnce({ ok: true, value: {
    outcome: "completed", updated: 0, fetched: [], failure: null,
  } });
  await act(async () => present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh").click());
  await act(async () => syncButton("Push").click());
  const status = host.querySelector(".kdg-activity-bar [role=status]")?.textContent;
  expect(status).toContain("Accepted by the server. Fetch from the upstream remote to refresh the outgoing count.");
  expect(git.startSync).toHaveBeenCalledExactlyOnceWith("scope", "status", "send", expect.any(MouseEvent));
  expect(planContact).not.toHaveBeenCalled();
  expect(inspectContact).not.toHaveBeenCalled();
  expect(host.querySelector(".kdg-sync-panel")).toBeNull();
});

it("keeps the main Push destination visible when remembering access for another remote", async () => {
  const { git } = await client();
  const option = { remote: "origin", address: "https://example.test/a", access: "anonymous",
    reference: "refs/heads/topic", primary: true, reason: null, intentId: "send" } as const;
  const fork = { ...option, remote: "fork", address: "https://example.test/b", primary: false, reason: "publish" } as const;
  vi.mocked(git.syncOptions).mockResolvedValue({ ok: true, value: {
    scope: "scope", version: "status", fetch: [], pull: [], fetchAll: null, push: [
      option, { ...fork, intentId: "fork" }, { ...fork, intentId: "fork-auth", access: "systemCredentials" },
    ],
  } });
  await act(async () => present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh").click());
  act(() => syncButton("Push options").click());
  const menu = present(host.querySelector(".kdg-sync-panel"), "push options");
  expect(menu.textContent).not.toContain("Remember access");
  act(() => syncButton("Connection").click());
  expect(menu.textContent).toContain("The main Push button sends to origin/topic.");
  expect(menu.textContent?.split("Remember access saves only the access method. The Push destination stays the same.")).toHaveLength(2);
  await act(async () => syncButton("Remember fork · refs/heads/topic · System credentials · " + fork.address).click());
  expect(git.syncOptions).toHaveBeenLastCalledWith("scope", "status", {
    remote: null, pull: "ffOnly",
    access: [{ remote: "fork", address: fork.address, access: "systemCredentials", direction: "push" }],
  });
  expect(menu.textContent).toContain("The main Push button sends to origin/topic.");
  expect(syncButton("Push").dataset.gitSync).toBe("send");
  expect(git.startSync).not.toHaveBeenCalled();
});

it("keeps the Pull choice local until the next primary click and restores focus on Escape", async () => {
  const { git, planContact, inspectContact } = await quickPull();
  const arrow = syncButton("Pull options");
  await act(async () => arrow.click());
  const menu = present(host.querySelector('.kdg-sync-panel[role="dialog"]'), "pull menu");
  expect(menu.textContent).toContain("origin/topic");
  expect(menu.textContent).not.toContain("https://example.test/a");
  act(() => syncButton("Connection").click());
  expect(menu.textContent).toContain("https://example.test/a");
  expect(host.querySelector(".kdg-form-sheet")).toBeNull();
  await act(async () => fetchButton("Rebase").click());
  expect(syncButton("Pull").title).toContain("Rebase");
  expect(git.startSync).not.toHaveBeenCalled();
  expect(planContact).not.toHaveBeenCalled();
  expect(inspectContact).not.toHaveBeenCalled();
  key(menu, "Escape");
  expect(document.activeElement).toBe(arrow);
  expect(menu.isConnected).toBe(false);
  const main = syncButton("Pull");
  expect(main.dataset.gitSyncAccess).toBe("anonymous");
  expect(main.dataset.gitSyncKind).toBe("pull");
  expect(main.dataset.gitSync).toBe("rebase");
  const click = new MouseEvent("click", { bubbles: true });
  await act(async () => { main.dispatchEvent(click); main.click(); });
  expect(git.startSync).toHaveBeenCalledExactlyOnceWith("scope", "status", "rebase", click);
});

it("shows each fetch address once before remembering access and submits only the complete all-remotes grant", async () => {
  const { git } = await client();
  const source = { remote: "origin", address: "https://example.test/a", access: "anonymous", reference: null,
    reason: "chooseRemote", primary: false, intentId: "read" } as const;
  const backup = { ...source, remote: "backup", address: "https://example.test/b", intentId: "backup" };
  vi.mocked(git.syncOptions).mockImplementation(async (scope, version, settings) => {
    const saved = settings.access[0]?.access === "systemCredentials";
    return { ok: true, value: { scope, version, pull: [], push: [], fetchAll: saved ? "all" : null, fetch: [
      { ...source, reason: saved ? "chooseAccess" : "chooseRemote" },
      { ...source, access: "systemCredentials", intentId: "credentials", primary: saved, reason: saved ? null : "chooseAccess" },
      backup,
    ] } };
  });
  await act(async () => present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh").click());
  act(() => syncButton("Fetch").click());
  const menu = present(host.querySelector(".kdg-sync-panel"), "fetch");
  expect(menu.textContent?.split(source.address)).toHaveLength(2);
  expect(menu.textContent).toContain(backup.address);
  await act(async () => syncButton("Remember origin · System credentials · " + source.address).click());
  expect(git.startSync).not.toHaveBeenCalled();
  expect(syncButton("Fetch").dataset.gitSync).toBe("credentials");
  const all = fetchButton("Fetch all remotes");
  expect(all.dataset.gitSyncAccess).toBeUndefined();
  expect(all.dataset.gitSyncKind).toBe("fetchAll");
  await act(async () => all.click());
  expect(git.startSync).toHaveBeenCalledExactlyOnceWith("scope", "status", "all", expect.any(MouseEvent));
});

it("requires explicit publication and closes the options on repeat or outside press", async () => {
  const { git } = await client();
  const option = { remote: "fork", address: "git@example.test:project", access: "sshAgent", reference: "refs/heads/new",
    primary: false, reason: "publish", intentId: "publish" } as const;
  vi.mocked(git.syncOptions).mockResolvedValue({ ok: true,
    value: { scope: "scope", version: "status", fetch: [], pull: [], fetchAll: null, push: [option] } });
  await act(async () => present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh").click());
  const main = syncButton("Push");
  expect(main.dataset.gitSync).toBeUndefined();
  act(() => main.click());
  expect(host.querySelector(".kdg-sync-panel")?.textContent).toContain("publish a new branch");
  act(() => main.click());
  expect(host.querySelector(".kdg-sync-panel")).toBeNull();
  act(() => syncButton("Push options").click());
  act(() => { host.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })); });
  expect(host.querySelector(".kdg-sync-panel")).toBeNull();
  act(() => main.click());
  expect(git.startSync).not.toHaveBeenCalled();
  const publish = present(host.querySelector<HTMLButtonElement>('.kdg-sync-panel [data-git-sync="publish"]'), "publish");
  expect(publish.dataset.gitSyncAccess).toBe("sshAgent");
  await act(async () => publish.click());
  expect(git.startSync).toHaveBeenCalledExactlyOnceWith("scope", "status", "publish", expect.any(MouseEvent));
});

async function pull(relation: "fastForward" | "diverged", changes: boolean, missing = false) {
  const upstream = "refs/remotes/team/fork/main";
  const tip = "d".repeat(40);
  const local = { ...ref("refs/heads/topic"), upstream };
  const tracked = { ...ref(upstream), oid: tip, commit: tip };
  const actions = await client([local, changes ? ref(upstream) : tracked], [{ ...origin, name: "team/fork" }]);
  const { git, planContact, inspectContact } = actions;
  vi.mocked(git.planIntegration).mockImplementation(async (scope, version, kind, target, reference) => ({
    ok: true, value: {
      scope, version, target, reference, kind, branch: "topic", head: local.oid, token: "approve-" + kind, relation,
      published: kind === "rebase", commits: [{ oid: tip, subject: kind === "rebase" ? "Local commit" : "Incoming commit" }],
    },
  }));
  await openReview("Pull");
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "team/fork", "fetch", "anonymous",
    { pull: { reference: "refs/heads/main" } });
  expect(inspectContact).not.toHaveBeenCalled();
  inspectContact.mockResolvedValueOnce({ ok: true, value: {
    scope: "scope", version: "status", name: "team/fork", token: "download", heads: 1, prune: false,
    tip: missing ? undefined : tip,
    changes: changes ? [{ reference: upstream, old: local.oid, new: tip }] : [],
  } });
  await act(async () => contactButton("Download for review").click());
  return { ...actions, local, tracked, upstream, tip };
}

it("fast-forwards only the requested upstream after publication and a fresh snapshot", async () => {
  const { git, startPlan, local, tracked, tip, upstream } = await pull("fastForward", true);
  const next = { ...snapshot([local, tracked]), version: "new" };
  vi.mocked(git.snapshot).mockResolvedValue({ ok: true, value: next });
  await act(async () => contactButton("Apply fetch").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "download", expect.any(MouseEvent));
  await act(async () => fetchButton("Compare before pull").click());
  expect(git.planIntegration).toHaveBeenCalledExactlyOnceWith("scope", "new", "merge", tip, upstream);
  expect(host.textContent).toContain("Incoming commit");
  await act(async () => fetchButton("Fast-forward").click());
  expect(startPlan).toHaveBeenLastCalledWith("scope", "approve-merge", expect.any(MouseEvent));
});

it.each(["merge", "rebase"] as const)("refuses divergent FF-only then reviews %s without another fetch", async kind => {
  const { git, startPlan, inspectContact } = await pull("diverged", false);
  expect(host.textContent).toContain("Tracking refs unchanged");
  expect(host.textContent).not.toContain("Already up to date");
  expect(git.planIntegration).not.toHaveBeenCalled();
  await act(async () => contactButton("Continue").click());
  await act(async () => fetchButton("Compare before pull").click());
  expect(host.textContent).toContain("Branches have diverged");
  expect(host.querySelector(".kdg-integration [data-git-plan]")).toBeNull();
  await act(async () => fetchButton("Review " + kind).click());
  expect(git.planIntegration).toHaveBeenCalledTimes(2);
  expect(inspectContact).toHaveBeenCalledOnce();
  expect(startPlan).not.toHaveBeenCalled();
  expect(host.textContent).toContain(kind === "merge" ? "Create a merge commit" : "Rebasing rewrites shared history");
  await act(async () => fetchButton(kind === "merge" ? "Merge" : "Rebase").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "approve-" + kind, expect.any(MouseEvent));
});

it("never integrates a local tracking ref that disappeared from the server or changed during Fetch", async () => {
  const { startPlan, git } = await pull("fastForward", false, true);
  expect(host.textContent).toContain("did not advertise");
  expect(host.querySelector(".kdg-contact-form [data-git-plan]")).toBeNull();
  expect(git.planIntegration).not.toHaveBeenCalled();
  expect(startPlan).not.toHaveBeenCalled();
});

it("stops after Fetch if the tracking ref no longer matches the observation", async () => {
  const { git, startPlan } = await pull("fastForward", true);
  await act(async () => contactButton("Apply fetch").click());
  expect(host.textContent).toContain("no longer matches");
  expect(git.planIntegration).not.toHaveBeenCalled();
  expect(startPlan).toHaveBeenCalledOnce();
});

it("shows refresh activity only while the working tree is being read, including a failed read", async () => {
  const { git, view, panel } = await client();
  const refresh = () => present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh");
  const reading = () => refresh().classList.contains("kdg-refreshing");
  for (const result of [{ ok: true, value: snapshot([]) }, { ok: false, error: "unavailable" }] as const) {
    let finish!: (value: GitResult<GitSnapshot>) => void;
    vi.mocked(git.snapshot).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    await act(async () => refresh().click());
    expect(refresh().disabled).toBe(true);
    expect(reading()).toBe(true);
    await act(async () => finish(result));
    expect(reading()).toBe(false);
    expect(refresh().disabled).toBe(false);
  }
  await act(async () => view.update({ ...panel, interactive: false }));
  expect(refresh().disabled).toBe(true);
  expect(reading()).toBe(false);
});

it("refreshes the push transport in place before inspecting a changed origin", async () => {
  const { remotes, planContact, cancelContact, inspectContact } = await client([], [origin]);
  await openReview("Push");
  expect(planContact.mock.calls[planContact.mock.calls.length - 1]?.[4]).toBe("sshAgent");
  const address = "https://new.test/project";
  remotes.mockResolvedValue({ ok: true, value: [{ ...origin, push: address }] });
  planContact.mockImplementation(async (scope, version, name, direction, access, purpose) => ({
    ok: true, value: { scope, version, name, direction, access, purpose, token: "changed", address },
  }));
  const refresh = present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh");
  await act(async () => refresh.click());
  expect(cancelContact).toHaveBeenCalledWith("scope", "check-1");
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "push", "anonymous",
    { publishBranch: { branch: "topic", oid: "c".repeat(40), reference: "refs/heads/topic" } });
  expect(contactButton("Anonymous").getAttribute("aria-checked")).toBe("true");
  expect(host.querySelector(".kdg-contact-form")?.textContent).toContain(address);
  expect(inspectContact).not.toHaveBeenCalled();
});

async function choosePushDestination(name: string) {
  const dropdown = present(host.querySelector<HTMLButtonElement>('.kdg-contact-form [aria-haspopup="listbox"]'), "remote");
  await act(async () => dropdown.click());
  const option = present([...document.querySelectorAll<HTMLElement>('[role="option"]')]
    .find(o => o.textContent?.includes(name)), name);
  await act(async () => option.click());
}

it("drops a typed branch when the selected push destination disappears on refresh", async () => {
  const backup = { name: "backup", url: "https://backup.test/project", push: null };
  const { remotes, planContact, inspectContact, startPlan } = await client([], [origin, backup]);
  await openReview("Push");
  await choosePushDestination("backup");
  const field = () => present(host.querySelector<HTMLInputElement>(".kdg-contact-form input"), "remote branch");
  const set = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
  await act(async () => {
    set.call(field(), "private-draft");
    field().dispatchEvent(new Event("input", { bubbles: true }));
  });
  const refresh = () => act(async () => present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh").click());
  await refresh();
  expect(field().value).toBe("private-draft");
  remotes.mockResolvedValue({ ok: true, value: [origin] });
  planContact.mockClear();
  await refresh();
  expect(field().value).toBe("topic");
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "push", "sshAgent",
    { publishBranch: { branch: "topic", oid: "c".repeat(40), reference: "refs/heads/topic" } });
  for (const call of planContact.mock.calls) {
    if (call[2] === "origin") expect(call[5]).toMatchObject({ publishBranch: { reference: "refs/heads/topic" } });
  }
  remotes.mockResolvedValue({ ok: true, value: [origin, backup] });
  await refresh();
  expect(field().value).toBe("topic");
  expect(inspectContact).not.toHaveBeenCalled();
  expect(startPlan).not.toHaveBeenCalled();
});

it("requires new credentials and a new comparison on returning to a push destination", async () => {
  const { planContact, inspectContact, startPlan } = await client([], [
    { ...origin, push: null }, { name: "backup", url: "https://backup.test/project", push: null },
  ]);
  await openReview("Push");
  await act(async () => contactButton("System credentials").click());
  const before = "a".repeat(40);
  const after = "c".repeat(40);
  const reference = "refs/heads/topic";
  const branch = { branch: "topic", oid: after, reference };
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "push", "systemCredentials",
    { publishBranch: branch });
  inspectContact.mockResolvedValueOnce({ ok: true, value: {
    scope: "scope", version: "status", name: "origin", token: "comparison", reference, before, after,
    history: { branch: "topic", outgoing: [], outgoingTotal: 0, mode: "diverged",
      lost: [{ oid: before, subject: "Remote only" }], lostTotal: 1 },
  } });
  await act(async () => contactButton("Inspect destination").click());
  await act(async () => contactButton("Review force push").click());
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "push", "systemCredentials",
    { publishBranch: { ...branch, force: { token: "comparison", expected: before } } });
  for (const name of ["backup", "origin"]) {
    await choosePushDestination(name);
    expect(planContact).toHaveBeenLastCalledWith("scope", "status", name, "push", "anonymous", { publishBranch: branch });
    expect(contactButton("Inspect destination")).toBeTruthy();
    expect(host.textContent).not.toContain("Recheck for force push");
  }
  expect(inspectContact).toHaveBeenCalledOnce();
  expect(startPlan).not.toHaveBeenCalled();
});

it("reviews outgoing commits and offers tracking only after a successful branch push", async () => {
  const { planContact, inspectContact, startPlan, planRemote } = await client([
    ref("refs/heads/topic"), ref("refs/remotes/origin/topic"),
  ], [origin]);
  await openReview("Push");
  const oid = "c".repeat(40);
  const reference = "refs/heads/topic";
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "push", "sshAgent",
    { publishBranch: { branch: "topic", oid, reference } });
  expect(inspectContact).not.toHaveBeenCalled();
  inspectContact.mockResolvedValueOnce({ ok: true, value: {
    scope: "scope", version: "status", name: "origin", token: "approved", reference, before: null, after: oid,
    history: { branch: "topic", mode: "normal", outgoing: [{ oid, subject: "Outgoing change" }],
      outgoingTotal: 1, lost: [], lostTotal: 0 },
  } });
  await act(async () => contactButton("Inspect destination").click());
  expect(host.textContent).toContain("Outgoing change");
  expect(host.textContent).toContain("update a different branch or tag");
  expect(startPlan).not.toHaveBeenCalled();
  await act(async () => contactButton("Push").click());
  expect(startPlan).toHaveBeenCalledWith("scope", "approved", expect.any(MouseEvent));
  expect(host.querySelector('[aria-label="Server accepted the push"]')?.textContent).toContain(reference);
  expect(planRemote).not.toHaveBeenCalled();
  await act(async () => fetchButton("Set upstream").click());
  await act(async () => formReviewButton(".kdg-sync-panel .kdg-plan-form").click());
  expect(planRemote).toHaveBeenCalledWith("scope", "status",
    { kind: "setUpstream", branch: "topic", remote: "origin", merge: reference });
  expect(startPlan).toHaveBeenCalledTimes(1);
});

it("distinguishes Git counts from the preview window and prevents force with unreviewed losses", async () => {
  const { inspectContact, startPlan } = await client([], [origin]);
  await openReview("Push");
  const commits = (side: string) => Array.from({ length: 256 }, (_, i) => ({
    oid: i === 255 ? side.repeat(40) : side + (i + 1).toString(16).padStart(39, "0"), subject: "commit",
  }));
  inspectContact.mockResolvedValueOnce({ ok: true, value: {
    scope: "scope", version: "status", name: "origin", token: "comparison", reference: "refs/heads/topic",
    before: "a".repeat(40), after: "c".repeat(40),
    history: { branch: "topic", mode: "diverged", outgoing: commits("c"), outgoingTotal: 260, lost: commits("a"), lostTotal: 258 },
  } });
  await act(async () => contactButton("Inspect destination").click());
  const form = present(host.querySelector(".kdg-contact-form"), "push review");
  expect(form.textContent).toContain("latest 256 of 260 outgoing");
  expect(form.textContent).toContain("Git counted 258");
  expect(form.textContent).toContain("read only the latest 256");
  expect(form.textContent).toContain("even when objects are missing");
  expect(form.textContent).toContain("Force push unavailable");
  expect(form.textContent).not.toContain("Review force push");
  expect(form.querySelector("[data-git-plan]")).toBeNull();
  expect(startPlan).not.toHaveBeenCalled();
});

it.each([true, false])("requires a fresh inspection and matching lease to force push (changed tip %s)", async changed => {
  const { planContact, inspectContact, startPlan } = await client([], [origin]);
  await openReview("Push");
  const before = "a".repeat(40);
  const after = "c".repeat(40);
  const reference = "refs/heads/topic";
  const send = { scope: "scope", version: "status", name: "origin", reference, before, after };
  const history = { branch: "topic", outgoing: [], outgoingTotal: 0,
    lost: [{ oid: before, subject: "Remote only" }], lostTotal: 1 };
  inspectContact.mockResolvedValueOnce({ ok: true, value: {
    ...send, token: "comparison", history: { ...history, mode: "diverged" },
  } }).mockResolvedValueOnce({ ok: true, value: {
    ...send, token: "fresh", before: changed ? "b".repeat(40) : before, history: { ...history, mode: "force" },
  } });
  await act(async () => contactButton("Inspect destination").click());
  expect(host.textContent).toContain("Remote only");
  expect(host.querySelector(".kdg-contact-form [data-git-plan]")).toBeNull();
  await act(async () => contactButton("Review force push").click());
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "push", "sshAgent",
    { publishBranch: { branch: "topic", oid: after, reference, force: { token: "comparison", expected: before } } });
  expect(inspectContact).toHaveBeenCalledTimes(1);
  await act(async () => contactButton("Recheck for force push").click());
  expect(startPlan).not.toHaveBeenCalled();
  if (changed) {
    expect(host.querySelector(".kdg-contact-form [data-git-plan]")).toBeNull();
    expect(host.querySelector(".kdg-contact-form [role=alert]")).not.toBeNull();
  } else {
    await act(async () => contactButton("Force push with lease").click());
    expect(startPlan).toHaveBeenCalledWith("scope", "fresh", expect.any(MouseEvent));
  }
});

it("checks a missing push reply without ever retrying the mutation", async () => {
  const reminder = { id: "uncertain", remote: "origin", at: 100, reference: "refs/tags/release", before: "a".repeat(40), after: null };
  const { planContact, inspectContact, startPlan, git } = await client([], [origin], [], [reminder]);
  expect(planContact).not.toHaveBeenCalled();
  await act(async () => fetchButton("Check push (1)").click());
  expect(planContact).toHaveBeenCalledWith("scope", "status", "origin", "push", "sshAgent",
    { reconcilePush: { id: reminder.id } });
  expect(inspectContact).not.toHaveBeenCalled();
  inspectContact.mockResolvedValueOnce({ ok: true, value: {
    scope: "scope", version: "status", id: reminder.id, observation: "unadvertised", observed: null,
  } });
  await act(async () => contactButton("Check remote").click());
  expect(host.textContent).toContain("hidden or missing");
  expect(git.acknowledgePush).not.toHaveBeenCalled();
  expect(startPlan).not.toHaveBeenCalled();
});

it("keeps local dismissal available after the push destination is gone", async () => {
  const reminder = { id: "old", remote: null, at: 100, reference: "refs/heads/topic", before: "a".repeat(40), after: null };
  const { planContact, git, discover } = await client([], [], [], [reminder]);
  await act(async () => fetchButton("Check push (1)").click());
  vi.mocked(git.acknowledgePush).mockResolvedValueOnce({ ok: false, error: "indexJournal" })
    .mockResolvedValueOnce({ ok: true, value: undefined });
  await act(async () => fetchButton("Dismiss reminder").click());
  expect(host.textContent).toContain("Couldn’t confirm dismissal");
  discover.mockResolvedValueOnce({ ok: true, value: { scope: "scope", head: snapshot([]).head, linked: false, extent: "checkout" } });
  await act(async () => fetchButton("Dismiss reminder").click());
  expect(git.acknowledgePush).toHaveBeenCalledWith("scope", reminder.id, expect.any(MouseEvent));
  expect(host.textContent).not.toContain("Check push (1)");
  expect(planContact).not.toHaveBeenCalled();
});

it.each(["publishTag", "deleteTag"] as const)("reviews %s against the push URL and exact annotated tag", async kind => {
  const oid = "d".repeat(40);
  const deleting = kind === "deleteTag";
  const label = deleting ? "Delete remote tag" : "Publish tag";
  const { menu, planContact, inspectContact, startPlan } = await client([{ ...ref("refs/tags/release"), oid }], [origin]);
  const open = menu("release")(label);
  await act(async () => open.click());
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "push", "sshAgent",
    { [kind]: { name: "release", oid } });
  expect(inspectContact).not.toHaveBeenCalled();
  expect(host.querySelector(".kdg-contact-form")?.textContent).toContain("ssh://example.test/normalized");
  const plan = { scope: "scope", version: "status", name: "origin", token: "send", reference: "refs/tags/release",
    before: deleting ? oid : null, after: deleting ? null : oid };
  const peeled = "c".repeat(40);
  inspectContact.mockResolvedValueOnce({ ok: true, value: {
    ...plan, before: deleting ? peeled : null, after: deleting ? null : peeled,
  } }).mockResolvedValueOnce({ ok: true, value: plan });
  await act(async () => contactButton("Inspect destination").click());
  expect(host.querySelector(".kdg-contact-form [role=alert]")).not.toBeNull();
  expect(host.querySelector(".kdg-contact-form [data-git-plan]")).toBeNull();
  await act(async () => contactButton("Review again").click());
  await act(async () => contactButton("Inspect destination").click());
  expect(host.querySelector(".kdg-contact-form")?.textContent).toContain("refs/tags/release");
  expect(host.textContent).toContain("preserves exact names and uses direct references");
  expect(host.textContent).toContain("A hidden symbolic reference could " + (deleting ? "delete" : "update"));
  expect(startPlan).not.toHaveBeenCalled();
  await act(async () => contactButton(label).click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "send", expect.any(MouseEvent));
});

async function reviewAllRemotes() {
  const { git, planContact, inspectContact, startPlan } = await client([], [origin, { ...origin, name: "backup" }]);
  await openReview("Fetch");
  const choose = present(host.querySelector<HTMLButtonElement>('[aria-label="Fetch remotes"] [aria-haspopup="listbox"]'), "remote");
  await act(async () => choose.click());
  const all = present([...document.querySelectorAll<HTMLElement>('[role="option"]')]
    .find(o => o.textContent?.includes("All remotes")), "all");
  await act(async () => all.click());
  await act(async () => fetchButton("Review prune").click());
  await act(async () => fetchButton("Review destination").click());
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "fetch", "anonymous", "prune");
  expect(inspectContact).not.toHaveBeenCalled();
  inspectContact.mockResolvedValueOnce({ ok: true, value: {
    scope: "scope", version: "status", token: "apply", name: "origin", heads: 1, prune: true,
    changes: [{ reference: "refs/remotes/origin/old", old: "b".repeat(40), new: null }],
  } }).mockResolvedValueOnce({ ok: false, error: "remoteFailed" });
  await act(async () => contactButton("Download for review").click());
  expect(host.querySelector(".kdg-contact-form")?.textContent).toContain("refs/remotes/origin/old");
  expect(startPlan).not.toHaveBeenCalled();
  return { git, planContact, inspectContact, startPlan };
}

it.each(["cancel", "failed snapshot"])("keeps the first fetch name in Activity after %s", async mode => {
  const { git, startPlan } = await reviewAllRemotes();
  startPlan.mockResolvedValueOnce({ ok: true, value: "unknown" });
  if (mode === "failed snapshot") {
    vi.mocked(git.snapshot).mockResolvedValueOnce({ ok: false, error: "unavailable" });
  }
  await act(async () => contactButton("Apply and prune").click());
  if (mode === "cancel") await act(async () => contactButton("Cancel").click());
  const status = host.querySelector(".kdg-activity-bar [role=status]")?.textContent;
  expect(status).toContain("Fetch · origin · Update not confirmed");
  expect(status).not.toContain("backup");
  expect(status).not.toContain(origin.url);
  expect(startPlan).toHaveBeenCalledOnce();
});

it("reviews pruning before updating, refreshes the graph and keeps a separate result for a failed second remote", async () => {
  const { git, planContact, inspectContact, startPlan } = await reviewAllRemotes();
  const next = snapshot([]);
  next.version = "new";
  if (next.repository) next.repository.graphVersion = "updated";
  vi.mocked(git.snapshot).mockResolvedValue({ ok: true, value: next });
  await act(async () => contactButton("Apply and prune").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "apply", expect.any(MouseEvent));
  expect(planContact).toHaveBeenLastCalledWith("scope", "new", "backup", "fetch", "anonymous", "prune");
  expect(inspectContact).toHaveBeenCalledOnce();
  await act(async () => contactButton("Download for review").click());
  expect(host.querySelector(".kdg-contact-form [role=alert]")).not.toBeNull();
  await act(async () => contactButton("Skip remote").click());
  expect(host.textContent).toContain("origin · Updated");
  expect(host.textContent).toContain("backup · ");
  expect(startPlan).toHaveBeenCalledOnce();
});

it("cancels the approved download without changing any tracking ref", async () => {
  const { inspectContact, startPlan, cancelContact } = await client([], [origin]);
  await openReview("Fetch");
  await act(async () => fetchButton("Review destination").click());
  inspectContact.mockResolvedValueOnce({ ok: true, value: {
    scope: "scope", version: "status", token: "update", name: "origin", heads: 1, prune: false,
    changes: [{ reference: "refs/remotes/origin/new", old: null, new: "b".repeat(40) }],
  } });
  await act(async () => contactButton("Download for review").click());
  await act(async () => contactButton("Cancel").click());
  expect(cancelContact).toHaveBeenCalledWith("scope", "check-1");
  expect(startPlan).not.toHaveBeenCalled();
});

async function connection() {
  const ui = await client([], [origin]);
  const check = ui.menu("origin")("Check connection…");
  await act(async () => check.click());
  return ui;
}

it.each(["remote", "submodule"])("retries only the stop request for a pending %s inspection", async kind => {
  const ui = kind === "remote" ? await connection() : await client();
  const { git, cancelContact, inspectContact, startPlan } = ui;
  if (kind === "submodule") {
    const index = "a".repeat(40);
    vi.mocked(git.snapshot).mockResolvedValue({ ok: true, value: { ...snapshot([]), submodulesUnchecked: true } });
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    vi.mocked(git.submodules).mockResolvedValue({ ok: true, value: [
      { path: "lib", index, head: index, state: { kind: "uninitialized" } },
    ] });
    vi.mocked(git.planSubmodule).mockResolvedValue({ ok: true, value: {
      scope: "scope", version: "status", purpose: "submodule", direction: "fetch", name: "lib",
      address: "https://example.test/lib", access: "anonymous", token: "contact",
    } });
    await act(async () => fetchButton("Submodules").click());
    await act(async () => fetchButton("Review initialization").click());
  }
  let finish!: (value: Awaited<ReturnType<GitOperations["inspectContact"]>>) => void;
  inspectContact.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  cancelContact.mockRejectedValueOnce(new Error("not delivered"));
  await act(async () => fetchButton(kind === "remote" ? "Check remote" : "Download for review").click());
  await act(async () => (kind === "remote" ? contactButton("Cancel") : fetchButton("Cancel download")).click());
  expect(host.textContent).toContain("Approval withdrawn");
  expect(host.textContent).toContain("may still be running");
  expect(cancelContact).toHaveBeenCalledOnce();
  if (kind === "submodule") {
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(git.planSubmodule).toHaveBeenCalledOnce();
    expect(cancelContact).toHaveBeenCalledOnce();
  }
  await act(async () => fetchButton("Retry stop request").click());
  const token = kind === "remote" ? "check-1" : "contact";
  expect(cancelContact.mock.calls).toEqual([["scope", token], ["scope", token]]);
  await act(async () => finish(kind === "submodule"
    ? { ok: true, value: { kind: "submodule", scope: "scope", version: "status", path: "lib", current: null,
      address: "https://example.test/lib", index: "a".repeat(40), token: "late-apply" } }
    : { ok: true, value: { scope: "scope", version: "status", branches: 37, tags: 1 } }));
  expect(host.textContent).toContain("Stop requested");
  expect(ui.confirm()).toBeNull();
  expect(host.textContent).not.toContain("Branches 37");
  expect(inspectContact).toHaveBeenCalledOnce();
  expect(startPlan).not.toHaveBeenCalled();
});

it("reloads the connection transport on focus and retires a removed remote on change", async () => {
  const { remotes, planContact, cancelContact, inspectContact, changed, confirm } = await connection();
  await act(async () => contactButton("System credentials").click());
  const url = "ssh://example.test/other";
  remotes.mockResolvedValue({ ok: true, value: [{ ...origin, url }] });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  expect(remotes).toHaveBeenCalledTimes(2);
  expect(item("origin").title).toContain(url);
  expect(cancelContact).toHaveBeenCalledWith("scope", "check-2");
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "fetch", "sshAgent", "check");
  expect(host.querySelector('[aria-label="HTTPS access"]')).toBeNull();
  remotes.mockResolvedValue({ ok: true, value: [] });
  await act(async () => changed());
  expect(remotes).toHaveBeenCalledTimes(3);
  expect(host.querySelector('.kdg-nav-item[aria-label="origin"]')).toBeNull();
  expect(host.textContent).toContain("This remote is no longer available.");
  expect(cancelContact).toHaveBeenCalledWith("scope", "check-3");
  expect(confirm()).toBeNull();
  expect(inspectContact).not.toHaveBeenCalled();
});

it("keeps the selected push destination across unrelated notifications and transport changes", async () => {
  const { remotes, planContact, cancelContact, changed } = await connection();
  await act(async () => contactButton("Push destination").click());
  await act(async () => changed());
  expect(planContact).toHaveBeenCalledTimes(2);
  expect(cancelContact).not.toHaveBeenCalledWith("scope", "check-2");
  remotes.mockResolvedValue({ ok: true, value: [{ ...origin, push: null }] });
  await act(async () => changed());
  expect(cancelContact).toHaveBeenCalledWith("scope", "check-2");
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "push", "anonymous", "check");
  expect(contactButton("Push destination").getAttribute("aria-checked")).toBe("true");
});

it("plans locally, resets HTTPS consent across destinations and reads refs once on confirmation", async () => {
  const { planContact, inspectContact, confirm, startPlan } = await connection();
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "fetch", "anonymous", "check");
  expect(host.querySelector(".kdg-contact-form")?.textContent).toContain("https://example.test/normalized");
  await act(async () => contactButton("System credentials").click());
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "fetch", "systemCredentials", "check");
  await act(async () => contactButton("Push destination").click());
  expect(planContact).toHaveBeenLastCalledWith("scope", "status", "origin", "push", "sshAgent", "check");
  expect(host.querySelector(".kdg-contact-form")?.textContent).toContain("ssh://example.test/normalized");
  expect(host.querySelector('[aria-label="HTTPS access"]')).toBeNull();
  await act(async () => contactButton("Fetch destination").click());
  expect(contactButton("Anonymous").getAttribute("aria-checked")).toBe("true");
  expect(inspectContact).not.toHaveBeenCalled();
  inspectContact.mockResolvedValueOnce({ ok: true, value: { scope: "scope", version: "status", branches: 0, tags: 0 } });
  const button = contactButton("Check remote");
  expect(confirm()).toBe(button);
  expect(button.dataset.gitPlan).toBe("check-4");
  await act(async () => { button.click(); button.click(); });
  expect(inspectContact).toHaveBeenCalledOnce();
  expect(inspectContact).toHaveBeenCalledWith("scope", "check-4", expect.any(MouseEvent));
  expect(host.querySelector(".kdg-contact-form [role=status]")?.textContent).toMatch(/Branches 0.*Tags 0.*Write access was not checked/);
  expect(startPlan).not.toHaveBeenCalled();
  expect(confirm()).toBeNull();
});

it("requires a fresh plan and another click after an error and rejects a mismatched reply", async () => {
  const { inspectContact, confirm } = await connection();
  inspectContact.mockResolvedValueOnce({ ok: false, error: "remoteTimeout" })
    .mockResolvedValueOnce({ ok: true, value: { scope: "other", version: "status", branches: 85, tags: 0 } });
  await act(async () => contactButton("Check remote").click());
  expect(host.querySelector(".kdg-contact-form [role=alert]")?.textContent).toMatch(/in time/);
  expect(confirm()).toBeNull();
  await act(async () => contactButton("Review again").click());
  expect(confirm()?.dataset.gitPlan).toBe("check-2");
  expect(inspectContact).toHaveBeenCalledOnce();
  await act(async () => contactButton("Check remote").click());
  expect(host.querySelector(".kdg-contact-form [role=alert]")?.textContent).toContain("out of date");
  expect(host.textContent).not.toContain("Branches 85");
});

it("discards a late credential plan when the user chooses the SSH destination", async () => {
  const { planContact, confirm, cancelContact } = await connection();
  let resolve!: (value: GitResult<GitContact>) => void;
  planContact.mockReturnValueOnce(new Promise(done => { resolve = done; }));
  await act(async () => contactButton("System credentials").click());
  expect(confirm()).toBeNull();
  await act(async () => contactButton("Push destination").click());
  await act(async () => resolve({ ok: true, value: {
    scope: "scope", version: "status", name: "origin", direction: "fetch", access: "systemCredentials",
    token: "obsolete", purpose: "check", address: "https://example.test/obsolete",
  } }));
  expect(confirm()?.dataset.gitPlan).toBe("check-2");
  expect(cancelContact).toHaveBeenCalledWith("scope", "check-1");
  expect(cancelContact).toHaveBeenCalledWith("scope", "obsolete");
  expect(host.textContent).not.toContain("obsolete");
});

it.each(["Cancel", "hidden", "version", "scope"] as const)("cancels the pending check on %s and ignores a late success", async reason => {
  const { inspectContact, cancelContact, view, panel, git, discover } = await connection();
  let resolve!: (value: GitResult<GitAdvertisement>) => void;
  inspectContact.mockReturnValueOnce(new Promise(done => { resolve = done; }));
  await act(async () => contactButton("Check remote").click());
  expect(contactButton("Push destination").disabled).toBe(true);
  await act(async () => {
    if (reason === "Cancel") contactButton("Cancel").click();
    if (reason === "hidden") view.update({ place: "hidden" });
    if (reason === "version") {
      vi.mocked(git.snapshot).mockResolvedValueOnce({ ok: true, value: { ...snapshot([]), version: "next" } });
      window.dispatchEvent(new Event("focus"));
    }
    if (reason === "scope") {
      const next = { ...snapshot([]), scope: "elsewhere" };
      discover.mockResolvedValueOnce({ ok: true, value: { scope: next.scope, head: next.head, linked: false, extent: "checkout" } });
      vi.mocked(git.snapshot).mockResolvedValueOnce({ ok: true, value: next });
      view.update({ ...panel, workspace: { ...workspace, instance: "new", cwd: "/next" } });
    }
  });
  expect(cancelContact).toHaveBeenCalledOnce();
  expect(cancelContact).toHaveBeenCalledWith("scope", "check-1");
  if (reason === "hidden") await act(async () => view.update(panel));
  await act(async () => resolve({ ok: true, value: { scope: "scope", version: "status", branches: 37, tags: 2 } }));
  expect(host.querySelector(".kdg-contact-form")).toBeNull();
  expect(host.textContent).not.toContain("Branches 37");
});

function remoteField(label: string, value: string) {
  const field = present([...host.querySelectorAll(".kdg-remote-form label")]
    .find(el => el.textContent?.startsWith(label))?.querySelector("input"), label);
  const set = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
  act(() => {
    set.call(field, value);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
async function checkRemote() {
  const review = present([...host.querySelectorAll(".kdg-remote-form button")].find(b => b.textContent === "Review"), "review");
  await act(async () => { review.dispatchEvent(new MouseEvent("click", { bubbles: true })); });
}

it("switches between the two real forms and adds a first remote without fetching", async () => {
  const { add, planRemote, startPlan, confirm, remotes } = await client();
  const plus = present(host.querySelector<HTMLButtonElement>('[data-create="remote"]'), "add remote");
  act(() => add().click());
  act(() => plus.click());
  expect(host.querySelectorAll(".kdg-form-sheet")).toHaveLength(1);
  remoteField("Remote name", "origin");
  remoteField("Fetch URL", origin.url);
  planRemote.mockResolvedValueOnce({ ok: false, error: "remoteExists" });
  await checkRemote();
  expect(host.textContent).toContain("already in use");
  expect(confirm()).toBeNull();
  remoteField("Remote name", "upstream");
  await checkRemote();
  expect(planRemote).toHaveBeenLastCalledWith("scope", "status", {
    kind: "add", name: "upstream", url: origin.url, push: null,
  });
  const button = present(confirm(), "confirmed remote");
  const click = new MouseEvent("click", { bubbles: true });
  await act(async () => { button.dispatchEvent(click); button.click(); });
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "remote-plan", click);
  expect(remotes).toHaveBeenCalledTimes(2);
});

it("previews the effects of a push-only edit separately from changing the fetch URL", async () => {
  const { menu, planRemote, confirm, startPlan } = await client([], [origin]);
  const edit = menu("origin")("Edit remote URLs");
  await act(async () => edit.click());
  remoteField("Push URL", "ssh://example.test/push");
  await checkRemote();
  expect(host.textContent).toContain("Only the push URL changes");
  expect(host.textContent).not.toContain("Local branches (");
  expect(host.textContent).toContain("Branches without explicit remote settings may also push to origin by default");
  expect(host.textContent).not.toContain("refs/remotes/origin/topic");
  expect(confirm()).toBeTruthy();
  remoteField("Push URL", origin.push);
  remoteField("Fetch URL", "https://example.test/new");
  expect(confirm()).toBeNull();
  await checkRemote();
  expect(planRemote).toHaveBeenLastCalledWith("scope", "status", {
    kind: "setUrl", name: "origin", url: "https://example.test/new", push: null,
  });
  expect(host.textContent).toContain("Clear the old remote-tracking references");
  expect(host.textContent).toContain("refs/remotes/origin/topic");
  expect(host.textContent).toContain("Local branches (1)");
  expect(startPlan).not.toHaveBeenCalled();
});

it("keeps Remotes available when folding an address match without tracking refs", async () => {
  const { remotes } = await client([], [origin]);
  filter("example.test");
  const heading = () => present([...host.querySelectorAll<HTMLButtonElement>(".kdg-nav-group")]
    .find(button => button.textContent?.includes("Remotes")), "remotes heading");
  act(() => heading().click());
  expect(heading().getAttribute("aria-expanded")).toBe("false");
  const matches = () => [...host.querySelectorAll<HTMLButtonElement>('.kdg-nav-item[aria-label="origin"]')];
  // VirtualList can still be drawing the outgoing row during the fold.
  for (const row of matches()) expect(row.closest('[inert][aria-hidden="true"]')).not.toBeNull();
  act(() => heading().click());
  expect(heading().getAttribute("aria-expanded")).toBe("true");
  const active = matches().filter(row => !row.closest('[inert], [aria-hidden="true"]'));
  expect(active).toHaveLength(1);
  expect(active[0].title).toContain(origin.url);
  expect(remotes).toHaveBeenCalledOnce();
});

it("retries a failed address search in folded Remotes without clearing the filter", async () => {
  const { remotes } = await client([], [origin]);
  filter(origin.url);
  const currentFilter = () => host.querySelector<HTMLInputElement>(".kdg-nav-filter input")?.value;
  const heading = () => present([...host.querySelectorAll<HTMLButtonElement>(".kdg-nav-group")]
    .find(button => button.textContent?.includes("Remotes")), "remotes heading");
  act(() => heading().click());
  const refresh = () => act(async () => present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh").click());
  remotes.mockResolvedValueOnce({ ok: false, error: "unavailable" });
  await refresh();
  const nav = present(host.querySelector(".kdg-navigation"), "navigation");
  expect(nav.textContent).toContain("Couldn’t read remotes. Choose Refresh Git to retry.");
  expect(nav.textContent).not.toContain("No matches");
  expect(currentFilter()).toBe(origin.url);
  const updated = { ...origin, url: origin.url + "/updated" };
  remotes.mockResolvedValue({ ok: true, value: [updated] });
  await refresh();
  expect(nav.textContent).not.toContain("Couldn’t read remotes");
  expect(heading().getAttribute("aria-expanded")).toBe("false");
  expect(currentFilter()).toBe(origin.url);
  // Retry remounts a folded list. Its opening frame has zero height,
  // so the virtualizer mounts the first result only as the fold grows.
  vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame", "performance"] });
  try {
    act(() => heading().click());
    act(() => { vi.advanceTimersByTime(300); });
    expect(heading().getAttribute("aria-expanded")).toBe("true");
    expect(currentFilter()).toBe(origin.url);
    const active = [...nav.querySelectorAll<HTMLButtonElement>('.kdg-nav-item[aria-label="origin"]')]
      .filter(row => !row.closest('[inert], [aria-hidden="true"]'));
    expect(active).toHaveLength(1);
    expect(active[0].querySelector(".kdg-nav-detail")?.textContent).toBe(updated.url);
    expect(active[0].title).toBe("Fetch " + updated.url + "\nPush " + updated.push);
  } finally {
    vi.useRealTimers();
  }
});

it("keeps sidebar rows in place during refresh without using old worktrees or remote settings", async () => {
  const others = Array.from({ length: 20 }, (_, i) => ({ ...origin, name: "extra-" + i }));
  const { remotes, worktrees, changed, menu, openWorktree, planBranch } = await client([ref("refs/heads/next")],
    [origin, ...others], [linked, { ...linked, id: "assigned", path: "/team" }]);
  const list = present(host.querySelector('[data-nav-area="remotes"] .kdg-nav-list'), "remote settings list");
  act(() => {
    list.scrollTop = 52;
    list.dispatchEvent(new Event("scroll"));
  });
  const remote = item("origin");
  const tree = item("team");
  remote.focus();
  let finishRemotes!: (value: GitResult<GitRemote[]>) => void;
  let finishTrees!: (value: GitResult<GitWorktree[]>) => void;
  remotes.mockReturnValueOnce(new Promise(resolve => { finishRemotes = resolve; }));
  worktrees.mockReturnValueOnce(new Promise(resolve => { finishTrees = resolve; }));
  await act(async () => changed());
  expect(host.textContent).not.toContain("Reading remotes");
  expect(item("origin")).toBe(remote);
  expect(item("team")).toBe(tree);
  expect(document.activeElement).toBe(remote);
  expect(list.scrollTop).toBe(52);
  key(remote, "Enter");
  key(tree, "ContextMenu");
  await doubleClick("team");
  menu("origin");
  expect(document.querySelector('[role="menuitem"]')).toBeNull();
  expect(host.querySelector(".kdg-form-sheet")).toBeNull();
  expect(openWorktree).not.toHaveBeenCalled();
  const visit = menu("First")("Open working directory");
  expect(document.body.textContent).not.toContain("Remove worktree");
  key(visit, "Escape");
  await doubleClick("next");
  expect(planBranch).toHaveBeenCalledOnce();
  key(present(host.querySelector(".kdg-branch-form"), "checkout"), "Escape");
  await act(async () => {
    finishRemotes({ ok: false, error: "unavailable" });
    finishTrees({ ok: true, value: [{ ...linked, path: "/other/fresh" }] });
  });
  expect(host.textContent).toContain("Couldn’t read remotes");
  expect(item("origin").getAttribute("aria-disabled")).toBe("true");
  expect(item("fresh").getAttribute("aria-disabled")).toBeNull();
  await act(async () => changed());
  expect(item("origin").getAttribute("aria-disabled")).toBeNull();
});

it("keeps other repositories through local changes and drops rows when the project binding changes", async () => {
  const pending: Array<(result: GitResult<GitProjectWorktrees>) => void> = [];
  const projectWorktrees = vi.fn<NonNullable<GitOperations["projectWorktrees"]>>(
    () => new Promise(resolve => pending.push(resolve)));
  const { worktrees, changed, discover, git, open } = await client([], [], [linked], undefined, undefined, undefined, projectWorktrees);
  const otherRepositories = () => host.querySelector('[aria-label="Other repositories"]')?.textContent;
  const answer = (branch: string) => act(async () => {
    const main = { path: "/k0", head: "d".repeat(40), branch, main: true, locked: false, available: true, workspace: false, teams: [] };
    present(pending.shift(), "pending project catalog")({
      ok: true, value: { unavailable: [], repositories: [{
        folderId: "k0", folderPath: "/k0", current: false, worktrees: [
          main, { ...main, path: "/team", branch: "uart", main: false, teams: ["one"] },
        ],
      }] },
    });
  });
  const expectNeighbor = (branch: string) => expect(otherRepositories()).toEqual(expect.stringContaining(branch));
  const refresh = () => act(async () => present(host.querySelector<HTMLButtonElement>('[title="Refresh Git"]'), "refresh").click());
  expect(projectWorktrees).toHaveBeenCalledExactlyOnceWith("scope");
  await act(async () => changed());
  await act(async () => changed());
  expect(worktrees).toHaveBeenCalledTimes(3);
  expect(projectWorktrees).toHaveBeenCalledOnce();
  await answer("neighbor-main");
  expectNeighbor("neighbor-main");
  expect(item("First").textContent).toContain("k0 · In use · uart");
  await act(async () => changed());
  await act(async () => changed());
  expect(worktrees).toHaveBeenCalledTimes(5);
  expect(projectWorktrees).toHaveBeenCalledOnce();
  expectNeighbor("neighbor-main");
  expect(item("First").textContent).toContain("k0 · In use · uart");

  await refresh();
  expect(projectWorktrees).toHaveBeenCalledTimes(2);
  expectNeighbor("neighbor-main");
  await answer("neighbor-renamed");
  expectNeighbor("neighbor-renamed");

  await refresh();
  await act(async () => changed("projectFolders"));
  expect(otherRepositories()).toBeUndefined();
  await act(async () => changed("projectFolders"));
  await answer("revoked-neighbor");
  expect(otherRepositories()).toBeUndefined();
  expect(projectWorktrees.mock.calls).toEqual([["scope"], ["scope"], ["scope"], ["scope"]]);
  await answer("restored-neighbor");
  expectNeighbor("restored-neighbor");

  await refresh();
  const next = { ...snapshot([]), scope: "new" };
  discover.mockResolvedValueOnce({ ok: true, value: { scope: next.scope, head: next.head, linked: true, extent: "checkout" } });
  vi.mocked(git.snapshot).mockResolvedValueOnce({ ok: true, value: next });
  await doubleClick("First");
  await open();
  expect(projectWorktrees).toHaveBeenLastCalledWith("new");
  expect(otherRepositories()).toBeUndefined();
  await answer("former-checkout");
  expect(otherRepositories()).toBeUndefined();
  await answer("current-checkout");
  expectNeighbor("current-checkout");
});

it("drops the previous checkout's sidebar on failed discovery of its replacement lists", async () => {
  const { discover, git, changed, worktrees, remotes, open } = await client([], [origin], [linked]);
  let finish!: (value: GitResult<GitRemote[]>) => void;
  remotes.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  await act(async () => changed());
  const next = { ...snapshot([]), scope: "new" };
  discover.mockResolvedValueOnce({ ok: true, value: { scope: next.scope, head: next.head, linked: true, extent: "checkout" } });
  vi.mocked(git.snapshot).mockResolvedValueOnce({ ok: true, value: next });
  remotes.mockResolvedValue({ ok: false, error: "unavailable" });
  worktrees.mockResolvedValue({ ok: false, error: "unavailable" });
  await doubleClick("First");
  await open();
  await act(async () => finish({ ok: true, value: [{ ...origin, name: "obsolete" }] }));
  const nav = present(host.querySelector(".kdg-navigation"), "navigation");
  expect(nav.textContent).toContain("Couldn’t read worktrees");
  expect(nav.textContent).toContain("Couldn’t read remotes");
  expect(nav.querySelector('[aria-label="origin"], [aria-label="obsolete"], [aria-label="team"]')).toBeNull();
});

it("demands fresh settings only when expanded and ignores a late settings read", async () => {
  const { remotes, menu, planRemote, startPlan } = await client([], [origin, { name: "hidden", url: null, push: null }]);
  const group = present([...host.querySelectorAll<HTMLButtonElement>(".kdg-nav-group")]
    .find(b => b.textContent?.includes("Remotes")), "remotes heading");
  const hidden = menu("hidden");
  expect(hidden("Edit remote URLs").getAttribute("aria-disabled")).toBe("true");
  key(hidden("Remove remote"), "Escape");
  act(() => group.click());
  const focus = () => act(async () => { window.dispatchEvent(new Event("focus")); });
  await focus();
  expect(remotes).toHaveBeenCalledOnce();
  let resolve!: (value: GitResult<GitRemote[]>) => void;
  remotes.mockReturnValueOnce(new Promise(done => { resolve = done; }));
  act(() => group.click());
  await focus();
  expect(remotes).toHaveBeenCalledTimes(2);
  await act(async () => resolve({ ok: true, value: [{ ...origin, name: "obsolete" }] }));
  expect(remotes).toHaveBeenCalledTimes(3);
  expect(host.textContent).not.toContain("obsolete");
  const remove = menu("origin")("Remove remote");
  await act(async () => remove.click());
  expect(planRemote).toHaveBeenCalledWith("scope", "status", { kind: "remove", name: "origin" });
  expect(host.textContent).toContain("Remove only the local remote");
  expect(host.textContent).toContain("refs/remotes/origin/topic");
  expect(startPlan).not.toHaveBeenCalled();
});

it("rejects a plan if the named remote changed behind the open form", async () => {
  const { menu, planRemote, confirm, startPlan } = await client([], [origin]);
  const rename = menu("origin")("Rename remote");
  await act(async () => rename.click());
  remoteField("New remote name", "work");
  planRemote.mockResolvedValueOnce({ ok: true, value: {
    kind: "remote", action: { kind: "rename", name: "origin", newName: "work" },
    scope: "scope", version: "status", oldUrl: "https://example.test/other", oldPush: null,
    token: "wrong", refs: [], branches: [],
  } });
  await checkRemote();
  expect(host.textContent).toContain("out of date");
  expect(confirm()).toBeNull();
  expect(startPlan).not.toHaveBeenCalled();
});

const linked: GitWorktree = {
  id: "linked", path: "/other/team", head: "d".repeat(40), branch: "topic",
  main: false, bare: false, prunable: false, locked: false,
};

it.each(["restore", "leave"] as const)("holds directory names through a changed snapshot and respects focus (%s)", async mode => {
  const main = { ...linked, path: "/root", main: true, id: "main", branch: "main" };
  const { git, worktrees, discover, changed } = await client([], [], [main, linked]);
  const row = item("team");
  const rootRow = item("Project");
  const panel = present(host.querySelector(".kdg-panel"), "Git panel");
  function held() {
    expect(panel.hasAttribute("inert")).toBe(true);
    expect(panel.hasAttribute("data-opening")).toBe(false);
    expect(panel.hasAttribute("data-enter")).toBe(false);
    expect(item("Project")).toBe(rootRow);
    expect(rootRow.querySelector(".kdg-nav-detail")?.textContent).toBe("Main · main");
    expect(item("team")).toBe(row);
    expect(row.querySelector(".kdg-nav-detail")?.textContent).toBe("topic");
  }
  const next = { ...snapshot([]), scope: "renewed", version: "after" };
  let grant!: () => void;
  let read!: () => void;
  let list!: () => void;
  discover.mockImplementationOnce(() => new Promise(resolve => {
    grant = () => resolve({ ok: true, value: {
      scope: next.scope, checkoutId: "checkout", head: next.head, linked: false, extent: "checkout",
    } });
  }));
  vi.mocked(git.snapshot).mockResolvedValueOnce({ ok: false, error: "changed" })
    .mockImplementationOnce(() => new Promise(resolve => { read = () => resolve({ ok: true, value: next }); }));
  worktrees.mockImplementation(scope => new Promise(resolve => {
    if (scope === next.scope) list = () => resolve({ ok: true, value: [main, { ...linked, id: "updated", branch: "new" }] });
  }));
  git.graph = () => new Promise(() => {});
  row.focus();
  await act(async () => changed());
  held();
  row.blur(); // happy-dom does not blur descendants of an inert element.
  await doubleClick("team");
  expect(host.querySelector(".kdg-form-sheet")).toBeNull();
  await act(async () => grant());
  held();
  await act(async () => read());
  held();
  if (mode === "leave") {
    const other = host.appendChild(document.createElement("button"));
    other.focus();
    other.blur();
  }
  await act(async () => list());
  expect(panel.hasAttribute("inert")).toBe(false);
  expect(panel.hasAttribute("data-enter")).toBe(false);
  expect(item("team")).toBe(row);
  expect(row.querySelector(".kdg-nav-detail")?.textContent).toBe("new");
  expect(document.activeElement).toBe(mode === "restore" ? row : document.body);
  expect(git.close).toHaveBeenCalledExactlyOnceWith("scope");
});

it("keeps a focused working directory across new tips but opens only its latest registration", async () => {
  const { worktrees, changed, openWorktree } = await client([], [], [{ ...linked, registration: "registered" }]);
  const row = item("team");
  const detail = present(row.querySelector(".kdg-nav-detail"), "branch name");
  act(() => row.click());
  const next = { ...linked, head: "e".repeat(40), id: "after-commit", registration: "registered" };
  worktrees.mockResolvedValueOnce({ ok: true, value: [next] });
  await act(async () => changed());
  expect(item("team")).toBe(row);
  expect(document.activeElement).toBe(row);
  expect(row.getAttribute("aria-pressed")).toBe("true");
  expect(row.querySelector(".kdg-nav-detail")).toBe(detail);
  expect(detail.textContent).toBe("topic");
  await doubleClick("team");
  expect(worktreeButton("Open in Git").disabled).toBe(false);
  worktrees.mockResolvedValueOnce({ ok: true, value: [{ ...next, id: "latest" }] });
  await act(async () => changed());
  expect(worktreeButton("Open in Git").dataset.gitOpen).toBe("latest");
  worktrees.mockResolvedValueOnce({ ok: true, value: [{ ...next, branch: null, id: "detached", registration: "replacement" }] });
  await act(async () => changed());
  expect(item("team")).toBe(row);
  expect(detail.textContent).toBe("Detached · eeeeeeeee");
  expect(worktreeButton("Open in Git").disabled).toBe(true);
  act(() => worktreeButton("Cancel").click());
  await doubleClick("team");
  const open = present(host.querySelector<HTMLButtonElement>('[data-git-open="detached"]'), "open worktree");
  const click = new MouseEvent("click", { bubbles: true });
  await act(async () => { open.dispatchEvent(click); });
  expect(openWorktree).toHaveBeenCalledExactlyOnceWith("scope", "detached", click, expect.any(AbortSignal));
});

it("joins directories by exact path and opens a separate worktree only through its native button", async () => {
  const { worktrees, openWorktree, discover } = await client([], [], [
    { ...linked, id: "main", path: "/root", main: true },
    { ...linked, id: "assigned", path: "/team" }, linked,
  ]);
  expect(worktrees).toHaveBeenCalledExactlyOnceWith("scope");
  expect(host.querySelectorAll(".kdg-nav-item")).toHaveLength(3);
  expect(item("team").textContent).not.toContain("Worktree");
  expect(item("team").querySelector(".kdg-nav-detail")?.textContent).toBe("topic");
  act(() => item("team").click());
  expect(host.querySelector("[data-git-open]")).toBeNull();
  key(item("team"), "Enter");
  expect(openWorktree).not.toHaveBeenCalled();
  expect(discover).toHaveBeenCalledOnce();
  const open = present(host.querySelector<HTMLButtonElement>('[data-git-open="linked"]'), "open worktree");
  const click = new MouseEvent("click", { bubbles: true });
  await act(async () => { open.dispatchEvent(click); open.click(); });
  expect(openWorktree).toHaveBeenCalledExactlyOnceWith("scope", "linked", click, expect.any(AbortSignal));
  await act(async () => { item("First").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  expect(discover.mock.calls[1][1]).toBe("one");
});

it("keeps the checkout operations held during worktree discovery and reports refusal", async () => {
  const { openWorktree } = await client([], [], [linked]);
  let finish!: (value: GitResult<void>) => void;
  openWorktree.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  key(item("team"), "Enter");
  act(() => worktreeButton("Open in Git").click());
  expect(host.querySelector(".kdg-panel")?.hasAttribute("inert")).toBe(true);
  await act(async () => finish({ ok: false, error: "stale" }));
  expect(host.textContent).toContain("Couldn’t open worktree.");
  expect(openWorktree).toHaveBeenCalledOnce();
});

it("keeps unavailable worktrees distinct without opening or selecting a fallback workspace", async () => {
  const { openWorktree, discover } = await client([], [], [{ ...linked, prunable: true }]);
  key(item("team"), "Enter");
  expect(host.querySelector("[data-git-open]")).toBeNull();
  expect(openWorktree).not.toHaveBeenCalled();
  expect(discover).toHaveBeenCalledOnce();
});

function worktreeButton(label: string) {
  return present([...host.querySelectorAll<HTMLButtonElement>(".kdg-worktree-form button")]
    .find(button => button.textContent === label), label);
}

function worktreeField(label: string, value: string) {
  const input = present([...host.querySelectorAll(".kdg-worktree-form label")]
    .find(el => el.textContent?.startsWith(label))?.querySelector("input"), label);
  const set = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
  act(() => {
    set.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

it("switches from a branch form to a worktree and binds a single child to the reviewed commit", async () => {
  const { add, pickWorktreeParent, planWorktree, confirm, startPlan, worktrees } = await client();
  act(() => add().click());
  act(() => present(host.querySelector<HTMLButtonElement>('[data-create="worktree"]'), "create worktree").click());
  expect(host.querySelectorAll(".kdg-form-sheet")).toHaveLength(1);
  const choose = present(host.querySelector<HTMLButtonElement>("[data-git-parent]"), "choose parent");
  const click = new MouseEvent("click", { bubbles: true });
  await act(async () => { choose.dispatchEvent(click); });
  expect(pickWorktreeParent).toHaveBeenCalledExactlyOnceWith("scope", click);
  worktreeField("New branch", "review");
  for (const name of ["..", ".", "a/b", "/absolute"]) {
    worktreeField("Directory name", name);
    expect(worktreeButton("Review").disabled).toBe(true);
  }
  worktreeField("Directory name", "copy");
  await act(async () => worktreeButton("Review").click());
  expect(planWorktree).toHaveBeenCalledWith("scope", "status", {
    kind: "create", path: "/parent/copy", commit: "c".repeat(40), branch: "review", newBranch: true,
  });
  expect(confirm()).not.toBeNull();
  act(() => worktreeButton("Detached").click());
  expect(confirm()).toBeNull();
  await act(async () => worktreeButton("Review").click());
  expect(planWorktree).toHaveBeenLastCalledWith("scope", "status",
    { kind: "detach", path: "/parent/copy", commit: "c".repeat(40) });
  const button = present(confirm(), "detached plan");
  const publish = new MouseEvent("click", { bubbles: true });
  startPlan.mockResolvedValueOnce({ ok: true, value: "partial" });
  await act(async () => { button.dispatchEvent(publish); button.click(); });
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "worktree-plan", publish);
  expect(host.textContent).toContain("Partially applied");
  expect(worktrees).toHaveBeenCalledTimes(2);
});

it("offers only free local branches from the worktree header and reviews the selected tip", async () => {
  const commit = "b".repeat(40);
  const { planWorktree, confirm, worktrees, changed } = await client([
    ref("refs/heads/topic"), ref("refs/heads/taken"), ref("refs/remotes/origin/free"),
    { ...ref("refs/heads/free/with-a-long-name-for-the-narrow-worktree-form"), oid: commit, commit },
    { ...ref("refs/heads/other"), oid: commit, commit },
  ], [], [{ ...linked, branch: "taken", locked: true }]);
  act(() => present(host.querySelector<HTMLButtonElement>('[data-create="worktree"]'), "create worktree").click());
  act(() => worktreeButton("Existing").click());
  await act(async () => worktreeButton("Choose parent").click());
  worktreeField("Directory name", "copy");
  expect(worktreeButton("Review").disabled).toBe(true);
  const dropdown = present(pickerNamed("Existing branch", host), "existing branch dropdown");
  expect(pickerName(dropdown)).toBe("Existing branch: Choose a free local branch");
  act(() => dropdown.click());
  expect([...document.querySelectorAll('[role="option"]')].map(option => option.textContent)).toEqual([
    "Choose a free local branch", "free/with-a-long-name-for-the-narrow-worktree-form", "other",
  ]);
  key(present(document.activeElement, "initial branch option"), "ArrowDown");
  expect(document.activeElement?.textContent).toBe("free/with-a-long-name-for-the-narrow-worktree-form");
  const keyboardSelected = document.activeElement;
  act(() => present(
    keyboardSelected instanceof HTMLElement ? keyboardSelected : null,
    "keyboard-selected branch",
  ).click());
  expect(host.querySelector(".kdg-worktree-form code")?.textContent).toBe(commit);
  await act(async () => worktreeButton("Review").click());
  expect(planWorktree).toHaveBeenCalledExactlyOnceWith("scope", "status",
    { kind: "create", branch: "free/with-a-long-name-for-the-narrow-worktree-form", newBranch: false, commit, path: "/parent/copy" });
  expect(confirm()).not.toBeNull();
  act(() => dropdown.click());
  key(present(document.activeElement, "selected branch option"), "ArrowDown");
  expect(document.activeElement?.textContent).toBe("other");
  const replacement = document.activeElement;
  act(() => present(
    replacement instanceof HTMLElement ? replacement : null,
    "replacement branch",
  ).click());
  expect(confirm()).toBeNull();
  await act(async () => worktreeButton("Review").click());
  expect(planWorktree).toHaveBeenLastCalledWith("scope", "status",
    { kind: "create", branch: "other", newBranch: false, commit, path: "/parent/copy" });
  worktrees.mockResolvedValueOnce({ ok: true, value: [
    { ...linked, branch: "taken" },
    { ...linked, id: "another", path: "/another", branch: "free/with-a-long-name-for-the-narrow-worktree-form" },
    { ...linked, id: "third", path: "/third", branch: "other" },
  ] });
  await act(async () => changed());
  expect(confirm()).toBeNull();
  expect(host.textContent).toContain("No free local branches");
});

it("reviews a local branch without creating it and shows the occupied branch refusal", async () => {
  const { menu, planWorktree, confirm } = await client([ref("refs/heads/topic/nested")]);
  const create = menu("topic/nested")("Create worktree");
  act(() => create.click());
  act(() => worktreeButton("Existing").click());
  await act(async () => worktreeButton("Choose parent").click());
  worktreeField("Directory name", "review");
  planWorktree.mockResolvedValueOnce({ ok: false, error: "branchOccupied" });
  await act(async () => worktreeButton("Review").click());
  expect(planWorktree).toHaveBeenCalledWith("scope", "status", {
    kind: "create", branch: "topic/nested", newBranch: false, commit: "c".repeat(40), path: "/parent/review",
  });
  expect(host.textContent).toContain("checked out in another working directory");
  expect(confirm()).toBeNull();
});

it("refreshes worktree locks after an external change even when the snapshot version stays put", async () => {
  const { worktrees, changed, menu } = await client([], [], [linked]);
  expect(menu("team")("Move worktree").getAttribute("aria-disabled")).not.toBe("true");
  worktrees.mockResolvedValueOnce({ ok: true, value: [{ ...linked, id: "locked", locked: true }] });
  await act(async () => changed());
  expect(worktrees).toHaveBeenCalledTimes(2);
  expect(document.querySelector('[role="menuitem"]')).toBeNull();
  expect(item("team").querySelector(".kdg-nav-detail")?.textContent).toBe("Locked · topic");
  const locked = menu("team");
  expect(locked("Move worktree").getAttribute("aria-disabled")).toBe("true");
  expect(locked("Unlock worktree")).toBeTruthy();
});

it("disables removal of main, assigned and locked worktrees and checks both lock transitions", async () => {
  const { planWorktree, menu, startPlan, confirm } = await client([], [], [
    { ...linked, id: "main", path: "/root", main: true },
    { ...linked, id: "assigned", path: "/team" },
    { ...linked, id: "locked", path: "/locked", locked: true }, linked,
  ]);
  const main = menu("Project");
  expect(main("Move worktree").getAttribute("aria-disabled")).toBe("true");
  expect(main("Remove worktree").getAttribute("aria-disabled")).toBe("true");
  key(main("Move worktree"), "Escape");
  const assigned = menu("First")("Remove worktree");
  expect(assigned.getAttribute("aria-disabled")).toBe("true");
  key(assigned, "Escape");
  const locked = menu("locked");
  expect(locked("Remove worktree").getAttribute("aria-disabled")).toBe("true");
  expect(locked("Move worktree").getAttribute("aria-disabled")).toBe("true");
  await act(async () => locked("Unlock worktree").click());
  expect(planWorktree).toHaveBeenCalledWith("scope", "status", { kind: "unlock", id: "locked" });
  const lock = menu("team")("Lock worktree");
  await act(async () => lock.click());
  expect(planWorktree).toHaveBeenLastCalledWith("scope", "status", { kind: "lock", id: "linked" });
  expect(startPlan).not.toHaveBeenCalled();
  expect(present(confirm(), "lock").textContent).toBe("Lock worktree");
});

it("reviews removal from the menu, warns about private reflog loss and confirms only once", async () => {
  const { menu, startPlan, planWorktree } = await client([], [], [linked]);
  const command = menu("team")("Remove worktree");
  await act(async () => command.click());
  expect(planWorktree).toHaveBeenCalledExactlyOnceWith("scope", "status", { kind: "remove", id: "linked" });
  expect(host.textContent).toContain("/other/team");
  expect(host.textContent).toContain("All branches will be kept");
  expect(host.textContent).toContain("HEAD reflog");
  expect(host.textContent).toContain("detached commits");
  expect(startPlan).not.toHaveBeenCalled();
  const remove = worktreeButton("Remove worktree");
  await act(async () => { remove.click(); remove.click(); });
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "worktree-plan", expect.any(MouseEvent));
});

it("rejects a changed move source, and explains a dirty worktree without starting a write", async () => {
  const { menu, planWorktree, confirm, startPlan } = await client([], [], [linked]);
  const move = menu("team")("Move worktree");
  act(() => move.click());
  await act(async () => worktreeButton("Choose parent").click());
  planWorktree.mockResolvedValueOnce({ ok: true, value: {
    scope: "scope", version: "status", kind: "worktree", token: "stale", path: "/changed", head: "d".repeat(40),
    branch: linked.branch, action: { kind: "move", id: linked.id, path: "/parent/team" },
  } });
  await act(async () => worktreeButton("Review").click());
  expect(planWorktree).toHaveBeenCalledWith("scope", "status", { kind: "move", id: linked.id, path: "/parent/team" });
  expect(confirm()).toBeNull();
  worktreeField("Directory name", "copy");
  planWorktree.mockResolvedValueOnce({ ok: false, error: "operationDirty" });
  await act(async () => worktreeButton("Review").click());
  expect(host.textContent).toContain("Local edits");
  expect(startPlan).not.toHaveBeenCalled();
});

function setupButton(label: string) {
  return present([...host.querySelectorAll<HTMLButtonElement>(".kdg-setup button")]
    .find(button => button.textContent === label), label);
}

function assignedFolders() {
  act(() => present(pickerNamed("Assigned folder", host), "assigned folders").click());
  return [...document.querySelectorAll<HTMLElement>('[role="listbox"][aria-label="Assigned folder"] [role="option"]')];
}

it("opens only an assigned root and never initializes the previous folder", async () => {
  const setup = { cwd: "/root", run: vi.fn(), close: vi.fn() };
  const { discover } = await client([], [], [], undefined, setup);
  expect(host.querySelector(".kdg-setup bdi")?.textContent).toBe("/root");
  const folders = assignedFolders();
  expect(folders.map(option => option.textContent)).toEqual(["Project", "First"]);
  act(() => folders[1].click());
  expect(host.querySelector(".kdg-setup bdi")?.textContent).toBe("/team");
  expect(host.querySelector(".kdg-setup")?.textContent).not.toContain("Init");
  await act(async () => setupButton("Open").click());
  expect(discover).toHaveBeenLastCalledWith({ id: "ws", instance: "one" }, "one", expect.anything());
  expect(setup.close).toHaveBeenCalledOnce();
  expect(setup.run).not.toHaveBeenCalled();
});

it.each([
  { ok: true, value: "partial", warning: "Inspect the folder" },
  { ok: true, value: "unknown", warning: "Inspect the folder" },
  { ok: false, error: "cloneEntryLimit", warning: "100,000 files and folders" },
  { ok: false, error: "clonePathLimit", warning: "relative paths total more than 8 MiB" },
  { ok: false, error: "cloneListingLimit", warning: "including metadata, exceeds 8 MiB" },
] as const)("keeps the clone URL and warning across window focus (case %#)", async reply => {
  const run = vi.fn<GitSetupAccess["run"]>().mockResolvedValue(reply);
  const { discover } = await client([], [], [], undefined, { cwd: "/root", run, close: vi.fn() });
  act(() => setupButton("Clone").click());
  const input = present(host.querySelector<HTMLInputElement>(".kdg-setup input"), "source");
  const url = "https://example.invalid/team/project";
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, url);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  const focus = () => act(async () => { window.dispatchEvent(new Event("focus")); });
  await focus();
  expect(host.querySelector<HTMLInputElement>(".kdg-setup input")?.value).toBe(url);
  await act(async () => setupButton("Clone here").click());
  await focus();
  expect(host.querySelector(".kdg-setup [role=status]")?.textContent).toContain(reply.warning);
  expect(discover).toHaveBeenCalledOnce();
  await act(async () => setupButton("Open").click());
  expect(discover).toHaveBeenCalledTimes(2);
  expect(run).toHaveBeenCalledOnce();
});

it("waits for the clone result after cancel and does not repeat a partial install", async () => {
  let finish!: (value: Awaited<ReturnType<GitSetupAccess["run"]>>) => void;
  const run = vi.fn<GitSetupAccess["run"]>().mockImplementation(() => new Promise(resolve => { finish = resolve; }));
  const { discover } = await client([], [], [], undefined, { cwd: "/root", run, close: vi.fn() });
  act(() => setupButton("Clone").click());
  const input = present(host.querySelector<HTMLInputElement>(".kdg-setup input"), "source");
  expect(setupButton("Clone here").disabled).toBe(true);
  const url = "https://example.invalid/team/project";
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, url);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  const choices = assignedFolders();
  act(() => present(choices.find(folder => folder.textContent === "Project"), "Project").click());
  act(() => setupButton("Clone here").click());
  expect(run.mock.calls[0][0]).toEqual({ kind: "clone", url });
  act(() => setupButton("Cancel").click());
  expect(run.mock.calls[0][2].aborted).toBe(true);
  expect(pickerNamed("Assigned folder", host)?.disabled).toBe(true);
  expect(setupButton("Open").disabled).toBe(true);
  await act(async () => finish({ ok: true, value: "partial" }));
  expect(host.querySelector(".kdg-setup")?.textContent).toContain("Inspect the folder");
  const folders = assignedFolders();
  act(() => present(folders.find(folder => folder.textContent === "First"), "First").click());
  expect(host.querySelector(".kdg-setup > bdi")?.textContent).toBe("/team");
  expect(host.querySelector(".kdg-setup [role=status] bdi")?.textContent).toBe("/root");
  expect(host.querySelector("[data-git-setup]")).toBeNull();
  expect(discover).toHaveBeenCalledOnce();
  expect(run).toHaveBeenCalledOnce();
});

it.each(["busy", "branchReserved"] as const)("identifies a %s refusal before installation", async error => {
  const run = vi.fn<GitSetupAccess["run"]>().mockResolvedValue({ ok: false, error });
  await client([], [], [], undefined, { cwd: "/root", run, close: vi.fn() });
  act(() => setupButton("Init").click());
  await act(async () => setupButton("Initialize here").click());
  const status = host.querySelector(".kdg-setup [role=status]");
  expect(status?.textContent).toContain("No files were installed");
  expect(status?.textContent).toContain(error === "busy" ? "busy" : "reserved");
  expect(status?.querySelector("bdi")?.textContent).toBe("/root");
  expect(host.querySelector("[data-git-setup]")).toBeNull();
});

it("reopens the selected root after a confirmed init", async () => {
  const run = vi.fn<GitSetupAccess["run"]>().mockResolvedValue({ ok: true, value: "completed" });
  const { discover } = await client([], [], [], undefined, { cwd: "/root", run, close: vi.fn() });
  act(() => setupButton("Init").click());
  expect(run).not.toHaveBeenCalled();
  await act(async () => setupButton("Initialize here").click());
  expect(run.mock.calls[0][0]).toEqual({ kind: "init" });
  expect(discover).toHaveBeenCalledTimes(2);
  expect(host.querySelector(".kdg-setup")).toBeNull();
});

it("withholds setup if the displayed path differs from the accepted directory", async () => {
  const setup = { cwd: "/different", run: vi.fn(), close: vi.fn() };
  await client([], [], [], undefined, setup);
  expect(host.querySelector(".kdg-setup")).toBeNull();
  expect(setup.close).toHaveBeenCalledOnce();
  expect(setup.run).not.toHaveBeenCalled();
});

async function commitAction(label: string, parents: string[]) {
  const restoreGraph = pinListViewport("kdg-commits", 204, 640, 34);
  try {
    const actions = await client([], [], [], undefined, undefined, parents);
    const toggle = present(host.querySelector<HTMLButtonElement>('[aria-label="Git navigation"]'), "navigation");
    await act(async () => toggle.click());
    const plan = vi.mocked(actions.git.planIntegration);
    plan.mockImplementation(async (scope, version, kind, target, reference, _rewrite, mainline) => ({
      ok: true, value: { scope, version, kind, target, reference, mainline, branch: "topic", head: "c".repeat(40),
        relation: "single", token: "approved-" + kind, published: false, commits: [{ oid: target, subject: "Selected change" }] },
    }));
    const open = async () => {
      const row = present(host.querySelector(".kdg-commit"), "commit");
      act(() => { row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })); });
      const action = present([...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')]
        .find(b => b.textContent?.startsWith(label)), label);
      await act(async () => action.click());
    };
    return { ...actions, openCommit: open, plan };
  } finally { restoreGraph(); }
}

it("previews the selected commit and requires fresh consent after switching away from Hard", async () => {
  const { openCommit, confirm, git, startPlan } = await commitAction("Reset to this commit", []);
  const before = "c".repeat(40);
  const after = "d".repeat(40);
  const index = { mode: 0o100644, oid: "a".repeat(40) };
  const working = { mode: 0o100644, oid: "b".repeat(40) };
  vi.mocked(git.planReset).mockImplementation(async (scope, version, action) => {
    if (action.kind !== "reset") throw new Error("expected reset");
    const { mode } = action;
    return { ok: true, value: {
      kind: "reset", operation: "reset", scope, version, mode, before, after, branch: "topic", token: mode, changes: true,
      files: [{ path: "local", head: null, index, working, nextHead: null,
        nextIndex: mode === "soft" ? index : null, nextWorking: mode === "hard" ? null : working }],
    } };
  });
  await openCommit();
  expect(git.planReset).toHaveBeenCalledExactlyOnceWith("scope", "status", { kind: "reset", oid: after, mode: "soft" });
  const button = (label: string) => present([...host.querySelectorAll(".kdg-plan-form button")]
    .find((el): el is HTMLButtonElement => el instanceof HTMLButtonElement && el.textContent === label), label);
  const agree = () => present(host.querySelector<HTMLInputElement>('.kdg-plan-form input[type="checkbox"]'), "loss");
  await act(async () => button("Hard").click());
  expect(present(confirm(), "hard").disabled).toBe(true);
  expect(host.querySelector(".kdg-plan-form")?.textContent).toContain("bbbbbbbbb → absent");
  act(() => agree().click());
  await act(async () => button("Mixed").click());
  expect(host.querySelector(".kdg-plan-form")?.textContent).toContain("bbbbbbbbb · kept");
  await act(async () => button("Hard").click());
  expect(agree().checked).toBe(false);
  expect(startPlan).not.toHaveBeenCalled();
  act(() => agree().click());
  await act(async () => present(confirm(), "hard").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "hard", expect.any(MouseEvent));
});

it("reviews only selected working files and keeps a partially staged path out of index writes", async () => {
  const { git, confirm, startPlan } = await client();
  const stage = { mode: 0o100644, oid: "c".repeat(40) };
  const tracked = { kind: "tracked", sub: "N...", head: stage, index: stage, worktreeMode: stage.mode, movement: null } as const;
  const path = { bytes: [255] };
  const state = snapshot([]);
  state.changes = [
    { path: "staged", staged: "M", unstaged: ".", detail: tracked },
    { path: "both", staged: "M", unstaged: "M", detail: tracked },
    { path: "keep", staged: "?", unstaged: "?", detail: { kind: "untracked" } },
    { path, staged: "?", unstaged: "?", detail: { kind: "untracked" } },
  ];
  vi.mocked(git.commitRequirements).mockResolvedValue({ ok: true, value: { hooks: false, signing: false } });
  vi.mocked(git.snapshot).mockResolvedValueOnce({ ok: true, value: state });
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  const before = { mode: 0o644, bytes: 42, digest: "a".repeat(64) };
  const after = { ...before, bytes: 24, digest: "b".repeat(64) };
  vi.mocked(git.planDiscard).mockResolvedValue({ ok: true, value: {
    kind: "discard", operation: "discard", scope: state.scope, version: state.version, token: "discard",
    files: [{ path: "both", before, after }, { path, before, after: null }],
  } });
  await act(async () => fetchButton("Discard…").click());
  const choices = host.querySelectorAll<HTMLInputElement>(".kdg-stash-list input");
  expect(choices).toHaveLength(3);
  act(() => choices[0].click());
  act(() => choices[2].click());
  await act(async () => fetchButton("Review selected (2)").click());
  expect(git.planDiscard).toHaveBeenCalledExactlyOnceWith("scope", "status", { kind: "discard", paths: ["both", path] });
  const losses = host.querySelector(".kdg-stash-list")?.textContent;
  expect(losses).toContain("Replace both");
  expect(losses).toContain("Delete \\xff");
  expect(losses).not.toContain("keep");
  expect(present(confirm(), "discard").disabled).toBe(true);
  expect(startPlan).not.toHaveBeenCalled();
  act(() => present(host.querySelector<HTMLInputElement>(".kdg-plan-form input"), "consent").click());
  await act(async () => present(confirm(), "discard").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "discard", expect.any(MouseEvent));
  expect(git.changeIndex).not.toHaveBeenCalled();
});

it("toggles recovery with the same button through pointer, focus and a late response", async () => {
  const { git, startPlan } = await client();
  let finish!: (value: Awaited<ReturnType<GitOperations["discardPoints"]>>) => void;
  const points = vi.mocked(git.discardPoints);
  points.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
    .mockResolvedValue({ ok: true, value: [{ id: "latest", timestamp: 200, count: 1 }] });
  const button = fetchButton("Restore discarded changes…");
  expect(button.getAttribute("aria-expanded")).toBe("false");
  await act(async () => button.click());
  expect(button.getAttribute("aria-expanded")).toBe("true");
  act(() => { button.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })); });
  act(() => button.focus());
  await act(async () => button.click());
  expect(button.getAttribute("aria-expanded")).toBe("false");
  expect(document.activeElement).toBe(button);
  expect(host.querySelector(".kdg-form-sheet")).toBeNull();
  expect(points).toHaveBeenCalledTimes(1);
  await act(async () => button.click());
  await act(async () => finish({ ok: true, value: [] }));
  expect(host.querySelector(".kdg-stash-entry")).not.toBeNull();
  act(() => button.focus());
  await act(async () => button.click());
  expect(button.getAttribute("aria-expanded")).toBe("false");
  expect(points).toHaveBeenCalledTimes(2);
  expect(git.planDiscard).not.toHaveBeenCalled();
  expect(startPlan).not.toHaveBeenCalled();
});

it("restores a saved discard on a clean checkout after explicit consent", async () => {
  const { git, confirm, startPlan } = await client();
  const point = { id: "saved", timestamp: 100, count: 1 };
  vi.mocked(git.discardPoints).mockResolvedValue({ ok: true, value: [point] });
  vi.mocked(git.planDiscard).mockResolvedValue({ ok: true, value: {
    kind: "discard", operation: "restoreDiscard", scope: "scope", version: "status", token: "restore",
    files: [{ path: "new", before: null, after: { mode: 0o600, bytes: 300, digest: "c".repeat(64) } }],
  } });
  await act(async () => fetchButton("Restore discarded changes…").click());
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-stash-entry"), "point").click());
  expect(git.planDiscard).toHaveBeenCalledExactlyOnceWith("scope", "status", { kind: "restore", id: point.id });
  expect(host.querySelector(".kdg-stash-list")?.textContent).toContain("Create new");
  expect(present(confirm(), "restore").disabled).toBe(true);
  act(() => present(host.querySelector<HTMLInputElement>(".kdg-plan-form input"), "consent").click());
  await act(async () => present(confirm(), "restore").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "restore", expect.any(MouseEvent));
});

it("keeps export available under an index lock when the native picker returns focus", async () => {
  const { panel, view, discover, git, confirm, startPlan } = await client();
  discover.mockResolvedValue({ ok: true, value: {
    scope: "scope", head: snapshot([]).head, linked: false, extent: "checkout", indexLocked: true,
  } });
  await act(async () => view.update({ ...panel, workspace: { ...workspace, instance: "next" } }));
  const point = { id: "saved", timestamp: 100, count: 1 };
  vi.mocked(git.discardPoints).mockResolvedValue({ ok: true, value: [point] });
  await act(async () => fetchButton("Restore discarded changes…").click());
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-stash-entry"), "point").click());
  expect(git.planDiscard).not.toHaveBeenCalled();
  expect(confirm()).toBeNull();
  const button = fetchButton("Export copies…");
  expect(button.dataset.gitRecovery).toBe("discard/saved");
  discover.mockClear();
  vi.mocked(git.exportRecovery).mockImplementation(async () => {
    window.dispatchEvent(new Event("focus"));
    return { ok: true, value: "KeepDeck-files" };
  });
  await act(async () => button.click());
  expect(discover).not.toHaveBeenCalled();
  expect(git.exportRecovery).toHaveBeenCalledExactlyOnceWith("scope", "status", "discard", point.id, expect.any(MouseEvent));
  expect(host.textContent).toContain("KeepDeck-files");
  expect(host.textContent).toContain("manifest.tsv");
  expect(startPlan).not.toHaveBeenCalled();
});

it.each([true, false])("limits an export receipt to its own checkout when it settles before the switch (%s)", async early => {
  const { panel, view, git } = await client();
  const point = { id: "saved", timestamp: 100, count: 1 };
  vi.mocked(git.discardPoints).mockResolvedValue({ ok: true, value: [point] });
  vi.mocked(git.planDiscard).mockResolvedValue({ ok: false, error: "stale" });
  let finish!: () => void;
  vi.mocked(git.exportRecovery).mockImplementationOnce(() => new Promise(resolve => {
    finish = () => resolve({ ok: true, value: "private-copy" });
  }));
  await act(async () => fetchButton("Restore discarded changes…").click());
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-stash-entry"), "point").click());
  await act(async () => fetchButton("Export copies…").click());
  if (early) {
    await act(async () => finish());
    expect(host.textContent).toContain("private-copy");
  }
  await act(async () => view.update({ ...panel, workspace: { ...workspace, instance: "next" } }));
  expect(host.textContent).not.toContain("Exporting copies");
  expect(fetchButton("Restore discarded changes…").disabled).toBe(false);
  if (!early) await act(async () => finish());
  expect(host.textContent).not.toContain("private-copy");
});

it("checks a saved point against the current checkout before offering to restore it", async () => {
  const { openCommit, confirm, git, startPlan } = await commitAction("Restore a reset point", []);
  const point = { id: "12345678-0000-4000-8000-000000000001", mode: "hard" as const, before: "a".repeat(40), after: "c".repeat(40),
    timestamp: 100, branch: "topic" };
  const other = { ...point, id: "12345678-0000-4000-8000-000000000002" };
  vi.mocked(git.resetPoints).mockResolvedValue({ ok: true, value: [other, point] });
  vi.mocked(git.planReset).mockResolvedValue({ ok: false, error: "stale" });
  await openCommit();
  expect(git.planReset).not.toHaveBeenCalled();
  const entries = host.querySelectorAll<HTMLButtonElement>(".kdg-stash-entry");
  expect(entries).toHaveLength(2);
  expect(entries[0]?.textContent).toContain(other.id);
  expect(entries[1]?.textContent).toContain(point.id);
  await act(async () => present(entries[1], "point").click());
  expect(host.querySelector(".kdg-plan-form")?.textContent).toContain(point.id);
  expect(git.planReset).toHaveBeenCalledExactlyOnceWith("scope", "status", { kind: "restore", id: point.id });
  vi.mocked(git.exportRecovery).mockResolvedValue({ ok: true, value: null });
  const exportButton = fetchButton("Export copies…");
  expect(exportButton.dataset.gitRecovery).toBe("reset/" + point.id);
  await act(async () => exportButton.click());
  expect(git.exportRecovery).toHaveBeenCalledExactlyOnceWith("scope", "status", "reset", point.id, expect.any(MouseEvent));
  expect(host.textContent).toContain("Export cancelled.");
  expect(host.querySelector('.kdg-plan-form [role="alert"]')).not.toBeNull();
  await act(async () => fetchButton("All reset points").click());
  await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-stash-entry"), "other point").click());
  expect(host.textContent).not.toContain("Export cancelled.");
  expect(confirm()).toBeNull();
  expect(startPlan).not.toHaveBeenCalled();
});

function mainlineParents() {
  act(() => present(pickerNamed("Mainline parent", host), "mainline").click());
  return [...document.querySelectorAll<HTMLElement>('[role="listbox"][aria-label="Mainline parent"] [role="option"]')];
}

it.each(["Cherry-pick", "Revert"])("selects the exact merge parent before previewing %s", async label => {
  const parent = "b".repeat(40);
  const { openCommit, confirm, plan, startPlan } = await commitAction(label, ["a".repeat(40), parent]);
  await openCommit();
  expect(plan).not.toHaveBeenCalled();
  expect(confirm()).toBeNull();
  const parents = mainlineParents();
  expect(parents.map(option => option.textContent)).toEqual(["Choose a parent", "1 · aaaaaaaaaaaa", "2 · bbbbbbbbbbbb"]);
  await act(async () => parents[2].click());
  const kind = label === "Revert" ? "revert" : "cherryPick";
  expect(plan).toHaveBeenCalledExactlyOnceWith("scope", "status", kind, "d".repeat(40), null, undefined, parent);
  expect(host.querySelector(".kdg-integration")?.textContent).toContain("topic cccccccccc");
  expect(host.querySelector(".kdg-integration")?.textContent).toContain("Selected base " + parent);
  await act(async () => present(confirm(), "confirmation").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "approved-" + kind, expect.any(MouseEvent));
});

it("hides the copy action when worktree creation is unavailable for a dirty merge cherry-pick", () => {
  const start = vi.fn();
  act(() => root.render(<IntegrationPreview busy close={vi.fn()} start={start} edit={vi.fn()} replan={vi.fn()}
    preview={{ pending: false, result: { ok: false, error: "operationDirty" },
      target: { kind: "cherryPick", oid: "d".repeat(40), reference: null,
        parents: ["a".repeat(40), "b".repeat(40)], mainline: "b".repeat(40) } }} />));
  expect(host.querySelector('[role="alert"]')?.textContent).toContain("Local edits");
  expect(host.textContent).not.toContain("Create separate worktree");
  expect(pickerNamed("Mainline parent", host)?.disabled).toBe(true);
  expect(host.textContent).not.toContain("Preview only");
  expect(host.querySelector("[data-git-plan]")).toBeNull();
  expect(start).not.toHaveBeenCalled();
});

it.each(["operationDirty", "operationUnsupported"] as const)("offers a copy for a merge cherry-pick only when local edits block it (%s)", async error => {
  const parent = "b".repeat(40);
  const { openCommit, confirm, plan, startPlan } = await commitAction("Cherry-pick", ["a".repeat(40), parent]);
  plan.mockResolvedValueOnce({ ok: false, error });
  await openCommit();
  const parents = mainlineParents();
  await act(async () => parents[2].click());
  expect(confirm()).toBeNull();
  expect(host.textContent).not.toContain("Preview only");
  expect(host.textContent?.includes("Create separate worktree")).toBe(error === "operationDirty");
  expect(startPlan).not.toHaveBeenCalled();
});

it("offers a new worktree from the current HEAD on dirty cherry-pick without starting the pick", async () => {
  const { openCommit, plan, confirm, startPlan } = await commitAction("Cherry-pick", ["a".repeat(40)]);
  plan.mockResolvedValueOnce({ ok: false, error: "operationDirty" });
  await openCommit();
  expect(confirm()).toBeNull();
  await act(async () => fetchButton("Create separate worktree…").click());
  expect(host.textContent).toContain("New branch");
  expect(host.textContent).toContain("c".repeat(40));
  expect(startPlan).not.toHaveBeenCalled();
});

it("confirms one cherry-pick and displays an empty result without offering another write", async () => {
  const { openCommit, startPlan, confirm } = await commitAction("Cherry-pick", []);
  startPlan.mockResolvedValueOnce({ ok: true, value: "empty" });
  await openCommit();
  await act(async () => present(confirm(), "pick").click());
  expect(startPlan).toHaveBeenCalledExactlyOnceWith("scope", "approved-cherryPick", expect.any(MouseEvent));
  expect(host.textContent).toContain("No commit was created");
  expect(confirm()).toBeNull();
});
it.each(["cherryPick", "revert"] as const)("limits %s conflict controls to the matching single commit", kind => {
  const snapshotFor = (sequenced: boolean, recorded: boolean, resolved: boolean) => {
    const state = snapshot([]);
    const repository = present(state.repository, "repository");
    repository.operation = { kind, head: "a".repeat(40), sequenced };
    if (recorded) repository.stopMatch = "start";
    if (resolved) repository.resolved = ["file"];
    return state;
  };
  expect(operationOptions(snapshotFor(false, false, false), 1)).toEqual([]);
  expect(operationOptions(snapshotFor(true, true, true), 0)).toEqual([]);
  expect(operationOptions(snapshotFor(false, true, false), 1)).toMatchObject([
    { label: "Continue", disabled: true }, { label: "Abort" },
  ]);
  expect(operationOptions(snapshotFor(false, true, true), 0)[0]).toMatchObject({ label: "Continue", disabled: false });
});
