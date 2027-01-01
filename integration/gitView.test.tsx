// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import type { GitBranchSummary, GitBranchTarget, GitRangeChoice, GitContact, GitCommitRange, GitComparison, GitGraphPage, GitHead, GitSearch, GitSnapshot, ViewContribution, VisibleView } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { gitView } from "../plugins/git/src/client/view";
import { createDeckStore } from "../src/app/deckStore";
import { toProjectPlaces, toWorkspaceSnapshot } from "../src/app/pluginSnapshots";
import { createPluginViews } from "../src/app/pluginViews";
import { createGitOperations } from "../src/app/plugins/gitOperations";
import { initialDeckState, type Workspace } from "../src/domain/deck";
import { createWorkspaceInstance } from "../src/domain/workspaceInstance";
import { gitOperations } from "../src/ipc/gitOperations";
import type { StartWorkspace } from "../src/ipc/generated/lifecycle/StartWorkspace";
import { createContributionRegistry } from "../src/plugins/registries/contributions";

it("keeps the Git draft through a document move but drops it when the workspace is removed", async () => {
  installResizeObserver();
  const restoreNavigation = pinListViewport("kdg-nav-list", 312, 240, 26);
  const restore = pinListViewport("kdg-working", 300, 360, 28);
  const restoreGraph = pinListViewport("kdg-commits", 204, 640, 34);
  const restoreDiff = pinListViewport("kdg-comparison-scroll", 300, 640, 20);
  const frame = document.createElement("iframe");
  document.body.append(frame);
  const detached = present(frame.contentDocument, "detached document");
  const secondWindow = present(detached.defaultView, "detached window");
  let host = document.createElement("div");
  document.body.append(host);
  let root = createRoot(host);
  const move = async (target: Document) => {
    await act(async () => root.unmount());
    host.remove();
    host = target.createElement("div");
    target.body.append(host);
    root = createRoot(host);
  };
  const head: GitHead = { kind: "branch", branch: "topic", oid: "a".repeat(40) };
  const project = (instance: string, assignedAt: number): StartWorkspace =>
    ({ instance, assignedAt, folders: { root: { cwd: "/repo", assignedAt } }, teams: {} });
  const roots = new Map([["ws", project("one", 1)]]);
  let number = 0;
  let path = "deep-directory/".repeat(12) + "first.txt";
  let inserted = false;
  let refreshed = false;
  let conflict = false;
  let replaying = false;
  let canAbort = true;
  let recordedStop = false;
  const stage = { mode: 33188, oid: "c".repeat(40) };
  const refName = vi.fn((name: string) => name);
  const commits = Array.from({ length: 128 }, (_, i) => ({
    oid: i ? i.toString(16).padStart(40, "0") : head.oid,
    subject: "Commit number " + i, timestamp: 1700000000 - i, author: "Alice", authorTruncated: false,
    subjectTruncated: false, parents: [(i + 1).toString(16).padStart(40, "0")],
  }));
  const match = { ...commits[0], oid: "c".repeat(40), subject: "Missing from the first page" };
  const priorTag = { name: "refs/tags/v1", oid: commits[1].oid };
  function comparison(scope: string, version: string, name: string): GitComparison {
    return {
      scope, version, before: null, edits: [{ before: 0, after: 0, removed: 0, added: 1 }],
      after: { path: name, oid: null, mode: 33188, content: { kind: "text", text: "contents of " + name } },
    };
  }
  const ipc = {
    bind: vi.fn(async () => "owner-" + ++number),
    setup: vi.fn(), cancelSetup: vi.fn(),
    cancelComparison: vi.fn(async () => {}),
    revoke: vi.fn(async () => {}),
    discover: vi.fn(async () => ({
      scope: "scope-" + number, checkoutId: "a".repeat(64), extent: "checkout" as const, head, linked: false,
    })),
    snapshot: vi.fn(async (_owner: string, scope: string): Promise<GitSnapshot> => ({
      scope, version: replaying ? "rewrite" : conflict ? "conflict" : inserted ? "new-version" : refreshed ? "refreshed" : scope,
      head: replaying ? { kind: "detached", oid: head.oid } : head,
      submodulesUnchecked: true,
      repository: { graphVersion: replaying ? "rewrite" : "v", refs: [
        ...["refs/heads/topic", "refs/remotes/origin/topic"].map(name =>
          ({ get name() { return refName(name); }, oid: head.oid, commit: head.oid, symbolic: null, upstream: null })),
        ...["refs/remotes/origin/trunk", "refs/remotes/origin/HEAD"].map(name =>
          ({ name, oid: commits[3].oid, commit: commits[3].oid,
            symbolic: name.endsWith("/HEAD") ? "refs/remotes/origin/trunk" : null, upstream: null })),
        { name: "refs/tags/release", oid: "d".repeat(40), commit: match.oid, symbolic: null, upstream: null },
        { ...priorTag, commit: priorTag.oid, symbolic: null, upstream: null },
      ], upstream: "origin/topic", ahead: 1, behind: 0, resolved: [], stopMatch: recordedStop ? "step" : undefined, operation: replaying
        ? { kind: "rewrite", status: { kind: "paused", id: "paused", branch: "topic", target: "d".repeat(40),
          group: 2, total: 3, oid: "e".repeat(40), message: "Replay", conflict: true, blocked: false, canAbort, canContinue: false } }
        : conflict
        ? { kind: "rebase", backend: "merge", onto: "d".repeat(40), head: "e".repeat(40), step: 2, total: 3 }
        : { kind: "none" } },
      changes: conflict ? [{ path, staged: "U", unstaged: "U",
        detail: { kind: "unmerged", sub: "N...", base: stage, ours: stage, theirs: stage, worktreeMode: 33188 } }]
        : (inserted ? [...Array.from({ length: 100 }, (_, i) => "a" + i + ".txt"), path] : [path, "other.txt"]).map(path =>
        ({ path, staged: "?", unstaged: "?", detail: { kind: "untracked" } })),
    })),
    wait: vi.fn(() => new Promise<never>(() => {})),
    graphWindow: vi.fn().mockResolvedValue(null),
    graph: vi.fn(async (_key: string, scope: string, { version }: { version: string }): Promise<GitGraphPage> => ({
      scope, version, rows: commits, next: null,
    })),
    syncOptions: vi.fn(async (_key: string, scope: string, version: string) => ({
      scope, version, fetch: [], push: [], pull: [], fetchAll: null,
    })),
    startSync: vi.fn(), cancelSync: vi.fn(),
    branchSummary: vi.fn(async (_key: string, scope: string, request: { version: string }, target: GitBranchTarget): Promise<GitBranchSummary> => ({
      scope, version: request.version, target, headOnly: 2, baseOnly: 1, shallow: false, mergeBase: { kind: "unique", oid: commits[2].oid },
    })),
    search: vi.fn(async (_key: string, scope: string, _request: unknown, query: GitSearch) => ({
      scope, version: "v", rows: query.kind === "clear" ? [] :
        query.kind === "branchRange" ? commits.slice(0, 2).filter(row => row.subject.includes(query.filter ?? "")) : [match], next: null,
      ...(query.kind === "tagRange" ? { tagRange: { to: query.to, from: priorTag } } : {}),
    })),
    changes: vi.fn(async (_key: string, scope: string, _request: unknown, range: GitCommitRange) => ({
      scope, version: "v", range, selection: "selection", next: null, changes: [{
        index: 0, kind: "added" as const, score: null, before: null,
        after: { path: "committed.txt", mode: 33188, oid: "b".repeat(40) },
      }],
    })),
    tree: vi.fn(), file: vi.fn(), fileTrace: vi.fn(),
    planCommit: vi.fn(), publishCommit: vi.fn(), cancelCommit: vi.fn(),
    range: vi.fn(async (_key: string, scope: string, _request: unknown, choice: GitRangeChoice) => ({
      scope, version: "v", range: choice.kind === "direct" || choice.kind === "branch"
        ? { commit: choice.right, parent: choice.left } : { commit: match.oid, parent: priorTag.oid },
      selection: "tag-selection", next: null, changes: [{
        index: 0, kind: "added" as const, score: null, before: null,
        after: { path: choice.kind === "branch" ? "branch.txt" : "release.txt", mode: 33188, oid: "e".repeat(40) },
      }],
    })),
    exportPatch: vi.fn(), compareCommit: vi.fn(async (_key: string, scope: string) => comparison(scope, "v", "committed.txt")),
    conflict: vi.fn().mockRejectedValue("resolutionUnsupported"), applyConflict: vi.fn(), planIntegration: vi.fn(), planBranch: vi.fn(), worktrees: vi.fn().mockResolvedValue([]), projectWorktrees: vi.fn().mockResolvedValue({ repositories: [], unavailable: [] }), planWorktree: vi.fn(), remotes: vi.fn().mockResolvedValue([]), planRemote: vi.fn(),
    tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(), stashes: vi.fn(), planStash: vi.fn(), discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(), resetPoints: vi.fn(), planReset: vi.fn(), reflog: vi.fn(), planContact: vi.fn(), inspectContact: vi.fn(), acknowledgePush: vi.fn(), cancelContact: vi.fn(), startPlan: vi.fn(), saveResolution: vi.fn(), commit: vi.fn(), commitRequirements: vi.fn(), prepareIndex: vi.fn(), decideIndex: vi.fn(),
    review: vi.fn(), reviewAccess: vi.fn(),
    openReviewRound: vi.fn(), compareReviewRound: vi.fn(), reviewRound: vi.fn(),
    reviewInputs: vi.fn(async () => ({ ok: true as const, kind: "privateInputs" as const, items: [], revision: "input-revision" })),
    compareLocal: vi.fn(async (_key: string, scope: string, request: { version: string; index: number }) =>
      comparison(scope, request.version, request.index === 1 ? "other.txt" : path)),
  };
  const activation = createGitOperations(() => roots, ipc)(() => true);
  const registry = createContributionRegistry<ViewContribution>();
  const report = vi.fn();
  const views = createPluginViews(registry, instance => roots.get("ws")?.instance === instance, report, () => undefined);
  const writeText = vi.fn(async (_value: string) => {});
  const handle = registry.add("keepdeck.git", gitView(activation.service, { writeText }));
  const registration = present(registry.list()[0], "Git registration");
  const field = () => present(host.querySelector("textarea"), "draft");
  const show = async (place: VisibleView["place"], interactive = true) => {
    const { instance, folders: { root: { cwd } } } = present(roots.get("ws"), "live workspace");
    await act(async () => {
      views.present({ registration, facts: {
        place, interactive, selectedPaneId: null,
        workspace: { id: "ws", name: "Workspace", instance, cwd, teams: [], panes: [] },
      }, onOpenPreview() {} });
      const { content } = present(views.stateFor(registration, instance, []).renderer, "renderer");
      if ("crash" in content) throw new Error(content.crash.detail);
      root.render(<content.Component />);
    });
  };
  try {
    expect(registration.entry.detachable).toBe(true);
    expect(ipc.bind).not.toHaveBeenCalled();
    ipc.graph.mockResolvedValueOnce({ scope: "scope-1", version: "v", rows: commits, next: "old-cursor" });
    await show("panel");
    expect(host.textContent).toContain("first.txt");
    expect(host.querySelector(".kdg-wip")?.textContent).toMatch(/2 files.*submodule/i);
    expect(host.querySelector(".kdg-inspector")?.textContent).toMatch(/submodule/i);
    await act(async () => {
      const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
      set.call(field(), "A draft");
      field().dispatchEvent(new Event("input", { bubbles: true }));
    });
    const change = () => present(host.querySelector<HTMLButtonElement>(".kdg-change"), "changed file");
    const closeDiff = () => present(host.querySelector<HTMLButtonElement>('[aria-label="Close diff"]'), "close diff");
    const modes = () => [...host.querySelectorAll<HTMLButtonElement>('.kdg-modes [role="radio"]')];
    const wrap = () => present(host.querySelector<HTMLButtonElement>(".kdg-options .kdg-wrap"), "wrap");
    const checkHeader = (name: string, label: string) => {
      const header = present(host.querySelector(".kdg-preview > header"), "diff header");
      expect(header.firstElementChild?.getAttribute("title")).toBe(name);
      expect(header.querySelector("bdi.kdg-target + .kdg-modes + .kdg-options + .kdg-close")).toBe(closeDiff());
      expect(modes().map(option => option.textContent)).toEqual(["Hunks", "Inline", "Split", "File"]);
      expect(wrap().nextElementSibling?.textContent).toBe(label);
      expect(closeDiff().title).toBe("Close diff");
      expect(header.lastElementChild).toBe(closeDiff());
      expect(document.activeElement).toBe(closeDiff());
    };
    await act(async () => change().click());
    expect(ipc.compareLocal).toHaveBeenCalledWith("owner-1", "scope-1",
      { version: "scope-1", index: 0, view: { kind: "working" }, attempt: 1 });
    checkHeader(path, "Unstaged");
    expect(host.querySelector(".kdg-preview")?.textContent).toContain("contents of " + path);
    const key = (node: HTMLElement, key: string) => act(async () => {
      node.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
    });
    expect(change().closest("[inert]")).toBeNull();
    expect(change().getAttribute("aria-current")).toBe("true");
    await act(async () => modes()[2].click());
    await key(closeDiff(), "ArrowDown");
    expect(host.querySelector(".kdg-preview")?.textContent).toContain("contents of other.txt");
    expect(modes()[2].getAttribute("aria-checked")).toBe("true");
    expect(host.querySelector('.kdg-change[aria-current="true"]')?.textContent).toContain("other.txt");
    await key(field(), "ArrowUp");
    expect(ipc.compareLocal).toHaveBeenCalledTimes(2);
    await key(closeDiff(), "ArrowUp");
    expect(host.querySelector(".kdg-preview")?.textContent).toContain("contents of " + path);
    await key(modes()[2], "ArrowLeft");
    expect(document.activeElement).toBe(modes()[1]);
    await key(closeDiff(), "ArrowLeft");
    expect(host.querySelector(".kdg-preview")).toBeNull();
    expect(document.activeElement).toBe(change());
    await act(async () => change().click());
    await act(async () => closeDiff().click());
    expect(document.activeElement).toBe(change());
    expect(field().value).toBe("A draft");
    let finish!: (value: GitComparison) => void;
    ipc.compareLocal.mockReturnValueOnce(new Promise<GitComparison>(resolve => { finish = resolve; }));
    await act(async () => change().click());
    const other = present(host.querySelector<HTMLElement>('[data-change-index="1"]'), "second file");
    other.focus();
    await act(async () => { finish(comparison("scope-1", "scope-1", path)); });
    expect(document.activeElement).toBe(other);
    await key(other, "Escape");
    expect(ipc.cancelComparison).not.toHaveBeenCalled();
    ipc.compareLocal.mockReturnValueOnce(new Promise<GitComparison>(resolve => { finish = resolve; }));
    await act(async () => change().click());
    await act(async () => closeDiff().click());
    expect(ipc.cancelComparison).toHaveBeenCalledExactlyOnceWith("owner-1", "scope-1", true, 6);
    const first = () => present(host.querySelector<HTMLButtonElement>(".kdg-commit"), "commit");
    expect(first().textContent).toContain("HEAD · topic · ↑ origin/topic");
    expect(first().querySelector(".kdg-lines svg")).not.toBeNull();
    expect(host.querySelectorAll(".kdg-commit").length).toBeLessThan(30);
    await act(async () => first().click());
    expect(host.querySelector("textarea")).toBeNull();
    expect(host.querySelector(".kdg-meta")?.textContent).toContain(head.oid);
    expect(host.querySelector(".kdg-detail .kdg-path")?.textContent).toBe("committed.txt");
    expect(ipc.changes).toHaveBeenCalledWith("owner-1", "scope-1", expect.anything(),
      { commit: head.oid, parent: commits[0].parents[0] });
    await act(async () => change().click());
    expect(ipc.compareCommit).toHaveBeenCalledWith("owner-1", "scope-1",
      { version: "v", selection: "selection", index: 0, attempt: 1 });
    expect(host.querySelector(".kdg-preview")?.textContent).toContain("contents of committed.txt");
    checkHeader("committed.txt", head.oid.slice(0, 10));
    await act(async () => { finish(comparison("scope-1", "scope-1", path)); });
    expect(host.querySelector(".kdg-preview")?.textContent).toContain("contents of committed.txt");
    await act(async () => { closeDiff().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    expect(document.activeElement).toBe(change());
    expect(first().getAttribute("aria-pressed")).toBe("true");
    await act(async () => first().click());
    expect(field().value).toBe("A draft");
    const list = present(host.querySelector<HTMLElement>(".kdg-commits"), "graph");
    await act(async () => {
      list.scrollTop = 34 * 40;
      list.dispatchEvent(new Event("scroll"));
    });
    const toggle = present(host.querySelector<HTMLButtonElement>('button[aria-label="Git navigation"]'), "navigation");
    await act(async () => toggle.click());
    const remotes = () => present([...host.querySelectorAll<HTMLButtonElement>(".kdg-nav-group")]
      .find(button => button.textContent?.includes("Remotes")), "remotes group");
    await act(async () => remotes().click());
    const branch = present(host.querySelector<HTMLButtonElement>('.kdg-nav-item[aria-label="topic"]'), "branch");
    await act(async () => branch.click());
    expect(field().value).toBe("A draft");
    await act(async () => { branch.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    expect(list.scrollTop).toBe(0);
    expect(host.querySelector(".kdg-meta code")?.textContent).toBe(head.oid);
    expect(ipc.search).not.toHaveBeenCalled();
    await act(async () => toggle.click());
    expect(remotes().getAttribute("aria-expanded")).toBe("false");
    await act(async () => toggle.click());
    await act(async () => first().click());
    await act(async () => {
      list.scrollTop = 34 * 40;
      list.dispatchEvent(new Event("scroll"));
    });
    const input = present(host.querySelector<HTMLInputElement>(".kdg-find input"), "find");
    await act(async () => {
      const set = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
      set.call(input, "Missing");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => { input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); });
    expect(ipc.search).toHaveBeenCalledWith("owner-1", "scope-1", expect.anything(), { kind: "text", text: "Missing" }, { start: 0, lanes: null });
    expect(first().textContent).toContain(match.subject);
    expect(first().querySelector(".kdg-lines svg")).toBeNull();
    expect(first().querySelector(".kdg-tip-tag")).not.toBeNull();
    await act(async () => first().click());
    expect(host.querySelector(".kdg-meta")?.textContent).toContain(match.oid);
    expect(ipc.changes).toHaveBeenLastCalledWith("owner-1", "scope-1", expect.anything(),
      { commit: match.oid, parent: match.parents[0] });
    await act(async () => { first().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    expect(field().value).toBe("A draft");
    await act(async () => { input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    expect(host.querySelector(".kdg-commits")?.scrollTop).toBe(34 * 40);
    expect(ipc.graph).toHaveBeenCalledTimes(1);
    ipc.commitRequirements.mockResolvedValue({ hooks: false, signing: false });
    ipc.planCommit.mockResolvedValue({ scope: "scope-1", version: "scope-1", token: "review", tree: "b".repeat(40),
      fingerprint: null, amend: { replaced: head.oid, parents: [], published: false } });
    const amend = () => present(host.querySelector<HTMLInputElement>(".kdg-options-row input"), "amend");
    await act(async () => amend().click());
    await act(async () => present([...host.querySelectorAll("button")]
      .find(button => button.textContent === "Review amendment"), "review amendment").click());
    expect(host.querySelector('[data-git-plan="review"]')).toBeTruthy();
    await move(detached);
    await show("window", false);
    expect(field().value).toBe("A draft");
    expect(field().disabled).toBe(true);
    await show("window");
    expect(field().disabled).toBe(false);
    expect(amend().checked).toBe(true);
    expect(host.querySelector('[data-git-plan="review"]')).toBeNull();
    expect(ipc.publishCommit).not.toHaveBeenCalled();
    await act(async () => amend().click());
    expect(ipc.discover).toHaveBeenCalledTimes(1);
    const context = () => act(async () => {
      first().dispatchEvent(new secondWindow.MouseEvent("contextmenu", { bubbles: true }));
    });
    const clicked = first().title.split("\n").pop();
    await context();
    const menuItems = () => detached.querySelectorAll<HTMLButtonElement>('[role="menuitem"]');
    await act(async () => present([...menuItems()].find(item => item.textContent === "Copy commit SHA"), "copy SHA").click());
    expect(writeText).toHaveBeenCalledWith(clicked);
    await context();
    await show("window", false);
    expect(menuItems().length).toBe(0);
    await show("window");
    // The detached window owns shortcuts only while this view accepts input.
    ipc.compareLocal.mockResolvedValueOnce({
      ...comparison("scope-1", "scope-1", path),
      before: { path, oid: null, mode: 33188, content: { kind: "text", text: "same\n" } },
      after: { path, oid: null, mode: 33188, content: { kind: "text", text: "first\nsame\nlast\n" } },
      edits: [{ before: 0, after: 0, removed: 0, added: 1 }, { before: 1, after: 2, removed: 0, added: 1 }],
    });
    await act(async () => change().click());
    const jump = async (target: HTMLElement, key: string) => {
      const event = new secondWindow.KeyboardEvent("keydown", { key, altKey: true, bubbles: true, cancelable: true });
      await act(async () => { target.dispatchEvent(event); });
      return event.defaultPrevented;
    };
    const current = () => host.querySelector("[data-current-change] .kd-code__text")?.textContent;
    expect(await jump(closeDiff(), "ArrowDown")).toBe(true);
    expect(current()).toBe("last");
    expect(await jump(change(), "ArrowUp")).toBe(true);
    expect(current()).toBe("first");
    // PortableTab adopts the same nodes, whose prototypes can still belong
    // to the document where React created them.
    const sameButton = closeDiff();
    document.body.appendChild(host);
    await show("panel");
    expect(closeDiff()).toBe(sameButton);
    expect(await jump(sameButton, "ArrowDown")).toBe(true);
    expect(current()).toBe("last");
    detached.body.appendChild(host);
    await show("window");
    expect(closeDiff()).toBe(sameButton);
    expect(await jump(sameButton, "ArrowUp")).toBe(true);
    expect(current()).toBe("first");
    expect(await jump(field(), "ArrowDown")).toBe(false);
    await show("window", false);
    expect(await jump(closeDiff(), "ArrowDown")).toBe(false);
    await show("window");
    await act(async () => modes()[3].click());
    expect(await jump(closeDiff(), "ArrowUp")).toBe(false);
    // The old file should not take focus while a tag is being resolved.
    const nav = present(host.querySelector<HTMLButtonElement>('[aria-label="Git navigation"]'), "navigation");
    await act(async () => nav.click());
    const tag = present(host.querySelector<HTMLButtonElement>('.kdg-nav-item[aria-label="release"]'), "tag");
    await act(async () => { tag.dispatchEvent(new secondWindow.MouseEvent("contextmenu", { bubbles: true })); });
    const copyTag = [...menuItems()].find(node => node.textContent === "Copy object ID");
    await act(async () => present(copyTag, "copy tag ID").click());
    expect(writeText).toHaveBeenLastCalledWith("d".repeat(40));
    tag.focus();
    await key(tag, "Enter");
    expect(detached.activeElement).toBe(nav);
    expect(ipc.search).toHaveBeenLastCalledWith("owner-1", "scope-1", expect.anything(),
      { kind: "tagRange", to: { name: "refs/tags/release", oid: "d".repeat(40) }, from: { kind: "auto" } }, { start: 0, lanes: expect.any(Object) });
    expect(ipc.range).toHaveBeenLastCalledWith("owner-1", "scope-1", expect.anything(),
      { kind: "direct", left: priorTag.oid, right: match.oid });
    expect(host.querySelector('[aria-label="Tag changes"]')?.textContent).toContain("release.txt");
    expect(host.querySelector(".kdg-find")).toBeNull();
    expect(first().querySelector(".kdg-lines svg")).not.toBeNull();
    await act(async () => first().click());
    expect(host.querySelector(".kdg-meta code")?.textContent).toBe(match.oid);
    const tagAction = (name: string) => present([...host.querySelectorAll<HTMLButtonElement>(".kdg-tag-actions button")]
      .find(button => button.textContent === name), name);
    await act(async () => tagAction("All changes").click());
    expect(host.querySelector('[aria-label="Tag changes"]')?.textContent).toContain("release.txt");
    await act(async () => first().click());
    await act(async () => { first().dispatchEvent(new secondWindow.MouseEvent("contextmenu", { bubbles: true })); });
    const compareWorking = present([...menuItems()].find(node => node.textContent === "Compare with working tree"), "compare");
    await act(async () => compareWorking.click());
    expect(host.textContent).toContain("End comparison");
    ipc.changes.mockClear();
    await act(async () => tagAction("View commit").click());
    expect(ipc.changes).toHaveBeenLastCalledWith("owner-1", "scope-1", expect.anything(),
      { commit: match.oid, parent: match.parents[0] });
    expect(host.querySelector(".kdg-detail .kdg-path")?.textContent).toBe("committed.txt");
    expect(ipc.search.mock.calls.some(([, , , query]) => query.kind === "tip" && query.oid === match.oid)).toBe(true);
    expect(host.querySelector(".kdg-meta code")?.textContent).toBe(match.oid);
    expect(host.querySelector(".kdg-tag-range")).toBeNull();
    await key(nav, "Escape");
    expect(field().value).toBe("A draft");
    // The branch counter compares to the repository default, independently
    // of the current upstream. The aggregate diff starts at the merge base.
    const counter = () => present(host.querySelector<HTMLButtonElement>(".kdg-branch-counter"), "branch history");
    expect(counter().getAttribute("aria-label")).toBe("2 commits not on origin/trunk");
    await act(async () => counter().click());
    const base = { kind: "ref", name: "refs/remotes/origin/trunk", oid: commits[3].oid };
    expect(ipc.search).toHaveBeenLastCalledWith("owner-1", "scope-1", expect.anything(),
      { kind: "branchRange", target: { head: head.oid, base }, filter: null }, { start: 0, lanes: expect.any(Object) });
    expect(host.querySelectorAll(".kdg-commit")).toHaveLength(2);
    expect(host.querySelector(".kdg-wip")).toBeNull();
    expect(host.querySelector(".kdg-boundary")?.textContent).toContain("1 only on origin/trunk");
    expect(ipc.range).toHaveBeenLastCalledWith("owner-1", "scope-1", expect.anything(),
      { kind: "branch", left: commits[2].oid, right: head.oid, base });
    expect(host.querySelector('[aria-label="Branch changes"]')?.textContent).toContain("branch.txt");
    await act(async () => change().click());
    expect(host.querySelector(".kdg-preview")).not.toBeNull();
    await key(closeDiff(), "Escape");
    await act(async () => first().click());
    expect(host.querySelector('[aria-label="Commit details"]')?.textContent).toContain("committed.txt");
    await key(nav, "Escape");
    expect(host.querySelector('[aria-label="Branch changes"]')?.textContent).toContain("branch.txt");
    await act(async () => present(host.querySelector<HTMLButtonElement>(".kdg-boundary button"), "merge base").click());
    expect(host.querySelector(".kdg-meta code")?.textContent).toBe(commits[2].oid);
    expect(counter().getAttribute("aria-pressed")).toBe("false");
    await key(nav, "Escape");
    expect(field().value).toBe("A draft");
    path = "renamed.txt";
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(ipc.snapshot).toHaveBeenCalledTimes(1);
    await act(async () => { secondWindow.dispatchEvent(new secondWindow.Event("focus")); });
    expect(host.textContent).toContain("renamed.txt");
    expect(ipc.snapshot).toHaveBeenCalledTimes(2);
    // The local branch was activated once. Search, document moves and WIP
    // must not scan the two tracked refs again.
    expect(refName.mock.calls).toEqual([["refs/heads/topic"], ["refs/remotes/origin/topic"], ["refs/heads/topic"]]);
    expect(ipc.wait).toHaveBeenCalledTimes(1);
    // Keep the renderer mounted while hiding the dock. A delayed local
    // preview belongs to the old scope, even for the same workspace path.
    ipc.remotes.mockResolvedValue([{ name: "origin", url: "https://example.test/team", push: null }]);
    let finishPlan!: (contact: GitContact) => void;
    ipc.planContact.mockReturnValueOnce(new Promise<GitContact>(done => { finishPlan = done; }));
    await act(async () => nav.click());
    if (remotes().getAttribute("aria-expanded") === "false") await act(async () => remotes().click());
    const remote = present(host.querySelector<HTMLButtonElement>('.kdg-nav-item[aria-label="origin"]'), "origin");
    await act(async () => { remote.dispatchEvent(new secondWindow.MouseEvent("contextmenu", { bubbles: true })); });
    const check = present([...menuItems()].find(node => node.textContent === "Check connection…"), "check connection");
    await act(async () => check.click());
    expect(ipc.planContact).toHaveBeenCalledWith("owner-1", "scope-1", expect.objectContaining({
      name: "origin", version: "scope-1", direction: "fetch", access: "anonymous",
    }));
    expect(ipc.inspectContact).not.toHaveBeenCalled();
    await act(async () => views.present(null));
    await act(async () => { secondWindow.dispatchEvent(new secondWindow.Event("focus")); });
    expect(ipc.snapshot).toHaveBeenCalledTimes(2);
    expect(host.textContent).toBe("");
    expect(ipc.revoke).toHaveBeenCalledWith("owner-1");
    await move(document);
    path = "second.txt";
    // A scrolled graph releases its pages on hide. Rebuild the window in the new scope.
    let resume!: (page: GitGraphPage) => void;
    ipc.graph.mockReturnValueOnce(new Promise<GitGraphPage>(resolve => { resume = resolve; }))
      .mockResolvedValueOnce({ scope: "scope-2", version: "v", rows: [match], next: null });
    await show("panel");
    expect(host.textContent).toContain("second.txt");
    expect(field().value).toBe("A draft");
    await act(async () => finishPlan({ scope: "scope-1", version: "scope-1", name: "origin", token: "expired", purpose: "check",
      direction: "fetch", access: "anonymous", address: "https://example.test/old" }));
    expect(host.querySelector(".kdg-contact-form")).toBeNull();
    expect(ipc.inspectContact).not.toHaveBeenCalled();
    expect(host.querySelector(".kdg-commits")).toBeNull();
    expect(ipc.graph).toHaveBeenCalledTimes(2);
    expect(ipc.graph).toHaveBeenLastCalledWith("owner-2", "scope-2", expect.objectContaining({ version: "v", next: null }),
      { start: 0, lanes: expect.any(Object) });
    await act(async () => { resume({ scope: "scope-2", version: "v", rows: commits, next: "new-cursor" }); });
    const reopened = present(host.querySelector<HTMLElement>(".kdg-commits"), "reopened graph");
    expect(reopened.scrollTop).toBe(34 * 40);
    expect(reopened.querySelector('[data-index="40"] .kdg-subject')?.textContent).toBe(commits[40].subject);
    expect(ipc.graph).toHaveBeenCalledTimes(2);
    await act(async () => {
      reopened.scrollTop = reopened.scrollHeight - reopened.clientHeight;
      reopened.dispatchEvent(new Event("scroll"));
    });
    expect(ipc.graph).toHaveBeenCalledTimes(3);
    expect(ipc.graph).toHaveBeenLastCalledWith("owner-2", "scope-2", expect.objectContaining({ version: "v", next: "new-cursor" }),
      { start: commits.length, lanes: expect.any(Object) });
    expect(reopened.textContent).toContain(match.subject);
    await act(async () => change().click());
    const neighbor = present(host.querySelector<HTMLElement>('[data-change-index="1"]'), "neighbor");
    neighbor.focus();
    refreshed = true;
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(ipc.compareLocal).toHaveBeenLastCalledWith(expect.anything(), expect.anything(),
      expect.objectContaining({ version: "refreshed", index: 0 }));
    expect(document.activeElement).toBe(neighbor);
    await act(async () => modes()[2].click());
    await act(async () => wrap().click());
    present(host.querySelector<HTMLElement>(".kdg-comparison-scroll"), "diff").focus();
    ipc.compareLocal.mockRejectedValueOnce("stale");
    inserted = true;
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(ipc.compareLocal).toHaveBeenLastCalledWith(expect.anything(), expect.anything(),
      expect.objectContaining({ version: "new-version", index: 100 }));
    expect(host.querySelector(".kdg-preview")?.textContent).not.toContain("contents of second.txt");
    const retry = present(host.querySelector<HTMLButtonElement>(".kdg-preview .kdg-note button"), "retry");
    await act(async () => retry.click());
    expect(host.querySelector(".kdg-preview")?.textContent).toContain("contents of second.txt");
    expect(modes()[2].getAttribute("aria-checked")).toBe("true");
    expect(wrap().getAttribute("aria-pressed")).toBe("false");
    expect(document.activeElement).toBe(closeDiff());
    await act(async () => { closeDiff().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    const working = present(host.querySelector<HTMLElement>(".kdg-working"), "working tree");
    expect(working.scrollTop).toBeGreaterThan(0);
    // happy-dom does not dispatch scroll after a programmatic reveal.
    act(() => { working.dispatchEvent(new Event("scroll")); });
    expect(document.activeElement).toBe(present(working.querySelector('[data-change-index="100"]'), "second.txt"));
    expect(field().value).toBe("A draft");
    conflict = true;
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    const operation = present(host.querySelector(".kdg-operation"), "stopped operation");
    expect(operation.textContent).toContain("Rebase · 2 of 3");
    expect(operation.textContent).toContain("No matching stop recorded");
    expect(operation.textContent).toContain("1 unresolved");
    expect([...operation.querySelectorAll("code")].map(node => node.title)).toEqual(["d".repeat(40), "e".repeat(40)]);
    expect(host.querySelector("[data-git-commit]")).toBeNull();
    await act(async () => change().click());
    await key(closeDiff(), "ArrowLeft");
    expect(host.querySelector(".kdg-preview")?.textContent).toContain("Ours → Theirs");
    await key(closeDiff(), "Escape");
    expect(host.querySelector(".kdg-preview")).toBeNull();
    replaying = true;
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    ipc.conflict.mockImplementationOnce(async (_owner: string, scope: string) => ({
      scope, version: "rewrite", index: 0, token: "resolution",
      working: "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> topic\n",
      blocks: [{ kind: "conflict", base: "base\n", ours: "ours\n", theirs: "theirs\n" }],
    }));
    await act(async () => change().click());
    const resolution = present(host.querySelector(".kdg-resolution"), "interactive rebase resolution");
    expect(resolution.textContent).toContain("Ours (rebased)");
    expect(resolution.textContent).toContain("Theirs (replayed)");
    expect(host.querySelector('[data-side="ours"]')?.getAttribute("aria-label")).toBe("Ours · rebased");
    expect(host.querySelector('[data-side="theirs"]')?.getAttribute("aria-label")).toBe("Theirs · replayed");
    await key(closeDiff(), "Escape");
    ipc.planIntegration.mockImplementationOnce(async (_owner: string, scope: string) => ({
      scope, token: "abort-review", version: "rewrite", kind: "rebase", relation: "current",
      branch: "topic", head: "e".repeat(40), target: "d".repeat(40), reference: null, commits: [],
      rewrite: { steps: [], groups: [], resume: { id: "paused", abort: true, group: 2, stamp: "reviewed" } },
    }));
    const abort = () => present([...host.querySelectorAll<HTMLButtonElement>(".kdg-operation button")]
      .find(button => button.textContent === "Review abort"), "Review abort");
    await act(async () => abort().click());
    const confirmation = () => host.querySelector('[data-git-plan="abort-review"]');
    expect(confirmation()).toBeTruthy();
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(confirmation()).toBeTruthy();
    canAbort = false;
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(abort().disabled).toBe(true);
    expect(confirmation()).toBeNull();
    expect(ipc.startPlan).not.toHaveBeenCalled();
    replaying = false;
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    // Refresh keeps the reading position. Return to the top so this
    // checkout can preview the first page before the new walk finishes.
    const top = present(host.querySelector<HTMLElement>(".kdg-commits"), "refreshed history");
    await act(async () => {
      top.scrollTop = 0;
      top.dispatchEvent(new Event("scroll"));
    });
    // Losing the restored selection must not leave its diff beside WIP.
    await act(async () => first().click());
    const restoredOid = present(host.querySelector(".kdg-meta code"), "selected commit").textContent;
    await act(async () => views.present(null));
    recordedStop = true;
    let failWalk!: (reason: string) => void;
    ipc.graph.mockReturnValueOnce(new Promise<GitGraphPage>((_, reject) => { failWalk = reject; }));
    await show("panel");
    expect(host.querySelector(".kdg-meta code")?.textContent).toBe(restoredOid);
    await act(async () => change().click());
    expect(host.querySelector(".kdg-preview")?.textContent).toContain("committed.txt");
    await act(async () => { failWalk("unavailable"); });
    expect(host.querySelector(".kdg-preview")).toBeNull();
    expect(host.querySelector(".kdg-working")).not.toBeNull();
    expect(host.querySelector(".kdg-operation")?.textContent).toContain("1 unresolved");
    expect(host.querySelector(".kdg-operation")?.textContent).toContain("Matches the last step recorded");
    conflict = false;
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(host.querySelector(".kdg-operation")).toBeNull();
    expect(field().value).toBe("A draft");
    roots.set("ws", project("two", 2));
    await act(async () => views.removeStale());
    ipc.discover.mockClear().mockRejectedValueOnce("headUnavailable");
    ipc.snapshot.mockClear();
    await show("panel");
    expect(ipc.discover).toHaveBeenCalledOnce();
    expect(ipc.snapshot).not.toHaveBeenCalled();
    expect(host.querySelector('[role="status"]')?.textContent).toMatch(/HEAD locally.*repository.*fetch.*Refresh/i);
    const refresh = present(host.querySelector<HTMLButtonElement>('button[aria-label="Refresh Git"]'), "refresh");
    await act(async () => refresh.click());
    expect(ipc.discover).toHaveBeenCalledTimes(2);
    expect(ipc.snapshot).toHaveBeenCalledOnce();
    expect(host.textContent).not.toContain("HEAD locally");
    expect(field().value).toBe("");
    expect(report).not.toHaveBeenCalled();
  } finally {
    await act(async () => {
      root.unmount();
      handle.dispose();
      activation.revoke();
    });
    host.remove();
    frame.remove();
    restoreDiff();
    restoreGraph();
    restoreNavigation();
    restore();
  }
});

it("opens the folder picked in a project of several with no team, and nothing once it is detached", async () => {
  installResizeObserver();
  const restoreNavigation = pinListViewport("kdg-nav-list", 312, 240, 26);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const plain = { id: "a", path: "/plain" };
  const code = { id: "b", path: "/code" };
  const ws: Workspace = {
    id: "ws", name: "Project", instance: createWorkspaceInstance(), folders: [plain, code], worktreeBaseDir: null, panes: [],
  };
  const deck = createDeckStore({ ...initialDeckState, workspaces: [ws] });
  const ipc = {
    ...gitOperations,
    bind: vi.fn(async () => "owner"), revoke: vi.fn(async () => {}),
    discover: vi.fn<typeof gitOperations.discover>(async (_owner, { folderId }) => {
      if (folderId !== "b") throw "notCheckout";
      return { scope: "code", checkoutId: "b".repeat(64), extent: "checkout", head: { kind: "unborn", branch: "main" }, linked: false };
    }),
    snapshot: vi.fn<typeof gitOperations.snapshot>(async (_owner, scope) => ({
      scope, version: "v", head: { kind: "unborn", branch: "main" }, changes: [], submodulesUnchecked: false, repository: null,
    })),
    wait: vi.fn<typeof gitOperations.wait>(() => new Promise(() => {})),
    syncOptions: vi.fn<typeof gitOperations.syncOptions>().mockRejectedValue("unavailable"),
    projectWorktrees: vi.fn<typeof gitOperations.projectWorktrees>().mockResolvedValue({ repositories: [], unavailable: [] }),
  };
  const activation = createGitOperations(() => deck.workspaceRoots(), ipc)(() => true);
  const registry = createContributionRegistry<ViewContribution>();
  const current = () => present(deck.getSnapshot().workspaces[0], "project");
  const views = createPluginViews(registry, instance => current().instance === instance, vi.fn(),
    () => toProjectPlaces(current(), deck.workspaceRoots().get("ws")));
  const handle = registry.add("keepdeck.git", gitView(activation.service, { writeText: vi.fn(async () => {}) }));
  const registration = present(registry.list()[0], "Git registration");
  const show = (folders: Workspace["folders"]) => act(async () => {
    deck.dispatch({ type: "hydrate", state: { ...deck.getSnapshot(), workspaces: [{ ...ws, folders }] } });
    views.present({ registration, facts: {
      place: "panel", interactive: true, selectedPaneId: null, workspace: toWorkspaceSnapshot(current()),
    }, onOpenPreview() {} });
    const { content } = present(views.stateFor(registration, ws.instance, []).renderer, "renderer");
    if ("crash" in content) throw new Error(content.crash.detail);
    root.render(<content.Component />);
  });
  const row = (name: string) => present(host.querySelector<HTMLButtonElement>('.kdg-nav-item[aria-label="' + name + '"]'), name);
  // A narrow panel puts its navigation away after each choice.
  const navigate = async () => {
    const toggle = present(host.querySelector<HTMLButtonElement>('button[aria-label="Git navigation"]'), "navigation");
    if (toggle.getAttribute("aria-expanded") !== "true") await act(async () => toggle.click());
  };
  const pick = async (name: string) => {
    await navigate();
    await act(async () => { row(name).dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  };
  const shown = () => host.querySelector(".kdg-toolbar .kdg-target")?.getAttribute("title");
  const opened = () => ipc.discover.mock.calls.map(([, { folderId, team }, , path]) => [folderId, team, path]);
  const refresh = () => act(async () => { window.dispatchEvent(new Event("focus")); });
  try {
    await show([plain, code]);
    expect(host.textContent).toContain("Choose a working directory");
    expect(ipc.discover).not.toHaveBeenCalled();

    await pick("plain");
    expect(host.textContent).toContain("No Git repository here");
    expect(ipc.snapshot).not.toHaveBeenCalled();
    await pick("code");
    expect(opened()).toEqual([["a", null, "/plain"], ["b", null, "/code"]]);
    expect(ipc.snapshot.mock.lastCall).toEqual(["owner", "code"]);

    await show([code, plain]);
    await refresh();
    expect(shown()).toBe("/code");
    await navigate();
    expect(row("code").getAttribute("aria-current")).toBe("true");
    expect(ipc.discover).toHaveBeenCalledTimes(2);

    // Detached, and attached again at the same path: only a new choice opens it.
    ipc.snapshot.mockClear();
    await show([plain]);
    await refresh();
    await show([plain, code]);
    await refresh();
    expect(host.textContent).toContain("This working directory is no longer available.");
    expect(ipc.snapshot).not.toHaveBeenCalled();
    expect(ipc.discover).toHaveBeenCalledTimes(2);
    await pick("code");
    expect(opened().slice(2)).toEqual([["b", null, "/code"]]);
    expect(ipc.snapshot).toHaveBeenCalledOnce();
  } finally {
    await act(async () => {
      root.unmount();
      handle.dispose();
      activation.revoke();
    });
    host.remove();
    restoreNavigation();
  }
});
