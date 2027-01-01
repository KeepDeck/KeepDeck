// @vitest-environment happy-dom
import { invoke } from "@tauri-apps/api/core";
import { describe, expect, expectTypeOf, it, vi } from "vitest";
import type {
  GitBranchSummary, GitBranchTarget, GitSyncOptions, GitSyncPreferences, GitSyncResult,
  GitCommitPage, GitCommitRange, GitCommitRequirements, GitCommitResult, GitComparison, GitFailure, GitFile, GitGraphPage, GitLineRange, GitLocalView, GitTreePage,
  GitConflictFile, GitTreeDirectory, GitNotice, GitRangeChoice, GitScope, GitSearch, GitSnapshot, GitTracePage,
} from "@keepdeck/plugin-api";
import type { GitCommitPage as WireCommitPage } from "../../ipc/generated/gitOperations/GitCommitPage";
import type { GitCommitResult as WireCommitResult } from "../../ipc/generated/gitOperations/GitCommitResult";
import type { GitCommitRequirements as WireRequirements } from "../../ipc/generated/gitOperations/GitCommitRequirements";
import type { GitCommitRange as WireCommitRange } from "../../ipc/generated/gitOperations/GitCommitRange";
import type { GitRangeChoice as WireRangeChoice } from "../../ipc/generated/gitOperations/GitRangeChoice";
import type { GitComparison as WireComparison } from "../../ipc/generated/gitOperations/GitComparison";
import type { GitConflictFile as WireConflictFile } from "../../ipc/generated/gitOperations/GitConflictFile";
import type { GitFile as WireFile } from "../../ipc/generated/gitOperations/GitFile";
import type { GitTracePage as WireTrace } from "../../ipc/generated/gitOperations/GitTracePage";
import type { GitLineRange as WireLineRange } from "../../ipc/generated/gitOperations/GitLineRange";
import type { GitLocalView as WireLocalView } from "../../ipc/generated/gitOperations/GitLocalView";
import type { GitTreePage as WireTree } from "../../ipc/generated/gitOperations/GitTreePage";
import type { GitTreeDirectory as WireDirectory } from "../../ipc/generated/gitOperations/GitTreeDirectory";
import type { GitGraphPage as WirePage } from "../../ipc/generated/gitOperations/GitGraphPage";
import type { GitBranchSummary as WireSummary } from "../../ipc/generated/gitOperations/GitBranchSummary";
import type { GitSyncPreferences as WirePreferences } from "../../ipc/generated/gitOperations/GitSyncPreferences";
import type { GitSyncOptions as WireOptions } from "../../ipc/generated/gitOperations/GitSyncOptions";
import type { GitSyncResult as WireResult } from "../../ipc/generated/gitOperations/GitSyncResult";
import type { GitSearch as WireSearch } from "../../ipc/generated/gitOperations/GitSearch";
import type { GitFailure as WireFailure } from "../../ipc/generated/gitOperations/GitFailure";
import type { GitNotice as WireNotice } from "../../ipc/generated/gitOperations/GitNotice";
import type { GitSnapshot as WireSnapshot } from "../../ipc/generated/gitOperations/GitSnapshot";
import type { GitScope as WireScope } from "../../ipc/generated/gitOperations/GitScope";
import { gitOperations } from "../../ipc/gitOperations";
import { createGitOperations } from "./gitOperations";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const workspace = { id: "ws", instance: "instance" };
const revoked = { ok: false, error: "revoked" };
const stale = { ok: false, error: "stale" };
const conflict = (scope: string): GitConflictFile => ({
  scope, version: "v", index: 0, token: "grant", working: "draft",
  blocks: [{ kind: "conflict", base: "base", ours: "a", theirs: "b" }],
});
const result = (scope: string): GitScope => ({
  scope, extent: "checkout", linked: false, head: { kind: "unborn", branch: "main" },
});

const snapshot = (scope: string): GitSnapshot => ({
  scope, version: "v", head: result(scope).head, submodulesUnchecked: false, repository: null,
  changes: ["a", "b"].map((path) => ({ path, staged: ".", unstaged: ".", detail: { kind: "untracked" } })),
});

const comparison = (scope: string): GitComparison => ({
  scope, version: "v", before: null, edits: [],
  after: { path: "b", mode: null, oid: null, content: { kind: "text", text: "" } },
});

const range: GitCommitRange = { commit: "a".repeat(40), parent: null };
const branch: GitBranchTarget = { head: range.commit, base: { kind: "ref", name: "refs/heads/main", oid: "b".repeat(40) } };
const summary: GitBranchSummary = {
  scope: "first", version: "refs", target: branch, headOnly: 3, baseOnly: 1,
  mergeBase: { kind: "unique", oid: "c".repeat(40) }, shallow: false,
};
const side = { path: { bytes: [255] }, mode: 0o100644, oid: "c".repeat(40) };
const file = (scope: string): GitFile => ({
  scope, version: "refs", file: { ...side, content: { kind: "binary", size: 12 } },
});
const commitComparison = (scope: string): GitComparison => ({
  scope, version: "refs", before: null, after: file(scope).file, edits: null,
});
const changePage = (scope: string, selection: string, index = 0, next: string | null = null): GitCommitPage => ({
  scope, version: "refs", range, selection, next,
  changes: [{ index, kind: "added", score: null, before: null, after: side }],
});

function checkout(scope: string, graphVersion = "refs"): GitSnapshot {
  return {
    ...snapshot(scope),
    repository: { graphVersion, refs: [], upstream: null, ahead: null, behind: null, resolved: [], operation: { kind: "none" } },
  };
}

function folderCatalog(folderId: string, folderPath = "/private") {
  return { unavailable: [], repositories: [{ folderId, folderPath, current: true, worktrees: [] }] };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((done, fail) => { resolve = done; reject = fail; });
  return { promise, resolve, reject };
}

function activate<T>(attribute: string, value: string, run: (click: MouseEvent) => Promise<T>,
  setup?: (button: HTMLButtonElement) => void) {
  const button = document.createElement("button");
  button.dataset[attribute] = value;
  setup?.(button);
  document.body.append(button);
  let result: Promise<T> | undefined;
  try {
    button.onclick = event => { result = run(event); };
    const click = new MouseEvent("click", { bubbles: true });
    Object.defineProperty(click, "isTrusted", { value: true });
    button.dispatchEvent(click);
    if (!result) throw new Error("Missing click");
    return result;
  } finally {
    button.remove();
  }
}

function fixture(doors?: Parameters<typeof createGitOperations>[3]) {
  const root = {
    instance: workspace.instance, assignedAt: 4,
    folders: { root: { cwd: "/private", assignedAt: 4 } },
    teams: { review: { cwd: "/other", assignedAt: 8, source: null } },
  };
  const roots = new Map([[workspace.id, root]]);
  const ipc = {
    setup: vi.fn<typeof gitOperations.setup>(),
    cancelSetup: vi.fn<typeof gitOperations.cancelSetup>().mockResolvedValue(undefined),
    bind: vi.fn<typeof gitOperations.bind>().mockResolvedValue("owner"),
    revoke: vi.fn<typeof gitOperations.revoke>().mockResolvedValue(undefined),
    discover: vi.fn<typeof gitOperations.discover>().mockResolvedValue(result("first")),
    wait: vi.fn<typeof gitOperations.wait>().mockResolvedValue("changed"),
    snapshot: vi.fn<typeof gitOperations.snapshot>().mockResolvedValue(snapshot("first")),
    graph: vi.fn<typeof gitOperations.graph>(),
    graphWindow: vi.fn<typeof gitOperations.graphWindow>().mockResolvedValue(null),
    branchSummary: vi.fn<typeof gitOperations.branchSummary>(),
    syncOptions: vi.fn<typeof gitOperations.syncOptions>(),
    startSync: vi.fn<typeof gitOperations.startSync>(),
    cancelSync: vi.fn<typeof gitOperations.cancelSync>().mockResolvedValue(undefined),
    search: vi.fn<typeof gitOperations.search>(),
    tree: vi.fn<typeof gitOperations.tree>(),
    changes: vi.fn<typeof gitOperations.changes>(),
    range: vi.fn<typeof gitOperations.range>(),
    exportPatch: vi.fn<typeof gitOperations.exportPatch>(),
    compareCommit: vi.fn<typeof gitOperations.compareCommit>(),
    cancelComparison: vi.fn<typeof gitOperations.cancelComparison>().mockResolvedValue(undefined),
    file: vi.fn<typeof gitOperations.file>(),
    fileTrace: vi.fn<typeof gitOperations.fileTrace>(),
    tag: vi.fn<typeof gitOperations.tag>(),
    submodules: vi.fn<typeof gitOperations.submodules>(),
    planSubmodule: vi.fn<typeof gitOperations.planSubmodule>(),
    stashes: vi.fn<typeof gitOperations.stashes>(),
    discardPoints: vi.fn<typeof gitOperations.discardPoints>(),
    planDiscard: vi.fn<typeof gitOperations.planDiscard>(),
    exportRecovery: vi.fn<typeof gitOperations.exportRecovery>(),
    resetPoints: vi.fn<typeof gitOperations.resetPoints>(),
    planReset: vi.fn<typeof gitOperations.planReset>(),
    planStash: vi.fn<typeof gitOperations.planStash>(),
    planTag: vi.fn<typeof gitOperations.planTag>(),
    reflog: vi.fn<typeof gitOperations.reflog>(),
    planContact: vi.fn<typeof gitOperations.planContact>(),
    inspectContact: vi.fn<typeof gitOperations.inspectContact>(),
    acknowledgePush: vi.fn<typeof gitOperations.acknowledgePush>(),
    cancelContact: vi.fn<typeof gitOperations.cancelContact>(),
    planCommit: vi.fn<typeof gitOperations.planCommit>(),
    publishCommit: vi.fn<typeof gitOperations.publishCommit>(),
    cancelCommit: vi.fn<typeof gitOperations.cancelCommit>(),
    commit: vi.fn<typeof gitOperations.commit>(),
    commitRequirements: vi.fn<typeof gitOperations.commitRequirements>(),
    prepareIndex: vi.fn(), decideIndex: vi.fn(),
    review: vi.fn<typeof gitOperations.review>(),
    reviewAccess: vi.fn<typeof gitOperations.reviewAccess>(),
    reviewInputs: vi.fn<typeof gitOperations.reviewInputs>(),
    openReviewRound: vi.fn<typeof gitOperations.openReviewRound>(),
    compareReviewRound: vi.fn<typeof gitOperations.compareReviewRound>(),
    reviewRound: vi.fn<typeof gitOperations.reviewRound>(),
    compareLocal: vi.fn<typeof gitOperations.compareLocal>(),
    conflict: vi.fn<typeof gitOperations.conflict>(),
    planIntegration: vi.fn<typeof gitOperations.planIntegration>(),
    worktrees: vi.fn<typeof gitOperations.worktrees>(),
    projectWorktrees: vi.fn<typeof gitOperations.projectWorktrees>().mockResolvedValue(folderCatalog("root")),
    planWorktree: vi.fn<typeof gitOperations.planWorktree>(),
    remotes: vi.fn<typeof gitOperations.remotes>(),
    planRemote: vi.fn<typeof gitOperations.planRemote>(),
    planBranch: vi.fn<typeof gitOperations.planBranch>(),
    startPlan: vi.fn<typeof gitOperations.startPlan>(),
    applyConflict: vi.fn<typeof gitOperations.applyConflict>(),
    saveResolution: vi.fn<typeof gitOperations.saveResolution>(),
  };
  const open = createGitOperations(() => roots, ipc, undefined, doors);
  const first = open(() => true);
  return { ipc, root, roots, open, first, service: first.service };
}

describe("Git activation and scope", () => {
  it("binds a one-use export click to an observed point and sends no destination", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    ipc.discardPoints.mockResolvedValue([{ id: "p", timestamp: 1, count: 1 }]);
    ipc.exportRecovery.mockResolvedValue("KeepDeck-test");
    const save = (e: MouseEvent) => service.exportRecovery("first", "v", "discard", "p", e);
    expect(await activate("gitRecovery", "discard/p", save)).toEqual(stale);
    await service.discardPoints("first", "v");
    expect(await activate("gitRecovery", "reset/p", save)).toEqual(revoked);
    const both = await activate("gitRecovery", "discard/p", e => Promise.all([save(e), save(e)]));
    expect(both).toEqual([{ ok: true, value: "KeepDeck-test" }, revoked]);
    expect(ipc.exportRecovery).toHaveBeenCalledExactlyOnceWith(expect.any(String), "first",
      { version: "v", kind: "discard", id: "p" });
  });

  it("excludes writes during a recovery export and drops its destination when the checkout closes", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    ipc.discardPoints.mockResolvedValue([{ id: "p", timestamp: 1, count: 1 }]);
    await service.discardPoints("first", "v");
    const oid = "a".repeat(40);
    ipc.planReset.mockResolvedValue({ kind: "reset", operation: "reset", scope: "first", version: "v",
      branch: "topic", before: "b".repeat(40), after: oid, token: "soft", changes: true, mode: "soft", files: [] });
    expect((await service.planReset("first", "v", { kind: "reset", oid, mode: "soft" })).ok).toBe(true);
    const dialog = deferred<string>();
    ipc.exportRecovery.mockReturnValueOnce(dialog.promise);
    const receipt = activate("gitRecovery", "discard/p", e => service.exportRecovery("first", "v", "discard", "p", e));
    expect(await activate("gitPlan", "soft", e => service.startPlan("first", "soft", e)))
      .toEqual({ ok: false, error: "busy" });
    expect(ipc.startPlan).not.toHaveBeenCalled();
    service.close("first");
    dialog.resolve("private-copy");
    expect(await receipt).toEqual(revoked);
  });

  it("invalidates an earlier reset approval even when the new mode leaves everything unchanged", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const oid = "a".repeat(40);
    const plan = { kind: "reset", operation: "reset", scope: "first", version: "v",
      branch: "topic", before: oid, after: oid } as const;
    const index = { mode: 0o100644, oid: "c".repeat(40) };
    ipc.planReset.mockResolvedValueOnce({ ...plan, token: "hard", changes: true, mode: "hard",
      files: [{ path: "new", head: null, index, working: index, nextHead: null, nextIndex: null, nextWorking: null }] })
      .mockResolvedValueOnce({ ...plan, token: "soft", changes: false, mode: "soft", files: [] });
    for (const mode of ["hard", "soft"] as const) {
      expect((await service.planReset("first", "v", { kind: "reset", oid, mode })).ok).toBe(true);
    }
    for (const token of ["hard", "soft"]) {
      expect(await activate("gitPlan", token, e => service.startPlan("first", token, e))).toEqual(stale);
    }
    expect(ipc.startPlan).not.toHaveBeenCalled();
  });

  it("exchanges a submodule contact for a separate, one-use application token", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const selection = { path: "lib", index: "a".repeat(40), current: null, access: null };
    const endpoint = { scope: "first", version: "v", address: "https://example.invalid/lib.git" };
    ipc.planSubmodule.mockResolvedValue({ ...endpoint, token: "contact", name: "lib", direction: "fetch",
      purpose: "submodule", access: "anonymous" });
    ipc.inspectContact.mockResolvedValue({ ...endpoint, kind: "submodule", token: "apply",
      path: "lib", index: selection.index, current: null });
    ipc.startPlan.mockResolvedValue("completed");
    await service.planSubmodule("first", "v", selection);
    expect(ipc.inspectContact).not.toHaveBeenCalled();
    const start = (token: string) => activate("gitPlan", token, e => service.startPlan("first", token, e));
    expect(await start("contact")).toEqual(stale);
    await activate("gitPlan", "contact", e => service.inspectContact("first", "contact", e));
    expect(ipc.startPlan).not.toHaveBeenCalled();
    expect((await start("apply")).ok).toBe(true);
    expect(await start("apply")).toEqual(stale);
    expect(ipc.startPlan).toHaveBeenCalledExactlyOnceWith("owner", "first", { id: expect.any(String), token: "apply" });
  });

  it("rejects a late submodule checkout token even if the first stop request is lost", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const selection = { path: "lib", index: "a".repeat(40), current: null, access: null };
    const endpoint = { scope: "first", version: "v", address: "https://example.invalid/lib.git" };
    ipc.planSubmodule.mockResolvedValue({ ...endpoint, token: "contact", name: "lib", direction: "fetch",
      purpose: "submodule", access: "anonymous" });
    await service.planSubmodule("first", "v", selection);
    const arrival = deferred<Awaited<ReturnType<typeof ipc.inspectContact>>>();
    ipc.inspectContact.mockReturnValueOnce(arrival.promise);
    const pending = activate("gitPlan", "contact", e => service.inspectContact("first", "contact", e));
    ipc.cancelContact.mockRejectedValueOnce(new Error("not delivered")).mockResolvedValue(undefined);
    await expect(service.cancelContact("first", "contact")).rejects.toThrow("not delivered");
    arrival.resolve({ ...endpoint, kind: "submodule", token: "late-apply",
      path: selection.path, index: selection.index, current: selection.current });
    expect(await pending).toEqual({ ok: false, error: "remoteCancelled" });
    expect(await activate("gitPlan", "late-apply", e => service.startPlan("first", "late-apply", e))).toEqual(stale);
    await service.cancelContact("first", "contact");
    expect(ipc.cancelContact).toHaveBeenCalledTimes(2);
    expect(ipc.inspectContact).toHaveBeenCalledOnce();
    expect(ipc.startPlan).not.toHaveBeenCalled();
  });

  it("does not grant a write for a comparison that would discard remote commits", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const reference = "refs/heads/topic";
    const oid = "a".repeat(40);
    const before = "b".repeat(40);
    const purpose = { publishBranch: { branch: "topic", oid, reference } };
    ipc.planContact.mockResolvedValue({ scope: "first", token: "check", version: "v", name: "origin",
      purpose, direction: "push", access: "anonymous", address: "https://example.invalid/repo" });
    await service.planContact("first", "v", "origin", "push", "anonymous", purpose);
    ipc.inspectContact.mockResolvedValue({ scope: "first", token: "comparison", version: "v", name: "origin",
      reference, before, after: oid, history: { branch: "topic", mode: "diverged", outgoing: [], outgoingTotal: 0,
        lost: [{ oid: before, subject: "Remote only" }], lostTotal: 1 } });
    expect((await activate("gitPlan", "check", e => service.inspectContact("first", "check", e))).ok).toBe(true);
    expect(await activate("gitPlan", "comparison", e => service.startPlan("first", "comparison", e))).toEqual(stale);
    expect(ipc.startPlan).not.toHaveBeenCalled();
  });

  it("inspects an uncertain push without creating a send grant and dismisses only a matching reminder", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const id = "unconfirmed";
    const purpose = { reconcilePush: { id } };
    ipc.planContact.mockResolvedValue({ scope: "first", token: "check", version: "v", name: "origin",
      purpose, direction: "push", access: "anonymous", address: "https://example.invalid/repo" });
    await service.planContact("first", "v", "origin", "push", "anonymous", purpose);
    const value = { scope: "first", version: "v", id, observation: "unadvertised", observed: null } as const;
    ipc.inspectContact.mockResolvedValue(value);
    expect(await activate("gitPlan", "check", e => service.inspectContact("first", "check", e)))
      .toEqual({ ok: true, value });
    expect(await activate("gitPlan", "check", e => service.startPlan("first", "check", e))).toEqual(stale);
    const dismiss = (click: MouseEvent) => service.acknowledgePush("first", id, click);
    expect(await activate("gitReminder", "other", dismiss)).toEqual(revoked);
    expect(await activate("gitReminder", id, e => Promise.all([dismiss(e), dismiss(e)])))
      .toEqual([{ ok: true, value: undefined }, revoked]);
    expect(ipc.acknowledgePush).toHaveBeenCalledExactlyOnceWith("owner", "first", id);
    expect(ipc.startPlan).not.toHaveBeenCalled();
  });

  it("only exports a current change list from a matching single-use click", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    ipc.range.mockResolvedValue(changePage("first", "pair"));
    ipc.exportPatch.mockResolvedValue("cancelled");
    const choice = { kind: "direct", left: range.commit, right: "b".repeat(40) } as const;
    expect((await service.range("first", "refs", choice)).ok).toBe(true);
    expect(ipc.range).toHaveBeenCalledWith("owner", "first", { version: "refs", attempt: 1, next: null }, choice);
    const save = (click: MouseEvent) => service.exportPatch("first", "refs", "pair", click);
    expect(await save(new MouseEvent("click"))).toEqual(revoked);
    expect(await activate("gitExport", "wrong", save)).toEqual(revoked);
    const both = await activate("gitExport", "pair", e => Promise.all([save(e), save(e)]));
    expect(both).toEqual([{ ok: true, value: "cancelled" }, revoked]);
    expect(ipc.exportPatch).toHaveBeenCalledWith("owner", "first", { version: "refs", selection: "pair", attempt: 1 });
    ipc.changes.mockResolvedValue(changePage("first", "parent"));
    await service.changes("first", "refs", range);
    expect(await activate("gitExport", "pair", save)).toEqual(stale);
    expect(ipc.exportPatch).toHaveBeenCalledTimes(1);
  });

  it("checks only the approved destination and discards a late advertisement after cancellation", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const plan = { scope: "first", token: "check", version: "v", name: "origin",
      purpose: "check", direction: "fetch", access: "anonymous", address: "https://example.invalid/repo" } as const;
    ipc.planContact.mockResolvedValue(plan);
    const preview = () => service.planContact("first", "v", "origin", "fetch", "anonymous", "check");
    expect(await preview()).toEqual({ ok: true, value: plan });
    expect(ipc.planContact).toHaveBeenCalledWith("owner", "first",
      { attempt: 1, version: "v", name: "origin", purpose: "check", direction: "fetch", access: "anonymous" });
    const check = (click: MouseEvent) => service.inspectContact("first", "check", click);
    expect(await check(new MouseEvent("click"))).toEqual(revoked);
    expect(await activate("gitPlan", "other", check)).toEqual(revoked);
    expect(await activate("gitPlan", "check", e => service.startPlan("first", "check", e))).toEqual(stale);
    expect(await activate("gitPlan", "check", e => service.publishCommit("first", "check", e))).toEqual(stale);
    expect(ipc.inspectContact).not.toHaveBeenCalled();
    const empty = { scope: "first", version: "v", branches: 0, tags: 0 };
    const arrival = deferred<typeof empty>();
    ipc.inspectContact.mockReturnValueOnce(arrival.promise).mockResolvedValue(empty);
    const pending = activate("gitPlan", "check", check);
    expect(await activate("gitPlan", "check", check)).toEqual(stale);
    await service.cancelContact("first", "other");
    await service.cancelContact("first", "check");
    expect(ipc.cancelContact).toHaveBeenCalledExactlyOnceWith("owner", "first", "check");
    expect(ipc.inspectContact).toHaveBeenCalledExactlyOnceWith("owner", "first", "check");
    ipc.planContact.mockResolvedValue({ ...plan, token: "retry" });
    await preview();
    arrival.resolve(empty);
    expect(await pending).toEqual(stale);
    expect(await activate("gitPlan", "retry", e => service.inspectContact("first", "retry", e)))
      .toEqual({ ok: true, value: empty });
  });

  it.each(["retry", "rediscover", "revoke"] as const)("retires contact consent despite a lost cancel request on %s", async mode => {
    const { ipc, service, first } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    ipc.planContact.mockResolvedValue({ scope: "first", token: "check", version: "v", name: "origin",
      purpose: "check", direction: "fetch", access: "anonymous", address: "https://example.invalid/repo" });
    await service.planContact("first", "v", "origin", "fetch", "anonymous", "check");
    const empty = { scope: "first", version: "v", branches: 0, tags: 0 };
    const arrival = deferred<typeof empty>();
    ipc.inspectContact.mockReturnValueOnce(arrival.promise);
    const inspect = () => activate("gitPlan", "check", click => service.inspectContact("first", "check", click));
    const pending = inspect();
    ipc.cancelContact.mockRejectedValueOnce(new Error("not delivered")).mockResolvedValue(undefined);
    const cancel = () => service.cancelContact("first", "check");
    await expect(cancel()).rejects.toThrow("not delivered");
    expect(await inspect()).toEqual(stale);
    if (mode === "rediscover") await service.discover(workspace);
    if (mode === "revoke") first.revoke();
    await Promise.all([cancel(), cancel()]);
    await cancel();
    expect(ipc.cancelContact).toHaveBeenCalledTimes(mode === "retry" ? 2 : 1);
    expect(ipc.inspectContact).toHaveBeenCalledOnce();
    arrival.resolve(empty);
    expect(await pending).toEqual(mode === "retry" ? { ok: false, error: "remoteCancelled" } : revoked);
  });

  it("requires a second distinct approval for the local tracking transaction and releases it on cancel", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const plan = { scope: "first", token: "read", version: "v", name: "origin", purpose: "fetch",
      direction: "fetch", access: "anonymous", address: "https://example.invalid/repo" } as const;
    ipc.planContact.mockResolvedValue(plan);
    const change = { reference: "refs/remotes/origin/main", old: null, new: "b".repeat(40) };
    ipc.inspectContact.mockResolvedValue({ scope: "first", version: "v", token: "publish", name: "origin",
      heads: 1, prune: false, changes: [change] });
    ipc.startPlan.mockResolvedValue("completed");
    const start = (token: string) => activate("gitPlan", token, e => service.startPlan("first", token, e));
    const receive = async () => {
      await service.planContact("first", "v", "origin", "fetch", "anonymous", "fetch");
      await activate("gitPlan", "read", e => service.inspectContact("first", "read", e));
    };
    await receive();
    expect(await start("read")).toEqual(stale);
    await service.cancelContact("first", "read");
    expect(await start("publish")).toEqual(stale);
    expect(ipc.startPlan).not.toHaveBeenCalled();
    await receive();
    expect(await start("publish")).toMatchObject({ ok: true, value: "completed" });
    expect(await start("publish")).toEqual(stale);
    expect(ipc.startPlan).toHaveBeenCalledOnce();
  });

  it("never reuses inspection consent to publish a remote tag or repeat an uncertain push", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const purpose = { publishTag: { name: "v1", oid: "c".repeat(40) } };
    ipc.planContact.mockResolvedValue({ scope: "first", token: "read", version: "v", name: "origin",
      purpose, direction: "push", access: "sshAgent", address: "ssh://example.invalid/repo" });
    ipc.inspectContact.mockResolvedValue({ scope: "first", version: "v", token: "send", name: "origin",
      reference: "refs/tags/v1", before: null, after: purpose.publishTag.oid });
    ipc.startPlan.mockResolvedValue("unknown");
    const start = (token: string) => activate("gitPlan", token, e => service.startPlan("first", token, e));
    await service.planContact("first", "v", "origin", "push", "sshAgent", purpose);
    await activate("gitPlan", "read", e => service.inspectContact("first", "read", e));
    expect(await start("read")).toEqual(stale);
    expect(ipc.startPlan).not.toHaveBeenCalled();
    expect(await start("send")).toMatchObject({ ok: true, value: "unknown" });
    expect(await start("send")).toEqual(stale);
    expect(ipc.startPlan).toHaveBeenCalledOnce();
  });

  it("binds an amend to its own single click and cancels only the active publication", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const plan = { scope: "first", token: "amend", version: "v", tree: "tree", fingerprint: null,
      amend: { replaced: "old", parents: [], published: false } };
    ipc.planCommit.mockResolvedValue(plan);
    expect(await service.planCommit("first", "v", "New subject", true, null)).toEqual({ ok: true, value: plan });
    expect(await activate("gitPlan", "amend", e => service.startPlan("first", "amend", e))).toEqual(stale);
    const submit = (click: MouseEvent) => service.publishCommit("first", "amend", click);
    expect(await submit(new MouseEvent("click"))).toEqual(revoked);
    const publication = deferred<{ kind: "committed"; oid: string }>();
    ipc.publishCommit.mockReturnValue(publication.promise);
    const pending = activate("gitPlan", "amend", submit);
    await service.cancelCommit("first", "other");
    await service.cancelCommit("first", "amend");
    expect(ipc.cancelCommit).toHaveBeenCalledExactlyOnceWith("owner", "first", "amend");
    publication.resolve({ kind: "committed", oid: "new" });
    expect(await pending).toMatchObject({ ok: true, value: { kind: "committed", oid: "new" } });
    expect(await activate("gitPlan", "amend", submit)).toEqual(stale);
    expect(ipc.publishCommit).toHaveBeenCalledExactlyOnceWith("owner", "first", { id: expect.any(String), token: "amend" });
    expect(ipc.startPlan).not.toHaveBeenCalled();
  });

  it("confines worktree plans to one child of the freshly picked parent and retires old grants", async () => {
    const pickParent = vi.fn().mockResolvedValueOnce("/tmp").mockResolvedValueOnce(null);
    const { ipc, service } = fixture({ pickParent });
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const action = { kind: "detach", path: "/tmp/test", commit: range.commit } as const;
    const plan = (path: string) => service.planWorktree("first", "v", { ...action, path });
    const deny = { ok: false, error: "worktreeDestination" };
    const pick = (event: MouseEvent) => service.pickWorktreeParent("first", event);
    expect(await plan(action.path)).toEqual(deny);
    expect(await activate("gitOpen", "id", pick)).toEqual(revoked);
    expect(await activate("gitParent", "", pick)).toEqual({ ok: true, value: "/tmp" });
    for (const path of ["/tmp", "/tmp/", "/tmp/a/b", "/tmp/..", "/tmp/.", "/tmp2/test", "/tmp/a\0b"]) {
      expect(await plan(path)).toEqual(deny);
    }
    expect(ipc.planWorktree).not.toHaveBeenCalled();
    ipc.planWorktree.mockResolvedValue({ kind: "worktree", scope: "first", version: "v", token: "once",
      action, head: range.commit, path: action.path, branch: null });
    expect(await plan(action.path)).toMatchObject({ ok: true });
    expect(await activate("gitParent", "", pick)).toEqual({ ok: true, value: null });
    expect(await activate("gitPlan", "once", e => service.startPlan("first", "once", e))).toEqual(stale);
    expect(await plan(action.path)).toEqual(deny);
    expect(ipc.startPlan).not.toHaveBeenCalled();
  });

  it.each([false, true])("opens a registered worktree of the project's folder with catalog loading=%s", async (loading) => {
    const onReviewScope = vi.fn(() => vi.fn());
    const { service, ipc } = fixture({ pickParent: vi.fn(), onReviewScope });
    await service.discover(workspace);
    const row = { path: "/external", id: "one", registration: "registered", branch: null, head: range.commit,
      main: false, bare: false, prunable: false, locked: false };
    ipc.worktrees.mockResolvedValue([row]);
    const rows = await service.worktrees("first");
    if (!rows.ok) throw new Error(rows.error);
    rows.value[0].path = "/replaced";
    rows.value[0].registration = "replacement";
    const run = (event: MouseEvent) => service.openWorktree("first", row.id, event);
    expect(await activate("gitOpen", "other", run)).toEqual(revoked);
    expect(ipc.projectWorktrees).not.toHaveBeenCalled();
    const catalog = folderCatalog("root");
    const read = deferred<typeof catalog>();
    ipc.projectWorktrees.mockResolvedValue(catalog);
    if (loading) ipc.projectWorktrees.mockReturnValueOnce(read.promise);
    const loadCatalog = service.projectWorktrees;
    if (!loadCatalog) throw new Error("Missing project catalog operation");
    const visibleCatalog = loading ? loadCatalog("first") : undefined;
    const linked = { ...result("linked"), linked: true, checkoutId: "linked" };
    ipc.discover.mockImplementationOnce((_owner, target) =>
      target.folderId === "root" ? Promise.resolve(linked) : Promise.reject("revoked"));
    const opening = activate("gitOpen", row.id, run);
    if (visibleCatalog) {
      expect(await loadCatalog("other")).toEqual(revoked);
      read.resolve(catalog);
      expect(await visibleCatalog).toEqual({ ok: true, value: catalog });
    }
    expect(await opening).toMatchObject({
      ok: true, selection: { scope: linked, worktree: { path: "/external" } },
    });
    expect(ipc.projectWorktrees).toHaveBeenCalledExactlyOnceWith("owner", "first");
    expect(ipc.discover).toHaveBeenLastCalledWith("owner", {
      workspace: workspace.id, instance: workspace.instance, assignedAt: 4, team: null, folderId: "root",
      linked: { path: "/external", registration: "registered" },
    }, 2);
    expect(await service.snapshot("first")).toEqual(revoked);
    ipc.snapshot.mockResolvedValueOnce(checkout("linked"));
    expect(await service.snapshot("linked")).toEqual({ ok: true, value: checkout("linked") });
    expect(onReviewScope).toHaveBeenCalledOnce();
    expect(onReviewScope.mock.results[0].value).toHaveBeenCalledOnce();
  });

  it("answers for a project only through its single folder, and ends with that folder's stay", async () => {
    const { service, ipc, root } = fixture();
    await service.discover(workspace);
    root.folders.root = { cwd: "/private", assignedAt: 5 };
    expect(await service.snapshot("first")).toEqual(revoked);
    for (const folders of [{}, { ...root.folders, other: { cwd: "/second", assignedAt: 6 } }]) {
      Object.assign(root, { folders });
      expect(await service.discover(workspace)).toEqual(revoked);
    }
    expect(ipc.discover).toHaveBeenCalledOnce();
  });

  it("keeps the active checkout if a local worktree's project source is missing or the click is cancelled", async () => {
    const { service, ipc } = fixture();
    await service.discover(workspace);
    ipc.worktrees.mockResolvedValue([{ path: "/linked", id: "linked", registration: "registered", branch: null,
      head: range.commit, main: false, bare: false, prunable: false, locked: false }]);
    await service.worktrees("first");
    ipc.projectWorktrees.mockResolvedValueOnce({ unavailable: ["/private"], repositories: [] });
    const open = (signal?: AbortSignal) =>
      activate("gitOpen", "linked", event => service.openWorktree("first", "linked", event, signal));
    expect(await open()).toEqual({ ok: false, error: "unavailable" });
    const read = deferred<Awaited<ReturnType<typeof ipc.projectWorktrees>>>();
    ipc.projectWorktrees.mockReturnValueOnce(read.promise);
    const controller = new AbortController();
    const opening = open(controller.signal);
    expect(ipc.projectWorktrees).toHaveBeenCalledTimes(2);
    controller.abort();
    read.resolve(folderCatalog("root"));
    expect(await opening).toEqual(revoked);
    expect(ipc.discover).toHaveBeenCalledOnce();
    expect(await service.snapshot("first")).toEqual({ ok: true, value: snapshot("first") });
  });

  it("restores only the identical checkout under a fresh scope when a linked selection is refused", async () => {
    const { service, ipc } = fixture();
    ipc.discover.mockResolvedValueOnce({ ...result("first"), checkoutId: "A" });
    await service.discover(workspace);
    ipc.worktrees.mockResolvedValue([{ path: "/linked", id: "linked", registration: "registered", branch: null,
      head: range.commit, main: false, bare: false, prunable: false, locked: true }]);
    await service.worktrees("first");
    const open = (scope: string) => activate("gitOpen", "linked", event => service.openWorktree(scope, "linked", event));
    const restored = { ...result("restored"), checkoutId: "A" };
    ipc.discover.mockRejectedValueOnce("changed").mockResolvedValueOnce(restored);
    expect(await open("first")).toMatchObject({ ok: false, error: "changed", selection: { scope: restored } });
    expect(await service.snapshot("first")).toEqual(revoked);
    ipc.snapshot.mockResolvedValueOnce(checkout("restored"));
    expect(await service.snapshot("restored")).toEqual({ ok: true, value: checkout("restored") });

    await service.worktrees("restored");
    ipc.discover.mockRejectedValueOnce("changed").mockResolvedValueOnce({ ...result("replacement"), checkoutId: "new A" });
    expect(await open("restored")).toEqual({ ok: false, error: "changed", selection: null });
    expect(await service.snapshot("restored")).toEqual(revoked);
    expect(await service.snapshot("replacement")).toEqual(revoked);
  });

  it.each(["catalog", "discovery"] as const)("keeps the newer checkout when a pending %s finishes late", async stage => {
    const { service, ipc } = fixture();
    ipc.discover.mockResolvedValueOnce({ ...result("first"), checkoutId: "A" });
    await service.discover(workspace);
    ipc.worktrees.mockResolvedValue([{ path: "/linked", id: "linked", registration: "registered", branch: null,
      head: range.commit, main: false, bare: false, prunable: false, locked: false }]);
    await service.worktrees("first");
    const attempted = deferred<void>();
    const opening = deferred<GitScope>();
    const catalog = deferred<Awaited<ReturnType<typeof ipc.projectWorktrees>>>();
    if (stage === "catalog") {
      ipc.projectWorktrees.mockImplementationOnce(() => {
        attempted.resolve();
        return catalog.promise;
      });
    } else {
      ipc.discover.mockImplementationOnce(() => {
        attempted.resolve();
        return opening.promise;
      });
    }
    ipc.discover.mockResolvedValueOnce({ ...result("review"), checkoutId: "C" });
    const pending = activate("gitOpen", "linked", event => service.openWorktree("first", "linked", event));
    await attempted.promise;
    await service.discover(workspace, "review");
    if (stage === "catalog") {
      catalog.resolve(folderCatalog("root"));
      expect(await pending).toEqual(revoked);
      expect(ipc.discover).toHaveBeenCalledTimes(2);
    } else {
      opening.reject("changed");
      expect(await pending).toEqual({ ...revoked, selection: null });
      expect(ipc.discover).toHaveBeenCalledTimes(3);
    }
    ipc.snapshot.mockResolvedValueOnce(checkout("review"));
    expect(await service.snapshot("review")).toEqual({ ok: true, value: checkout("review") });
  });

  it("uses a vacant project's inventory to open an attached checkout without giving the plain folder Git access", async () => {
    const { service, ipc, root } = fixture();
    Object.assign(root, { teams: {}, folders: { root: { cwd: "/private", assignedAt: 4 }, k0: { cwd: "/k0", assignedAt: 5 } } });
    // Two folders and no team: the project alone opens neither.
    expect(await service.discover(workspace)).toEqual(revoked);
    expect(ipc.discover).not.toHaveBeenCalled();
    const place = (id: string, assignedAt: number) => JSON.stringify({ instance: workspace.instance, at: { kind: "folder", id, assignedAt } });
    expect(service.folder?.(workspace, place("k0", 4))).toBeNull();
    ipc.discover.mockRejectedValueOnce("notCheckout");
    const discovery = await service.folder?.(workspace, place("root", 4))?.reopen(new AbortController().signal);
    expect(ipc.discover.mock.lastCall?.slice(1)).toEqual([expect.objectContaining({ folderId: "root" }), 1, "/private"]);
    const scope = discovery && !discovery.ok && discovery.setup?.projectScope;
    if (!scope) throw new Error("Missing vacant project catalog");
    expect(await service.snapshot(scope)).toEqual(revoked);
    ipc.projectWorktrees.mockResolvedValue({ unavailable: [], repositories: [{
      folderId: "k0", folderPath: "/k0", current: false, worktrees: [{
        path: "/k0", head: range.commit, branch: "main", available: true, main: true,
        locked: false, workspace: false, teams: [],
      }],
    }] });
    if (!service.projectWorktrees) throw new Error("Missing project catalog operation");
    const catalog = await service.projectWorktrees(scope);
    const openId = catalog.ok && catalog.value.repositories[0].worktrees[0].openId;
    if (!openId) throw new Error("Missing attached folder choice");
    expect(ipc.projectWorktrees).toHaveBeenCalledExactlyOnceWith("owner", "", 1);
    ipc.discover.mockResolvedValueOnce({ ...result("k0"), checkoutId: "k0" });
    expect(await activate("gitOpen", openId, event => service.openWorktree(scope, openId, event)))
      .toMatchObject({ ok: true, selection: { scope: { scope: "k0" }, worktree: { path: "/k0" } } });
    expect(ipc.discover).toHaveBeenLastCalledWith("owner", {
      workspace: workspace.id, instance: workspace.instance, assignedAt: 4, team: null, folderId: "k0",
    }, 2, "/k0");
  });

  it.each([
    ["the main tree", "main", "/k0", false], ["the linked tree", "debug", "/k0-debug", false],
    ["the main tree", "main", "/k0", true], ["the linked tree", "debug", "/k0-debug", true],
  ] as const)("opens both attached trees of one repository listed through %s (%s %s, current %s)", async (_, folderId, folderPath, current) => {
    const { service, ipc, root } = fixture();
    const list = service.projectWorktrees;
    if (!list) throw new Error("Missing project catalog operation");
    Object.assign(root, { folders: {
      main: { cwd: "/k0", assignedAt: 5 }, debug: { cwd: "/k0-debug", assignedAt: 6 },
    } });
    const main = { path: "/k0", head: range.commit, branch: "main", main: true, locked: false };
    const linked = { ...main, path: "/k0-debug", branch: "debug", main: false, registration: "registered" };
    ipc.projectWorktrees.mockImplementation(async () => ({ unavailable: [], repositories: [{
      folderId, folderPath, current,
      worktrees: current ? [] : [main, linked].map(row => ({ ...row, available: true, workspace: true, teams: [] })),
    }] }));
    ipc.worktrees.mockResolvedValue([main, linked].map(row => ({ ...row, id: row.path, bare: false, prunable: false })));
    async function choose(path: string) {
      const opened = await service.discover(workspace, "review");
      if (!opened.ok) throw new Error(opened.error);
      const { scope } = opened.value;
      await service.worktrees(scope);
      const catalog = await list?.(scope);
      const id = current ? path : catalog?.ok && catalog.value.repositories[0].worktrees.find(row => row.path === path)?.openId;
      if (!id) return undefined;
      return activate("gitOpen", id, event => service.openWorktree(scope, id, event));
    }

    expect(await choose("/k0-debug")).toMatchObject({ ok: true, selection: { worktree: { path: "/k0-debug" } } });
    expect(ipc.discover.mock.lastCall?.[1]).toMatchObject({ folderId, linked: { path: "/k0-debug", registration: "registered" } });
    expect(await choose("/k0")).toMatchObject({ ok: true, selection: { worktree: { path: "/k0" } } });
    expect(ipc.discover).toHaveBeenLastCalledWith("owner", {
      workspace: workspace.id, instance: workspace.instance, assignedAt: 4, team: null, folderId: "main",
    }, expect.any(Number), "/k0");

    // The neighbour shares the repository, not the right to this folder.
    Object.assign(root, { folders: { debug: { cwd: "/k0-debug", assignedAt: 6 } } });
    expect(await service.snapshot("first")).toEqual(revoked);
    ipc.discover.mockClear();
    expect(await choose("/k0")).toEqual(current ? stale : undefined);
    expect(ipc.discover).toHaveBeenCalledOnce();
  });

  it("supersedes a pending submodule list and retires it on snapshot replacement", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const first = deferred<Awaited<ReturnType<typeof ipc.submodules>>>();
    const latest = deferred<Awaited<ReturnType<typeof ipc.submodules>>>();
    ipc.submodules.mockReturnValueOnce(first.promise).mockReturnValueOnce(latest.promise);
    const old = service.submodules("first", "v");
    const reopened = service.submodules("first", "v");
    expect(ipc.submodules).toHaveBeenCalledTimes(2);
    first.reject("changed");
    expect(await old).toEqual(stale);
    ipc.snapshot.mockResolvedValue({ ...checkout("first"), version: "next" });
    await service.snapshot("first");
    latest.resolve([]);
    expect(await reopened).toEqual(stale);
    expect(await service.submodules("first", "v")).toEqual(stale);
    expect(ipc.submodules).toHaveBeenCalledTimes(2);
  });

  it("reopens the same tag while its first read is pending and ignores late invalidation", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const first = deferred<Awaited<ReturnType<typeof ipc.tag>>>();
    const tag = { name: "release", commit: "a".repeat(40), oid: "b".repeat(40), message: "notes" };
    ipc.tag.mockReturnValueOnce(first.promise).mockResolvedValue(tag);
    const read = () => service.tag("first", "status", tag.name);
    const old = read();
    expect(await read()).toEqual({ ok: true, value: tag });
    first.reject("changed");
    expect(await old).toEqual(stale);
    expect(await read()).toEqual({ ok: true, value: tag });
  });

  it("reopens Stash while the old list is pending and ignores a late failure", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const first = deferred<Awaited<ReturnType<typeof ipc.stashes>>>();
    const latest = deferred<Awaited<ReturnType<typeof ipc.stashes>>>();
    ipc.stashes.mockReturnValueOnce(first.promise).mockReturnValueOnce(latest.promise);
    const old = service.stashes("first", "status");
    const reopened = service.stashes("first", "status");
    expect(ipc.stashes).toHaveBeenCalledTimes(2);
    first.reject("changed");
    expect(await old).toEqual(stale);
    latest.resolve([]);
    expect(await reopened).toEqual({ ok: true, value: [] });
  });

  it("supersedes HEAD and remounted branch reflog reads without losing the latest reply", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const head = deferred<Awaited<ReturnType<typeof ipc.reflog>>>();
    const branch = deferred<Awaited<ReturnType<typeof ipc.reflog>>>();
    const latest = deferred<Awaited<ReturnType<typeof ipc.reflog>>>();
    ipc.reflog.mockReturnValueOnce(head.promise).mockReturnValueOnce(branch.promise).mockReturnValueOnce(latest.promise);
    const reference = "refs/heads/topic";
    const old = service.reflog("first", null);
    const first = service.reflog("first", reference);
    const remount = service.reflog("first", reference);
    expect(ipc.reflog.mock.calls).toEqual([
      ["owner", "first", null], ["owner", "first", reference], ["owner", "first", reference],
    ]);
    branch.reject("stale");
    expect(await first).toEqual(stale);
    const page = { entries: [], truncated: false };
    latest.resolve(page);
    expect(await remount).toEqual({ ok: true, value: page });
    head.resolve({ entries: [], truncated: true });
    expect(await old).toEqual(stale);
    ipc.reflog.mockRejectedValueOnce("unavailable").mockResolvedValueOnce(page);
    expect(await service.reflog("first", reference)).toEqual({ ok: false, error: "unavailable" });
    expect(await service.reflog("first", reference)).toEqual({ ok: true, value: page });
  });

  it("discards remote settings and plans when the checkout assignment changes", async () => {
    const { ipc, service, root } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const rows = deferred<Awaited<ReturnType<typeof ipc.remotes>>>();
    const plan = deferred<Awaited<ReturnType<typeof ipc.planRemote>>>();
    ipc.remotes.mockReturnValue(rows.promise);
    ipc.planRemote.mockReturnValue(plan.promise);
    const read = service.remotes("first");
    const action = { kind: "remove", name: "origin" } as const;
    const preview = service.planRemote("first", "v", action);
    root.assignedAt++;
    rows.resolve([{ name: "origin", url: "https://example.invalid/team/project", push: null }]);
    plan.resolve({ scope: "first", version: "v", kind: "remote", action, oldUrl: null, oldPush: null,
      branches: [], refs: [], token: "expired" });
    expect(await read).toEqual(revoked);
    expect(await preview).toEqual(revoked);
    expect(ipc.startPlan).not.toHaveBeenCalled();
  });

  it("refuses a draft token and grants a reviewed rewrite of a current ancestor only once", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const steps = [{ oid: "a".repeat(40), action: "edit" as const, message: "New message" }];
    const base = { scope: "first", version: "v", kind: "rebase", relation: "current", head: "head", branch: "main",
      target: "base", reference: null, commits: [], published: false } as const;
    ipc.planIntegration.mockResolvedValueOnce({ ...base, commits: [], token: "ordinary" })
      .mockResolvedValueOnce({ ...base, commits: [], token: "draft", rewrite: { steps, groups: [], needsMessage: true } })
      .mockResolvedValueOnce({ ...base, commits: [], token: "review", rewrite: { steps,
        groups: [{ members: ["a".repeat(40)], message: "New message" }] } });
    const confirm = (token: string) => activate("gitPlan", token, click => service.startPlan("first", token, click));
    await service.planIntegration("first", "v", "rebase", "base", null);
    expect(await confirm("ordinary")).toEqual(stale);
    await service.planIntegration("first", "v", "rebase", "base", null, { kind: "plan", steps: null });
    expect(await confirm("draft")).toEqual(stale);
    expect(ipc.startPlan).not.toHaveBeenCalled();
    const rewrite = { kind: "plan" as const, steps };
    await service.planIntegration("first", "v", "rebase", "base", null, rewrite);
    expect(ipc.planIntegration).toHaveBeenLastCalledWith("owner", "first",
      { version: "v", kind: "rebase", target: "base", reference: null, attempt: 3, rewrite });
    ipc.startPlan.mockResolvedValue("paused");
    expect(await confirm("review")).toMatchObject({ ok: true, value: "paused" });
    expect(await confirm("review")).toEqual(stale);
    expect(ipc.startPlan).toHaveBeenCalledExactlyOnceWith("owner", "first", { id: expect.any(String), token: "review" });
  });

  it("passes the exact continuation and consumes its approval once", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    ipc.planIntegration.mockResolvedValueOnce({ scope: "first", version: "v", kind: "rebase", relation: "current",
      head: "head", branch: "main", target: "base", reference: null, commits: [], published: false,
      token: "continue", rewrite: { steps: [], groups: [], resume: { id: "paused", abort: false, group: 1, stamp: "verified" } } });
    const confirm = (token: string) => activate("gitPlan", token, click => service.startPlan("first", token, click));
    const resume = { kind: "resume" as const, id: "paused", message: "New message", abort: false };
    await service.planIntegration("first", "v", "rebase", "base", null, resume);
    expect(ipc.planIntegration).toHaveBeenLastCalledWith("owner", "first", expect.objectContaining({ rewrite: resume }));
    ipc.startPlan.mockResolvedValue("paused");
    expect(await confirm("continue")).toMatchObject({ ok: true, value: "paused" });
    expect(await confirm("continue")).toEqual(stale);
    expect(ipc.startPlan).toHaveBeenCalledExactlyOnceWith("owner", "first", { id: expect.any(String), token: "continue" });
  });

  it("binds clearing an interruption to one receipt and one confirmation", async () => {
    const { ipc, service } = fixture();
    const current = checkout("first");
    const repository = current.repository;
    if (!repository) throw new Error("Missing test repository");
    const review = async (id: string) => {
      const status = { kind: "recoverable" as const, id };
      ipc.snapshot.mockResolvedValue({ ...current, repository: { ...repository, operation: { kind: "rewrite", status } } });
      await service.snapshot("first");
      ipc.planIntegration.mockResolvedValue({ scope: "first", version: "v", kind: "rebase", relation: "current",
        head: "head", branch: "main", target: "head", reference: null, commits: [], published: false, token: id,
        rewrite: { steps: [], groups: [], acknowledge: id } });
      await service.planIntegration("first", "v", "rebase", "head", null, { kind: "acknowledge", id });
    };
    await service.discover(workspace);
    const confirm = (token: string) => activate("gitPlan", token, click => service.startPlan("first", token, click));
    await review("old");
    await review("new");
    expect(await confirm("old")).toEqual(stale);
    ipc.startPlan.mockResolvedValue("completed");
    expect(await confirm("new")).toMatchObject({ ok: true, value: "completed" });
    expect(await confirm("new")).toEqual(stale);
    expect(ipc.startPlan).toHaveBeenCalledOnce();
  });

  it.each([true, false])("retires a rewrite token when the pause changes at the same version (abort %s)", async abort => {
    const { ipc, service } = fixture();
    const current = checkout("first");
    const repository = current.repository;
    if (!repository) throw new Error("Missing test repository");
    const paused = { kind: "paused", id: "paused", branch: "main", target: "base", group: 1, total: 2,
      oid: "original", message: "Edit", conflict: false, blocked: false, canAbort: true, canContinue: true } as const;
    const refresh = async (changed: boolean) => {
      const status = !changed ? paused : abort ? { ...paused, canAbort: false } : { kind: "unknown" as const };
      ipc.snapshot.mockResolvedValue({ ...current, head: { kind: "detached", oid: "base" },
        repository: { ...repository, operation: { kind: "rewrite", status } } });
      await service.snapshot("first");
    };
    await service.discover(workspace);
    await refresh(false);
    ipc.planIntegration.mockResolvedValue({ scope: "first", version: "v", kind: "rebase", relation: "current",
      head: "original", branch: "main", target: "base", reference: null, commits: [], published: false, token: "old",
      rewrite: { steps: [], groups: [], resume: { id: paused.id, group: 1, stamp: "previous", abort } } });
    const request = { kind: "resume" as const, id: paused.id, message: null, abort };
    expect((await service.planIntegration("first", "v", "rebase", "base", null, request)).ok).toBe(true);
    await refresh(true);
    expect(await activate("gitPlan", "old", click => service.startPlan("first", "old", click))).toEqual(stale);
    expect(ipc.startPlan).not.toHaveBeenCalled();
  });

  it("confirms a merge cherry-pick and revert once for the exact mainline through v2", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const parent = "b".repeat(40);
    const target = "a".repeat(40);
    const common = { scope: "first", version: "v", target, head: "head", branch: "main", reference: null,
      published: false, relation: "single" as const, commits: [{ oid: target, subject: "Merge" }], mainline: parent };
    ipc.planIntegration.mockResolvedValueOnce({ ...common, kind: "cherryPick", token: "pick" })
      .mockResolvedValueOnce({ ...common, kind: "revert", token: "revert" });
    const confirm = (token: string) => activate("gitPlan", token, click => service.startPlan("first", token, click));
    await service.planIntegration("first", "v", "cherryPick", target, null, undefined, parent);
    expect(ipc.planIntegration).toHaveBeenLastCalledWith("owner", "first",
      { version: "v", kind: "cherryPick", target, reference: null, attempt: 1, mainline: parent });
    ipc.startPlan.mockResolvedValue("completed");
    expect(await confirm("pick")).toMatchObject({ ok: true, value: "completed" });
    expect(await confirm("pick")).toEqual(stale);
    expect(ipc.startPlan).toHaveBeenCalledExactlyOnceWith("owner", "first", { id: expect.any(String), token: "pick" });
    await service.planIntegration("first", "v", "revert", target, null, undefined, parent);
    expect(ipc.planIntegration).toHaveBeenLastCalledWith("owner", "first",
      { version: "v", kind: "revert", target, reference: null, attempt: 2, mainline: parent });
    ipc.startPlan.mockResolvedValue("empty");
    expect(await confirm("revert")).toMatchObject({ ok: true, value: "empty" });
    expect(ipc.startPlan).toHaveBeenCalledTimes(2);
    expect(ipc.startPlan).toHaveBeenLastCalledWith("owner", "first", { id: expect.any(String), token: "revert" });
  });

  it("forwards the worktree ID only for a current branch refusal", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const plan = () => service.planBranch("first", "v", { kind: "rename", name: "new" }, "tip", "refs/heads/topic");
    ipc.planBranch.mockRejectedValueOnce({ occupied: "linked" }).mockRejectedValueOnce({ occupied: null })
      .mockRejectedValueOnce("branchOccupied");
    expect(await plan()).toEqual({ ok: false, error: "branchOccupied", occupied: "linked" });
    expect(await plan()).toEqual({ ok: false, error: "branchOccupied", occupied: null });
    expect(await plan()).toEqual({ ok: false, error: "branchOccupied" });
    expect(ipc.startPlan).not.toHaveBeenCalled();
  });

  it("shares one confirmation between branch and integration plans and checks the button token", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const common = { scope: "first", version: "v", head: "base", branch: "main", target: "tip", reference: "refs/heads/dev" };
    const action = { kind: "create", name: "review" } as const;
    ipc.planIntegration.mockResolvedValue({ ...common, kind: "merge", token: "old", relation: "fastForward", commits: [], published: false });
    ipc.planBranch.mockResolvedValue({ ...common, kind: "branch", token: "new", action });
    ipc.startPlan.mockResolvedValue("completed");
    await service.planIntegration("first", "v", "merge", common.target, common.reference);
    await service.planBranch("first", "v", action, common.target, common.reference);
    expect(ipc.planBranch).toHaveBeenCalledWith("owner", "first",
      { version: "v", attempt: 2, action, target: common.target, reference: common.reference });
    const button = document.createElement("button");
    document.body.append(button);
    function confirm(token: string) {
      const click = new MouseEvent("click", { bubbles: true });
      Object.defineProperty(click, "isTrusted", { value: true });
      let result: ReturnType<typeof service.startPlan> | undefined;
      button.onclick = event => { result = service.startPlan("first", token, event); };
      button.dispatchEvent(click);
      return result;
    }
    try {
      button.dataset.gitPlan = "old";
      expect(await confirm("new")).toEqual(revoked);
      expect(await confirm("old")).toEqual(stale);
      button.dataset.gitPlan = "new";
      expect(await confirm("new")).toMatchObject({ ok: true, value: "completed" });
      expect(await confirm("new")).toEqual(stale);
      expect(ipc.startPlan).toHaveBeenCalledExactlyOnceWith("owner", "first", { id: expect.any(String), token: "new" });
    } finally {
      button.remove();
    }
  });

  it("only accepts the latest conflict for the selected checkout, snapshot and row", async () => {
    const { ipc, service, root } = fixture();
    await service.discover(workspace);
    await service.snapshot("first");
    const read = () => service.conflict("first", "v", 0);
    expect(await read()).toEqual({ ok: false, error: "notCheckout" });
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.snapshot("first");
    expect(await service.conflict("first", "refs", 0)).toEqual(stale);
    expect(await service.conflict("first", "v", 2)).toEqual(stale);
    expect(ipc.conflict).not.toHaveBeenCalled();
    const old = deferred<GitConflictFile>();
    const late = deferred<GitConflictFile>();
    const file = conflict("first");
    ipc.conflict.mockReturnValueOnce(old.promise)
      .mockResolvedValueOnce(file)
      .mockResolvedValueOnce({ ...file, index: 1 })
      .mockRejectedValueOnce("resolutionTooLarge")
      .mockReturnValueOnce(late.promise);
    const first = read();
    expect(await read()).toEqual({ ok: true, value: file });
    old.resolve(file);
    expect(await first).toEqual(stale);
    expect(await read()).toEqual(stale);
    expect(await read()).toEqual({ ok: false, error: "resolutionTooLarge" });
    const pending = read();
    root.assignedAt++;
    late.resolve(file);
    expect(await pending).toEqual(revoked);
  });

  it("consumes the resolution token on dispatch even if the reply is lost", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    ipc.conflict.mockResolvedValue(conflict("first"));
    ipc.saveResolution.mockRejectedValue(new Error("lost reply"));
    await service.discover(workspace);
    await service.snapshot("first");
    await service.conflict("first", "v", 0);
    const button = document.createElement("button");
    document.body.append(button);
    function save(text = "draft") {
      const click = new MouseEvent("click", { bubbles: true });
      Object.defineProperty(click, "isTrusted", { value: true });
      let reply: ReturnType<typeof service.saveResolution> | undefined;
      button.onclick = event => { reply = service.saveResolution("first", "v", 0, "grant", text, event); };
      button.dispatchEvent(click);
      return reply;
    }
    try {
      button.dataset.gitCommit = "";
      expect(await save()).toEqual(revoked);
      button.dataset.gitResolution = "";
      expect(await save("中".repeat(350_000))).toEqual({ ok: false, error: "resolutionTooLarge" });
      expect(await save("a\0b")).toEqual({ ok: false, error: "resolutionUnsupported" });
      expect(await save("")).toEqual({ ok: true, value: "unknown" });
      expect(await save()).toEqual(stale);
      expect(ipc.saveResolution).toHaveBeenCalledExactlyOnceWith("owner", "first",
        { version: "v", index: 0, token: "grant", text: "" });
    } finally {
      button.remove();
    }
  });

  it("binds resolution to the displayed file and choice, never replaying a lost confirmation", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    ipc.conflict.mockResolvedValue(conflict("first"));
    ipc.applyConflict.mockRejectedValue(new Error("lost reply"));
    await service.discover(workspace);
    await service.snapshot("first");
    await service.conflict("first", "v", 0);
    const button = document.body.appendChild(document.createElement("button"));
    function confirm(token: string | null) {
      const click = new MouseEvent("click", { bubbles: true });
      Object.defineProperty(click, "isTrusted", { value: true });
      let result: ReturnType<typeof service.applyConflict> | undefined;
      button.onclick = event => {
        result = service.applyConflict("first", "v", { kind: "resolve", index: 0, choice: "working" }, token, event);
      };
      button.dispatchEvent(click);
      return result;
    }
    try {
      button.dataset.gitConflict = "theirs-0";
      expect(await confirm("grant")).toEqual(revoked);
      button.dataset.gitConflict = "working-0";
      expect(await confirm(null)).toEqual(stale);
      expect(await confirm("grant")).toMatchObject({ ok: true, value: "unknown" });
      expect(await confirm("grant")).toEqual(stale);
      expect(ipc.applyConflict).toHaveBeenCalledTimes(1);
    } finally {
      button.remove();
    }
  });

  it("isolates a failed commit check and discards its reply after reassignment", async () => {
    const { ipc, root, service } = fixture();
    ipc.discover.mockResolvedValueOnce({ ...result("folder"), extent: "folder" });
    await service.discover(workspace);
    expect(await service.commitRequirements("folder")).toEqual({ ok: false, error: "notCheckout" });
    expect(ipc.commitRequirements).not.toHaveBeenCalled();

    await service.discover(workspace);
    ipc.commitRequirements.mockRejectedValueOnce(new Error("/private/key"));
    expect(await service.commitRequirements("first")).toEqual({ ok: false, error: "unavailable" });
    const slow = deferred<GitCommitRequirements>();
    ipc.commitRequirements.mockReturnValueOnce(slow.promise);
    const pending = service.commitRequirements("first");
    expect(await service.commitRequirements("first")).toEqual({ ok: false, error: "busy" });
    expect(ipc.commitRequirements).toHaveBeenCalledTimes(2);
    root.assignedAt++;
    slow.resolve({ hooks: true, signing: false });
    expect(await pending).toEqual(revoked);
  });

  it("rejects synthetic Git writes even for an active checkout and a current snapshot", async () => {
    const { ipc, service } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const button = document.createElement("button");
    button.dataset.gitIndex = "stage";
    document.body.append(button);
    try {
      const publishing = vi.fn();
      let reply: ReturnType<typeof service.changeIndex> | undefined;
      button.onclick = event => {
        reply = service.changeIndex("first", "v", "stage", { kind: "files", indices: [0] }, event, new AbortController().signal, publishing);
      };
      button.click();
      expect(await reply).toEqual(revoked);
      expect(ipc.prepareIndex).not.toHaveBeenCalled();
      expect(ipc.decideIndex).not.toHaveBeenCalled();
      expect(publishing).not.toHaveBeenCalled();
      button.dataset.gitCommit = "";
      let commit: ReturnType<typeof service.commit> | undefined;
      button.onclick = event => { commit = service.commit("first", "v", "Save changes", event); };
      button.click();
      expect(await commit).toEqual(revoked);
      expect(ipc.commit).not.toHaveBeenCalled();
      ipc.conflict.mockResolvedValue(conflict("first"));
      await service.conflict("first", "v", 0);
      button.dataset.gitResolution = "";
      let save: ReturnType<typeof service.saveResolution> | undefined;
      button.onclick = event => { save = service.saveResolution("first", "v", 0, "grant", "draft", event); };
      button.click();
      expect(await save).toEqual(revoked);
      expect(ipc.saveResolution).not.toHaveBeenCalled();
    } finally {
      button.remove();
    }
  });

  function restoring() {
    const { roots, root, ipc } = fixture();
    const listeners = new Set<() => void>();
    const state = { requested: 2, taken: null as number | null, failed: false };
    const activation = createGitOperations(() => roots, ipc, {
      requested: () => state.requested,
      taken: () => state.taken,
      failed: () => state.failed,
      subscribe(listener) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
    })(() => true);
    return { ...activation, state, root, ipc, listeners, notify: () => listeners.forEach(fn => fn()) };
  }

  it("waits for the restored page's workspace assignments without chasing later facts", async () => {
    const { state, ipc, service, notify, listeners } = restoring();
    const pending = service.discover(workspace);
    await Promise.resolve();
    expect(ipc.bind).not.toHaveBeenCalled();
    // The Rust machine already accepted 80 sets from the previous page.
    state.requested = 81;
    state.taken = 80;
    notify();
    expect(listeners.size).toBe(1);
    state.requested = 82;
    state.taken = 81;
    notify();
    expect(await pending).toEqual({ ok: true, value: result("first") });
    expect(ipc.discover).toHaveBeenCalledTimes(1);
    expect(listeners.size).toBe(0);
  });

  it("cancels a hidden or replaced view without waiting for the boot handshake", async () => {
    const { ipc, service, revoke, listeners } = restoring();
    const controller = new AbortController();
    const first = service.discover(workspace, undefined, controller.signal);
    controller.abort();
    expect(await first).toEqual(revoked);
    const second = service.discover(workspace);
    const third = service.discover(workspace, "review");
    expect(await second).toEqual(revoked);
    expect(listeners.size).toBe(1);
    revoke();
    expect(await third).toEqual(revoked);
    expect(listeners.size).toBe(0);
    expect(ipc.bind).not.toHaveBeenCalled();
  });

  it("distinguishes a failed boot from a workspace reassigned before acknowledgement", async () => {
    const { state, root, service, ipc, notify, listeners } = restoring();
    const pending = service.discover(workspace);
    root.assignedAt++;
    state.taken = state.requested;
    notify();
    expect(await pending).toEqual(revoked);
    state.failed = true;
    expect(await service.discover(workspace)).toEqual({ ok: false, error: "unavailable" });
    expect(listeners.size).toBe(0);
    expect(ipc.bind).not.toHaveBeenCalled();
  });

  it("passes only the host's stamps, activation key and ordered selections across IPC", async () => {
    expectTypeOf<GitNotice>().toEqualTypeOf<WireNotice>();
    expectTypeOf<GitCommitResult>().toEqualTypeOf<WireCommitResult>();
    expectTypeOf<GitCommitRequirements>().toEqualTypeOf<WireRequirements>();
    expectTypeOf<GitSnapshot>().toEqualTypeOf<WireSnapshot>();
    expectTypeOf<GitGraphPage>().toEqualTypeOf<WirePage>();
    expectTypeOf<GitBranchSummary>().toEqualTypeOf<WireSummary>();
    expectTypeOf<GitSyncPreferences>().toEqualTypeOf<WirePreferences>();
    expectTypeOf<GitSyncOptions>().toEqualTypeOf<WireOptions>();
    expectTypeOf<GitSyncResult>().toEqualTypeOf<WireResult>();
    expectTypeOf<GitSearch>().toEqualTypeOf<WireSearch>();
    expectTypeOf<GitTreePage>().toEqualTypeOf<WireTree>();
    expectTypeOf<GitTreeDirectory>().toEqualTypeOf<WireDirectory>();
    expectTypeOf<GitCommitRange>().toEqualTypeOf<WireCommitRange>();
    expectTypeOf<GitRangeChoice>().toEqualTypeOf<WireRangeChoice>();
    expectTypeOf<GitCommitPage>().toEqualTypeOf<WireCommitPage>();
    expectTypeOf<GitFile>().toEqualTypeOf<WireFile>();
    expectTypeOf<GitTracePage>().toEqualTypeOf<WireTrace>();
    expectTypeOf<GitComparison>().toEqualTypeOf<WireComparison>();
    expectTypeOf<GitConflictFile>().toEqualTypeOf<WireConflictFile>();
    expectTypeOf<GitLineRange>().toEqualTypeOf<WireLineRange>();
    expectTypeOf<GitLocalView>().toEqualTypeOf<WireLocalView>();
    expectTypeOf<GitScope>().toEqualTypeOf<WireScope>();
    expectTypeOf<GitFailure>().toEqualTypeOf<WireFailure>();
    const { roots } = fixture();
    const bridge = vi.mocked(invoke);
    bridge.mockResolvedValueOnce("owner").mockResolvedValueOnce(result("a")).mockResolvedValueOnce(result("b"))
      .mockResolvedValueOnce(checkout("b")).mockResolvedValueOnce("changed")
      .mockResolvedValueOnce({ hooks: true, signing: false })
      .mockResolvedValueOnce({ ...summary, scope: "b" })
      .mockResolvedValueOnce({ scope: "b", version: "refs", rows: [], next: null })
      .mockResolvedValueOnce({ scope: "b", version: "refs", rows: [], next: null })
      .mockResolvedValueOnce(comparison("b"))
      .mockResolvedValueOnce(changePage("b", "list"))
      .mockResolvedValueOnce(commitComparison("b"))
      .mockResolvedValueOnce(file("b"))
      .mockResolvedValueOnce({ scope: "b", version: "refs", lines: [], rows: [], nextOffset: null })
      .mockResolvedValueOnce(conflict("b"));
    const { service } = createGitOperations(() => roots)(() => true);
    const supplied = { ...workspace, cwd: "/forged", owner: "forged", assignedAt: 300 };
    expect(await service.discover(supplied, "review")).toEqual({ ok: true, value: result("a") });
    expect(await service.discover(supplied)).toEqual({ ok: true, value: result("b") });
    expect(await service.snapshot("b")).toEqual({ ok: true, value: checkout("b") });
    expect(await service.waitForChange("b")).toEqual({ ok: true, value: "changed" });
    expect(await service.commitRequirements("b")).toEqual({ ok: true, value: { hooks: true, signing: false } });
    expect((await service.branchSummary("b", "refs", branch)).ok).toBe(true);
    expect((await service.graph("b", "refs")).ok).toBe(true);
    const query: GitSearch = { kind: "path", path: side.path };
    expect((await service.search("b", "refs", query)).ok).toBe(true);
    expect(await service.compareLocal("b", "v", 1, { kind: "working" })).toEqual({ ok: true, value: comparison("b") });
    expect((await service.changes("b", "refs", range)).ok).toBe(true);
    expect((await service.compareCommit("b", "refs", "list", 0)).ok).toBe(true);
    expect(await service.file("b", "refs", range.commit, side.path)).toEqual({ ok: true, value: file("b") });
    expect((await service.fileTrace("b", "refs", range.commit, side.path, "blame", 128)).ok).toBe(true);
    expect(await service.conflict("b", "v", 0)).toEqual({ ok: true, value: conflict("b") });
    const target = { workspace: "ws", instance: "instance", assignedAt: 4 };
    expect(bridge.mock.calls).toEqual([
      ["git_operations_bind"],
      ["git_operations_discover", { owner: "owner", selection: 1, target: { ...target, team: { id: "review", assignedAt: 8 } } }],
      ["git_operations_discover", { owner: "owner", selection: 2, target: { ...target, team: null, folderId: "root" } }],
      ["git_operations_snapshot", { owner: "owner", scope: "b" }],
      ["git_operations_wait", { owner: "owner", scope: "b" }],
      ["git_operations_commit_requirements", { owner: "owner", scope: "b" }],
      ["git_operations_branch_summary", { owner: "owner", scope: "b", request: { version: "refs", attempt: 1, next: null }, target: branch }],
      ["git_operations_graph", { owner: "owner", scope: "b", request: { version: "refs", attempt: 1, next: null } }],
      ["git_operations_search", { owner: "owner", scope: "b", request: { version: "refs", attempt: 1, next: null }, query }],
      ["git_operations_compare_local", {
        owner: "owner", scope: "b", request: { version: "v", attempt: 1, index: 1, view: { kind: "working" } },
      }],
      ["git_operations_changes", { owner: "owner", scope: "b", request: { version: "refs", attempt: 1, next: null }, range }],
      ["git_operations_compare_commit", {
        owner: "owner", scope: "b", request: { version: "refs", attempt: 1, selection: "list", index: 0 },
      }],
      ["git_operations_file", {
        owner: "owner", scope: "b", request: { version: "refs", attempt: 2, commit: range.commit, path: side.path },
      }],
      ["git_operations_file_trace", {
        owner: "owner", scope: "b",
        request: { version: "refs", attempt: 3, commit: range.commit, path: side.path, mode: "blame", offset: 128 },
      }],
      ["git_operations_conflict", { owner: "owner", scope: "b", request: { version: "v", attempt: 1, index: 0 } }],
    ]);
  });

  it.each(["revoke", "abort"])("retires a late bind on %s before binding a replacement", async (action) => {
    const { first, ipc, open } = fixture();
    const bound = deferred<string>();
    const entered = deferred<void>();
    const release = deferred<void>();
    const releasing = deferred<void>();
    ipc.bind.mockImplementationOnce(() => { entered.resolve(); return bound.promise; });
    ipc.revoke.mockImplementationOnce(() => { releasing.resolve(); return release.promise; });
    const controller = new AbortController();
    const stale = first.service.discover(workspace, undefined, controller.signal);
    await entered.promise;
    if (action === "abort") controller.abort();
    else first.revoke();
    const second = (action === "abort" ? first : open(() => true)).service.discover(workspace);
    bound.resolve("late");
    await releasing.promise;
    expect(ipc.revoke).toHaveBeenCalledWith("late");
    expect(ipc.bind).toHaveBeenCalledOnce();
    expect(ipc.discover).not.toHaveBeenCalled();
    release.resolve();
    expect(await stale).toEqual(revoked);
    expect((await second).ok).toBe(true);
    expect(ipc.discover).toHaveBeenCalledExactlyOnceWith("owner", expect.anything(), 1);
  });

  it.each(["success", "failure"])("revokes discovery after losing roots before its late %s", async (answer) => {
    const { ipc, service, roots, root } = fixture();
    const slow = deferred<GitScope>();
    const entered = deferred<void>();
    ipc.bind.mockResolvedValueOnce("old");
    ipc.discover.mockImplementationOnce(() => { entered.resolve(); return slow.promise; });
    const controller = new AbortController();
    const pending = service.discover(workspace, undefined, controller.signal);
    await entered.promise;
    roots.clear();
    controller.abort();
    roots.set(workspace.id, root);
    expect((await service.discover(workspace)).ok).toBe(true);
    expect(ipc.revoke).toHaveBeenCalledExactlyOnceWith("old");
    expect(ipc.revoke.mock.invocationCallOrder[0]).toBeLessThan(ipc.bind.mock.invocationCallOrder[1]);
    if (answer === "success") slow.resolve(result("old"));
    else slow.reject("unavailable");
    expect(await pending).toEqual(revoked);
    expect((await service.snapshot("first")).ok).toBe(true);
  });

  it("does not overwrite the latest scope when two discoveries settle in reverse order", async () => {
    const { ipc, service } = fixture();
    const slow = deferred<GitScope>();
    const entered = deferred<void>();
    ipc.discover.mockImplementationOnce(() => { entered.resolve(); return slow.promise; });
    const priorController = new AbortController();
    const currentController = new AbortController();
    const prior = service.discover(workspace, "review", priorController.signal);
    await entered.promise;
    expect((await service.discover(workspace, undefined, currentController.signal)).ok).toBe(true);
    priorController.abort();
    currentController.abort();
    expect(await service.discover(workspace, undefined, currentController.signal)).toEqual(revoked);
    slow.resolve(result("late"));
    expect(await prior).toEqual(revoked);
    expect(ipc.discover.mock.calls.map((call) => call[2])).toEqual([1, 2]);
    expect(await service.snapshot("late")).toEqual(revoked);
    expect((await service.snapshot("first")).ok).toBe(true);
    expect(ipc.bind).toHaveBeenCalledOnce();
    expect(ipc.revoke).not.toHaveBeenCalled();
  });

  it("keeps a single wait alongside a read and retires both when the scope closes", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    const notice = deferred<"changed">();
    const waiting = deferred<void>();
    ipc.wait.mockImplementationOnce(() => { waiting.resolve(); return notice.promise; });
    const first = service.waitForChange("first");
    await waiting.promise;
    expect(await service.waitForChange("first")).toEqual({ ok: false, error: "busy" });
    service.close("stale");
    const slow = deferred<GitSnapshot>();
    const started = deferred<void>();
    ipc.snapshot.mockImplementationOnce(() => { started.resolve(); return slow.promise; });
    const read = service.snapshot("first");
    await started.promise;
    expect(await service.snapshot("first")).toEqual({ ok: false, error: "busy" });
    service.close("first");
    notice.resolve("changed");
    slow.resolve(snapshot("first"));
    expect(await first).toEqual(revoked);
    expect(await read).toEqual(revoked);
    expect(ipc.revoke).toHaveBeenCalledExactlyOnceWith("owner");
    expect(await service.waitForChange("first")).toEqual(revoked);
  });

  it.each(["wait", "read"])("preserves the cause of an invalidated read when %s arrives first", async (order) => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    const wait = deferred<never>();
    const read = deferred<never>();
    const waiting = deferred<void>();
    const reading = deferred<void>();
    ipc.wait.mockImplementationOnce(async () => { waiting.resolve(); return wait.promise; });
    ipc.snapshot.mockImplementationOnce(async () => { reading.resolve(); return read.promise; });
    const first = service.waitForChange("first");
    const second = service.snapshot("first");
    await Promise.all([waiting.promise, reading.promise]);
    const changed = { ok: false, error: "changed" };
    const [early, late] = order === "wait" ? [wait, read] : [read, wait];
    early.reject("changed");
    expect(await (order === "wait" ? first : second)).toEqual(changed);
    late.reject("changed");
    expect(await (order === "wait" ? second : first)).toEqual(changed);
    expect(await service.snapshot("first")).toEqual(revoked);
  });

  it("drops a pending snapshot after a new selection even in the same workspace", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    const slow = deferred<GitSnapshot>();
    const started = deferred<void>();
    ipc.snapshot.mockImplementationOnce(() => { started.resolve(); return slow.promise; });
    const pending = service.snapshot("first");
    await started.promise;
    ipc.discover.mockResolvedValueOnce(result("next"));
    await service.discover(workspace, "review");
    slow.resolve(snapshot("first"));
    expect(await pending).toEqual(revoked);
    expect(await service.snapshot("first")).toEqual(revoked);
    expect(ipc.snapshot).toHaveBeenCalledOnce();
  });

  it("forgets the previous selection on a failed discovery and refuses a missing team without fallback", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    expect(await service.discover(workspace, "missing")).toEqual(revoked);
    expect(await service.snapshot("first")).toEqual(revoked);
    expect(await service.discover({ ...workspace, instance: "old" })).toEqual(revoked);
    expect(ipc.discover).toHaveBeenCalledOnce();
    expect(ipc.snapshot).not.toHaveBeenCalled();
    expect(ipc.revoke).toHaveBeenCalledExactlyOnceWith("owner");
    expect(ipc.bind).toHaveBeenCalledOnce();
    ipc.discover.mockRejectedValueOnce("notCheckout").mockRejectedValueOnce(new Error("/private"));
    expect(await service.discover(workspace)).toMatchObject({ ok: false, error: "notCheckout", setup: expect.any(Object) });
    expect(await service.discover(workspace)).toEqual({ ok: false, error: "unavailable" });
  });

  it.each(["ready", "pending"])("retires a %s owner on local refusal before a rapid reselection", async (state) => {
    const { ipc, service } = fixture();
    const entered = deferred<void>();
    const bound = deferred<string>();
    ipc.bind.mockImplementationOnce(() => { entered.resolve(); return bound.promise; });
    const prior = service.discover(workspace);
    await entered.promise;
    if (state === "ready") {
      bound.resolve("old");
      expect((await prior).ok).toBe(true);
    }
    const refused = service.discover(workspace, "missing");
    const next = service.discover(workspace);
    bound.resolve("old");
    expect(await refused).toEqual(revoked);
    if (state === "pending") expect(await prior).toEqual(revoked);
    expect((await next).ok).toBe(true);
    expect(ipc.revoke).toHaveBeenCalledExactlyOnceWith("old");
    expect(ipc.revoke.mock.invocationCallOrder[0]).toBeLessThan(ipc.bind.mock.invocationCallOrder[1]);
    expect(ipc.discover).toHaveBeenLastCalledWith("owner", expect.anything(), 1);
    expect(ipc.discover).toHaveBeenCalledTimes(state === "ready" ? 2 : 1);
  });

  it("checks a team's original assignment after binding and the workspace again after snapshot completion", async () => {
    const { ipc, service, root } = fixture();
    ipc.bind.mockImplementationOnce(async () => { root.teams.review.assignedAt++; return "owner"; });
    expect(await service.discover(workspace, "review")).toEqual(revoked);
    expect(ipc.discover).not.toHaveBeenCalled();
    await service.discover(workspace);
    expect(ipc.revoke).toHaveBeenCalledExactlyOnceWith("owner");
    expect(ipc.bind).toHaveBeenCalledTimes(2);
    ipc.snapshot.mockRejectedValueOnce("busy").mockImplementationOnce(async () => {
      root.assignedAt++;
      return snapshot("first");
    });
    expect(await service.snapshot("first")).toEqual({ ok: false, error: "busy" });
    expect(await service.snapshot("first")).toEqual(revoked);
    expect(await service.snapshot("first")).toEqual(revoked);
    expect(ipc.snapshot).toHaveBeenCalledTimes(2);
  });

  it("retries a failed revoke before any new bind", async () => {
    const { first, ipc, open } = fixture();
    await first.service.discover(workspace);
    ipc.revoke.mockRejectedValueOnce("unavailable").mockRejectedValueOnce("unavailable");
    first.revoke();
    const second = open(() => true);
    expect(await second.service.discover(workspace)).toEqual({ ok: false, error: "unavailable" });
    expect(ipc.bind).toHaveBeenCalledOnce();
    expect((await second.service.discover(workspace)).ok).toBe(true);
    expect(ipc.revoke.mock.calls).toEqual([["owner"], ["owner"], ["owner"]]);
  });
});

describe("Git local comparisons", () => {
  it("uses the original folder snapshot and supersedes a pending comparison before IPC returns", async () => {
    const { ipc, service } = fixture();
    ipc.discover.mockResolvedValueOnce({ ...result("first"), extent: "folder" });
    await service.discover(workspace);
    const compare = (index: number) => service.compareLocal("first", "v", index, { kind: "working" });
    expect(await compare(0)).toEqual(stale);
    const accepted = await service.snapshot("first");
    if (!accepted.ok) throw new Error(accepted.error);
    accepted.value.changes.reverse();
    accepted.value.changes.pop();
    expect(await compare(2)).toEqual(stale);
    expect(await compare(0.5)).toEqual(stale);
    const old = deferred<GitComparison>();
    ipc.compareLocal.mockReturnValueOnce(old.promise).mockResolvedValueOnce(comparison("first"));
    const pending = compare(0);
    expect(await compare(1)).toEqual({ ok: true, value: comparison("first") });
    old.reject("changed");
    expect(await pending).toEqual(stale);
    expect(ipc.compareLocal.mock.calls.map(([, , request]) => [request.index, request.attempt]))
      .toEqual([[0, 1], [1, 2]]);
    expect(ipc.revoke).not.toHaveBeenCalled();
  });

  it("drops a comparison when the local version changes and returns, or the workspace is reassigned", async () => {
    const { ipc, service, root } = fixture();
    await service.discover(workspace);
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.snapshot("first");
    const compare = (version: string) => service.compareLocal("first", version, 1, { kind: "working" });
    expect(await compare("refs")).toEqual(stale);
    const old = deferred<GitComparison>();
    ipc.compareLocal.mockReturnValueOnce(old.promise).mockResolvedValueOnce(comparison("first"));
    const pending = compare("v");
    ipc.snapshot.mockResolvedValueOnce({ ...checkout("first"), version: "edited" });
    await service.snapshot("first");
    expect(await compare("v")).toEqual(stale);
    await service.snapshot("first");
    old.resolve(comparison("first"));
    expect(await pending).toEqual(stale);
    const last = compare("v");
    root.assignedAt++;
    expect(await last).toEqual(revoked);
    expect(ipc.compareLocal).toHaveBeenCalledTimes(2);
  });
});

describe("Git commit changes and file versions", () => {
  async function selectedCommit() {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.snapshot("first");
    const changes = (next?: string) => service.changes("first", "refs", range, next);
    const compare = (index: number) => service.compareCommit("first", "refs", "list", index);
    const open = () => service.file("first", "refs", range.commit, side.path);
    ipc.changes.mockResolvedValueOnce(changePage("first", "list", 0, "more"));
    expect((await changes()).ok).toBe(true);
    return { ipc, service, changes, compare, open };
  }

  it("restricts review access without a comparison to public reads and epoch-bound revocation", async () => {
    const current = { reviewUid: "uid", number: 2 };
    const revoke = { kind: "assign", current, assignmentUuid: null, expectedEpoch: "old" } as const;
    const bridge = vi.mocked(invoke);
    bridge.mockClear();
    const denied = { ok: false, error: "denied" };
    for (const action of [
      { kind: "list" }, { ...revoke, expectedEpoch: null }, { ...revoke, assignmentUuid: "new" },
      { kind: "review", reviewUid: "uid", page: { kind: "threads", after: 0 } },
      { kind: "review", reviewUid: "uid", page: { kind: "rounds", after: 2 } },
    ]) {
      expect(await Reflect.apply(gitOperations.reviewAccess, null, ["owner", "first", action])).toEqual(denied);
    }
    expect(bridge).not.toHaveBeenCalled();
    const value = { result: { kind: "assignment", assignment: { assignmentUuid: null, epoch: "next" } }, recipients: [] };
    bridge.mockResolvedValueOnce(value).mockRejectedValueOnce("conflict");
    expect(await gitOperations.reviewAccess("owner", "first", revoke)).toEqual({ ok: true, ...value });
    expect(bridge).toHaveBeenCalledExactlyOnceWith("review_git", {
      owner: "owner", key: "first", query: { selection: null, snapshot: null, action: revoke },
    });
    expect(await gitOperations.reviewAccess("owner", "first", revoke)).toEqual({ ok: false, error: "conflict" });
    const remove = { kind: "deleteComment", message: { reviewUid: "uid", messageId: "message" } } as const;
    const removed = { result: { kind: "commentDeleted" }, recipients: [] };
    bridge.mockResolvedValueOnce(removed);
    expect(await gitOperations.reviewAccess("owner", "first", remove)).toEqual({ ok: true, ...removed });
    expect(bridge).toHaveBeenLastCalledWith("review_git", {
      owner: "owner", key: "first", query: { selection: null, snapshot: null, action: remove },
    });
  });

  it("drops review access when the scope or its team assignment retires", async () => {
    const { ipc, service, root } = fixture();
    const action = { kind: "reviews", before: 12 } as const;
    const privateInputs = { kind: "privateInputs" } as const;
    const denied = { ok: false, error: "denied" };
    ipc.discover.mockResolvedValueOnce({ ...result("folder"), extent: "folder" });
    await service.discover(workspace);
    expect(await service.reviewAccess("folder", action)).toEqual(denied);
    expect(await service.reviewInputs?.("folder", privateInputs)).toEqual(denied);
    await service.discover(workspace, "review");
    expect(await service.reviewAccess("other", action)).toEqual(denied);
    expect(ipc.reviewAccess).not.toHaveBeenCalled();
    const waiting = deferred<Awaited<ReturnType<typeof gitOperations.reviewAccess>>>();
    ipc.reviewAccess.mockReturnValueOnce(waiting.promise);
    const pending = service.reviewAccess("first", action);
    expect(ipc.reviewAccess).toHaveBeenCalledExactlyOnceWith("owner", "first", action);
    const privateRead = deferred<Awaited<ReturnType<typeof gitOperations.reviewInputs>>>();
    ipc.reviewInputs.mockReturnValueOnce(privateRead.promise);
    const pendingPrivate = service.reviewInputs?.("first", privateInputs);
    expect(ipc.reviewInputs).toHaveBeenCalledExactlyOnceWith("owner", "first", privateInputs);
    root.teams.review.assignedAt++;
    waiting.resolve({ ok: true, result: { kind: "reviews", items: [], before: null }, recipients: [] });
    privateRead.resolve({ ok: true, kind: "privateInputs", items: [], revision: "saved" });
    expect(await pending).toEqual(denied);
    expect(await pendingPrivate).toEqual(denied);
    expect(await service.reviewAccess("first", action)).toEqual(denied);
    expect(ipc.reviewAccess).toHaveBeenCalledOnce();
  });

  it("binds reviews to the exact comparison and drops replies when the change list is replaced", async () => {
    const { ipc, service, compare, changes } = await selectedCommit();
    ipc.compareCommit.mockResolvedValue(commitComparison("first"));
    const pair = await compare(0);
    if (!pair.ok) throw new Error("comparison");
    const denied = { ok: false, error: "denied" };
    expect(await service.review({ ...pair.value }, null, { kind: "list" })).toEqual(denied);
    expect(ipc.review).not.toHaveBeenCalled();
    const waiting = deferred<Awaited<ReturnType<typeof gitOperations.review>>>();
    ipc.review.mockReturnValueOnce(waiting.promise);
    const pending = service.review(pair.value, null, { kind: "list" });
    expect(ipc.review).toHaveBeenCalledExactlyOnceWith("owner", "first",
      { kind: "commit", range, index: 0, graph: "refs" }, null, { kind: "list" });
    ipc.changes.mockResolvedValueOnce(changePage("first", "list", 0));
    await changes();
    waiting.resolve({ ok: true, snapshot: "s", result: { kind: "drafts", before: null, items: [] }, recipients: [] });
    expect(await pending).toEqual(denied);
    expect(await service.review(pair.value, null, { kind: "list" })).toEqual(denied);
    expect(ipc.review).toHaveBeenCalledTimes(1);
  });

  it("keeps a fileless branch review bound to the active change list", async () => {
    const { ipc, service } = await selectedCommit();
    const action = { kind: "list" } as const;
    const branch = { kind: "branch", left: "base", right: "tip", base: { kind: "commit", oid: "base" } } as const;
    const conflict = { ok: false, error: "conflict" };
    const read = (token: string) => service.reviewBranch?.("first", "refs", token, null, action);
    expect(await read("list")).toEqual(conflict);
    expect(ipc.review).not.toHaveBeenCalled();
    const show = async (token: string) => {
      ipc.range.mockResolvedValueOnce({ ...changePage("first", token, 0), changes: [] });
      expect((await service.range("first", "refs", branch)).ok).toBe(true);
    };
    await show("empty");
    const waiting = deferred<Awaited<ReturnType<typeof gitOperations.review>>>();
    ipc.review.mockReturnValueOnce(waiting.promise);
    const pending = read("empty");
    expect(ipc.review).toHaveBeenCalledExactlyOnceWith("owner", "first",
      { kind: "range", choice: branch, graph: "refs" }, null, action);
    await show("replacement");
    waiting.resolve({ ok: true, snapshot: "s", result: { kind: "drafts", items: [], before: null }, recipients: [] });
    expect(await pending).toEqual(conflict);
    expect(await read("empty")).toEqual(conflict);
    expect(ipc.review).toHaveBeenCalledOnce();
  });

  it("keeps the selected local side and expires it on a second comparison of the same file", async () => {
    const { ipc, service } = await selectedCommit();
    ipc.compareLocal.mockImplementation(async () => comparison("first"));
    const side = { kind: "staged" as "working" | "staged" };
    const pair = await service.compareLocal("first", "v", 1, side);
    if (!pair.ok) throw new Error("comparison");
    side.kind = "working";
    ipc.review.mockResolvedValueOnce({ ok: false, error: "quotaExceeded" });
    const create = { kind: "create", side: "after", first: 0, end: 1, key: "key", body: "comment" } as const;
    expect(await service.review(pair.value, "s", create)).toEqual({ ok: false, error: "quotaExceeded" });
    expect(ipc.review).toHaveBeenCalledExactlyOnceWith("owner", "first",
      { kind: "local", view: { kind: "staged" }, attempt: 1, version: "v", index: 1 }, "s", create);
    await service.compareLocal("first", "v", 1, side);
    expect(await service.review(pair.value, "s", create)).toEqual({ ok: false, error: "denied" });
    expect(ipc.review).toHaveBeenCalledTimes(1);
  });

  it("discards a late blame after opening another revision and preserves byte paths", async () => {
    const { ipc, service, open } = await selectedCommit();
    const waiting = deferred<GitTracePage>();
    ipc.fileTrace.mockReturnValueOnce(waiting.promise);
    const path = { bytes: [255, 10] };
    const read = (version: string) => service.fileTrace("first", version, range.commit, path, "blame", 0);
    expect(await read("v")).toEqual(stale);
    const pending = read("refs");
    expect(ipc.fileTrace).toHaveBeenCalledExactlyOnceWith("owner", "first",
      { version: "refs", attempt: 1, commit: range.commit, path, mode: "blame", offset: 0 });
    ipc.file.mockResolvedValueOnce(file("first"));
    expect((await open()).ok).toBe(true);
    waiting.reject("changed");
    expect(await pending).toEqual(stale);
    for (const error of ["traceTooLarge", "traceUnsupported"]) {
      ipc.fileTrace.mockRejectedValueOnce(error);
      expect(await read("refs")).toEqual({ ok: false, error });
    }
    expect(ipc.revoke).not.toHaveBeenCalled();
  });

  it("keeps earlier rows across pages but expires comparisons as soon as the list restarts", async () => {
    const { ipc, changes, compare } = await selectedCommit();
    expect(await compare(1)).toEqual(stale);
    const first = deferred<GitComparison>();
    const second = deferred<GitComparison>();
    ipc.compareCommit.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const reading = compare(0);
    ipc.changes.mockResolvedValueOnce(changePage("first", "list", 1));
    expect((await changes("more")).ok).toBe(true);
    first.resolve(commitComparison("first"));
    expect((await reading).ok).toBe(true);
    const later = compare(1);
    const replacement = deferred<GitCommitPage>();
    ipc.changes.mockReturnValueOnce(replacement.promise);
    const restarting = changes();
    expect(await compare(0)).toEqual(stale);
    second.reject("changed");
    expect(await later).toEqual(stale);
    replacement.resolve(changePage("first", "replacement"));
    expect((await restarting).ok).toBe(true);
    expect(await compare(0)).toEqual(stale);
    expect(ipc.compareCommit.mock.calls.map(([, , request]) => request.index)).toEqual([0, 1]);
    expect(ipc.changes.mock.calls.map(([, , request]) => request.attempt)).toEqual([1, 1, 2]);
  });

  it("cancels the original comparison even when its replacement has started", async () => {
    const { ipc, service, compare } = await selectedCommit();
    const abort = new AbortController();
    const first = deferred<GitComparison>();
    ipc.compareCommit.mockReturnValueOnce(first.promise).mockResolvedValueOnce(commitComparison("first"));
    const reading = service.compareCommit("first", "refs", "list", 0, abort.signal);
    const replacement = compare(0);
    abort.abort();
    expect(ipc.cancelComparison).toHaveBeenCalledExactlyOnceWith("owner", "first", false, 1);
    expect((await replacement).ok).toBe(true);
    first.reject("changed");
    expect(await reading).toEqual(stale);
    expect(await service.compareCommit("first", "refs", "list", 0, abort.signal)).toEqual(stale);
    expect(ipc.compareCommit).toHaveBeenCalledTimes(2);
    expect(ipc.revoke).not.toHaveBeenCalled();
  });

  it("shares the open file between comparisons and tree reads independently of local changes", async () => {
    const { ipc, service, compare, open } = await selectedCommit();
    ipc.compareCommit.mockResolvedValue(commitComparison("first"));
    ipc.file.mockResolvedValue(file("first"));
    ipc.compareLocal.mockResolvedValue(comparison("first"));
    const local = service.compareLocal("first", "v", 1, { kind: "working" });
    const previous = compare(0);
    const reading = open();
    const current = compare(0);
    expect(await previous).toEqual(stale);
    expect(await reading).toEqual(stale);
    expect((await current).ok).toBe(true);
    expect((await local).ok).toBe(true);
  });

  it("expires a continuation without losing comparisons for already delivered rows", async () => {
    const { ipc, changes, compare } = await selectedCommit();
    const file = deferred<GitComparison>();
    ipc.compareCommit.mockReturnValueOnce(file.promise).mockResolvedValueOnce(commitComparison("first"));
    const reading = compare(0);
    ipc.changes.mockRejectedValueOnce("stale");
    expect(await changes("more")).toEqual(stale);
    file.resolve(commitComparison("first"));
    expect((await reading).ok).toBe(true);
    expect((await compare(0)).ok).toBe(true);
    expect(await changes("more")).toEqual(stale);
    expect(ipc.changes).toHaveBeenCalledTimes(2);
  });

  it("keeps a file across a list restart and discards both reads when graph versions cycle", async () => {
    const { ipc, service, changes, compare, open } = await selectedCommit();
    const late = deferred<GitFile>();
    ipc.file.mockResolvedValueOnce(file("first")).mockReturnValueOnce(late.promise);
    const reading = open();
    const page = deferred<GitCommitPage>();
    ipc.changes.mockReturnValueOnce(page.promise);
    const pending = changes();
    expect((await reading).ok).toBe(true);
    const another = open();
    ipc.snapshot.mockResolvedValueOnce(checkout("first", "other"));
    await service.snapshot("first");
    await service.snapshot("first");
    page.resolve(changePage("first", "list"));
    late.resolve(file("first"));
    expect(await pending).toEqual(stale);
    expect(await another).toEqual(stale);
    expect(await compare(0)).toEqual(stale);
  });
});

describe("Git sync intents", () => {
  const preferences: GitSyncPreferences = { remote: null, pull: "ffOnly", access: [] };
  const options = (intentId: string): GitSyncOptions => ({
    scope: "first", version: "v", pull: [], push: [], fetchAll: null,
    fetch: [{ intentId, remote: "origin", address: "https://example.test/a", access: "anonymous",
      primary: true, reason: null, reference: null }],
  });
  const done: GitSyncResult = { outcome: "completed", updated: 1, fetched: ["origin"], failure: null };
  async function setup() {
    const { service, ipc } = fixture();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.discover(workspace);
    await service.snapshot("first");
    const read = (choice = preferences) => service.syncOptions("first", "v", choice);
    function start(id: string, buttonId = id, kind = "fetch", access = "anonymous", inert = false) {
      return activate("gitSync", buttonId, click => service.startSync("first", "v", id, click), button => {
        button.dataset.gitSyncKind = kind;
        button.dataset.gitSyncAccess = access;
        if (inert) button.setAttribute("inert", "");
      });
    }
    return { ipc, service, read, start };
  }

  it("binds one live click to the latest operation and access and cancels only the running intent", async () => {
    const { service, ipc, read, start } = await setup();
    const catalog = options("one");
    ipc.syncOptions.mockResolvedValueOnce(catalog);
    await read();
    catalog.fetch[0].access = "systemCredentials";
    expect(await service.startSync("first", "v", "one", new MouseEvent("click"))).toEqual(revoked);
    expect(await start("one", "other")).toEqual(revoked);
    expect(await start("one", "one", "push")).toEqual(revoked);
    expect(await start("one", "one", "fetch", "systemCredentials")).toEqual(revoked);
    expect(await start("one", "one", "fetch", "anonymous", true)).toEqual(revoked);
    expect(ipc.startSync).not.toHaveBeenCalled();
    const applying = deferred<GitSyncResult>();
    ipc.startSync.mockReturnValueOnce(applying.promise);
    const result = start("one");
    expect(ipc.startSync).toHaveBeenCalledOnce();
    expect(await start("one")).toEqual({ ok: false, error: "busy" });
    await service.cancelSync("first", "other");
    await service.cancelSync("first", "one");
    applying.resolve(done);
    const reply = await result;
    expect(reply).toMatchObject({ ok: true, value: done });
    expect(reply.receiptId).toBeTruthy();
    expect(ipc.startSync).toHaveBeenCalledExactlyOnceWith("owner", "first", "v", "one", reply.receiptId);
    await service.cancelSync("first", "one");
    expect(ipc.cancelSync).toHaveBeenCalledExactlyOnceWith("owner", "first", "one");
    expect(await start("one")).toEqual(stale);
  });

  it("rejects obsolete catalogs even after restoring the same preferences and never retries a lost reply", async () => {
    const { ipc, read, start } = await setup();
    const first = deferred<GitSyncOptions>();
    ipc.syncOptions.mockReturnValueOnce(first.promise).mockResolvedValueOnce(options("middle")).mockResolvedValueOnce(options("last"));
    const previous = read();
    await read({ ...preferences, remote: "upstream" });
    const latest = read();
    expect(await start("middle")).toEqual(stale);
    expect((await latest).ok).toBe(true);
    first.resolve(options("first"));
    expect(await previous).toEqual(stale);
    expect(ipc.syncOptions.mock.calls.map(args => args[4])).toEqual([1, 2, 3]);
    expect(await start("first")).toEqual(stale);
    ipc.startSync.mockRejectedValueOnce(new Error("lost"));
    expect(await start("last")).toMatchObject({ ok: true, value: { outcome: "unknown" }, receiptId: expect.any(String) });
    expect(await start("last")).toEqual(stale);
    expect(ipc.startSync).toHaveBeenCalledOnce();
  });

  it("retires sync intents on a snapshot version cycle and scope release", async () => {
    const { ipc, service, read, start } = await setup();
    ipc.syncOptions.mockResolvedValue(options("id"));
    await read();
    ipc.snapshot.mockResolvedValueOnce({ ...checkout("first"), version: "other" });
    await service.snapshot("first");
    await service.snapshot("first");
    expect(await start("id")).toEqual(stale);
    await read();
    service.close("first");
    expect(await start("id")).toEqual(revoked);
    expect(ipc.startSync).not.toHaveBeenCalled();
  });
});

describe("Git graph delivery", () => {
  const root = {
    oid: "a".repeat(40), parents: [], author: "Alice", timestamp: 123, subject: "Initial",
    authorTruncated: false, subjectTruncated: false,
  };
  const page: GitGraphPage = { scope: "first", version: "refs", rows: [root], next: null };
  const firstPage = (next: string): GitGraphPage => ({
    ...page, next, rows: [{ ...root, oid: "b".repeat(40), parents: [root.oid], subject: "Update" }],
  });

  it("keeps a subfolder scoped to its files even when given a graph version", async () => {
    const { ipc, service } = fixture();
    ipc.discover.mockResolvedValueOnce({ ...result("first"), extent: "folder" });
    await service.discover(workspace);
    await service.snapshot("first");
    const refused = { ok: false, error: "notCheckout" };
    ipc.submodules.mockResolvedValue([]);
    expect(await service.submodules("first", "v")).toEqual({ ok: true, value: [] });
    expect(await service.planSubmodule("first", "v", {
      path: "lib", index: range.commit, current: null, access: null,
    })).toEqual(refused);
    expect(ipc.planSubmodule).not.toHaveBeenCalled();
    expect(await service.graph("first", "refs")).toEqual(refused);
    expect(await service.branchSummary("first", "refs", branch)).toEqual(refused);
    expect(ipc.branchSummary).not.toHaveBeenCalled();
    expect(await service.search("first", "refs", { kind: "message", text: "fix" })).toEqual(refused);
    expect(await service.changes("first", "refs", range)).toEqual(refused);
    expect(await service.compareCommit("first", "refs", "list", 0)).toEqual(refused);
    expect(await service.file("first", "refs", range.commit, side.path)).toEqual(refused);
    expect(ipc.graph).not.toHaveBeenCalled();
    expect(ipc.search).not.toHaveBeenCalled();
    expect(ipc.changes).not.toHaveBeenCalled();
    expect(ipc.compareCommit).not.toHaveBeenCalled();
    expect(ipc.file).not.toHaveBeenCalled();
  });

  it("keeps history, search and file comparisons live while replacing a branch summary", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.snapshot("first");
    const query: GitSearch = { kind: "text", text: "fix" };
    ipc.graph.mockResolvedValueOnce(firstPage("history")).mockResolvedValueOnce(page);
    ipc.search.mockResolvedValueOnce(firstPage("matches")).mockResolvedValueOnce(firstPage("more")).mockResolvedValueOnce(page);
    ipc.changes.mockResolvedValueOnce(changePage("first", "list"));
    const file = deferred<GitComparison>();
    ipc.compareCommit.mockReturnValueOnce(file.promise);
    await service.graph("first", "refs");
    await service.search("first", "refs", query);
    await service.changes("first", "refs", range);
    const diff = service.compareCommit("first", "refs", "list", 0);
    const old = deferred<GitBranchSummary>();
    ipc.branchSummary.mockReturnValueOnce(old.promise).mockResolvedValueOnce(summary);
    const pending = service.branchSummary("first", "refs", { head: branch.head, base: { kind: "commit", oid: range.commit } });
    expect(await service.branchSummary("first", "refs", branch)).toEqual({ ok: true, value: summary });
    old.reject("changed");
    expect(await pending).toEqual(stale);
    expect(ipc.branchSummary.mock.calls.map(([, , request]) => request.attempt)).toEqual([1, 2]);
    expect((await service.graph("first", "refs", "history")).ok).toBe(true);
    expect((await service.search("first", "refs", query, "matches")).ok).toBe(true);
    const within: GitSearch = { kind: "branchRange", target: branch, filter: "fix" };
    expect((await service.search("first", "refs", within)).ok).toBe(true);
    expect(ipc.search).toHaveBeenLastCalledWith("owner", "first", { version: "refs", attempt: 2, next: null }, within);
    expect(await service.search("first", "refs", query, "more")).toEqual(stale);
    file.resolve(commitComparison("first"));
    expect((await diff).ok).toBe(true);
  });

  it("drops a late branch summary after a graph version cycle or closing the scope", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.snapshot("first");
    const previous = deferred<GitBranchSummary>();
    const hidden = deferred<GitBranchSummary>();
    ipc.branchSummary.mockReturnValueOnce(previous.promise).mockReturnValueOnce(hidden.promise);
    const read = () => service.branchSummary("first", "refs", branch);
    const old = read();
    ipc.snapshot.mockResolvedValueOnce(checkout("first", "new"));
    await service.snapshot("first");
    await service.snapshot("first");
    previous.resolve(summary);
    expect(await old).toEqual(stale);
    const last = read();
    service.close("first");
    hidden.resolve(summary);
    expect(await last).toEqual(revoked);
  });

  it("clears a pending search continuation without losing history and retires searches on new tips", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.snapshot("first");
    const query = { kind: "author", text: "Alice" } as const;
    const pending = deferred<GitGraphPage>();
    const cleared = { ...page, rows: [] };
    ipc.graph.mockResolvedValueOnce(firstPage("graph")).mockResolvedValueOnce(page);
    ipc.search.mockResolvedValueOnce(firstPage("matches")).mockReturnValueOnce(pending.promise)
      .mockResolvedValueOnce(cleared).mockResolvedValueOnce(firstPage("more"));
    await service.graph("first", "refs");
    await service.search("first", "refs", query);
    const old = service.search("first", "refs", query, "matches");
    expect(await service.search("first", "refs", { kind: "clear" })).toEqual({ ok: true, value: cleared });
    pending.resolve(page);
    expect(await old).toEqual(stale);
    expect(await service.graph("first", "refs", "graph")).toEqual({ ok: true, value: page });
    await service.search("first", "refs", query);
    ipc.snapshot.mockResolvedValueOnce(checkout("first", "new"));
    await service.snapshot("first");
    expect(await service.search("first", "new", query, "more")).toEqual(stale);
    expect(ipc.search.mock.calls.map(([, , request]) => [request.attempt, request.next]))
      .toEqual([[1, null], [1, "matches"], [2, null], [3, null]]);
  });

  it("keeps history when a byte-named directory replaces a pending tree, but retires both on new tips", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.snapshot("first");
    const directory = { commit: root.oid, path: { bytes: [255] } };
    const pending = deferred<GitTreePage>();
    const tree = { scope: "first", version: "refs", commit: root.oid, tree: "tree", entries: [], next: "more" };
    ipc.tree.mockReturnValueOnce(pending.promise).mockResolvedValueOnce(tree);
    ipc.graph.mockResolvedValueOnce(firstPage("graph")).mockResolvedValueOnce(firstPage("remaining"));
    await service.graph("first", "refs");
    const old = service.tree("first", "refs", { commit: root.oid, path: "" });
    expect(await service.tree("first", "refs", directory)).toEqual({ ok: true, value: tree });
    pending.reject("changed");
    expect(await old).toEqual(stale);
    expect((await service.graph("first", "refs", "graph")).ok).toBe(true);
    ipc.snapshot.mockResolvedValueOnce(checkout("first", "new"));
    await service.snapshot("first");
    expect(await service.tree("first", "new", directory, "more")).toEqual(stale);
    expect(await service.graph("first", "new", "remaining")).toEqual(stale);
    expect(ipc.tree).toHaveBeenCalledTimes(2);
  });

  it.each(["reply", "failure"])("drops a late %s after restarting at the same tips", async (order) => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    expect(await service.graph("first", "refs")).toEqual(stale);
    expect(ipc.graph).not.toHaveBeenCalled();
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.snapshot("first");
    const old = deferred<GitGraphPage>();
    ipc.graph.mockReturnValueOnce(old.promise).mockResolvedValueOnce(firstPage("new"));
    const pending = service.graph("first", "refs");
    expect((await service.graph("first", "refs")).ok).toBe(true);
    if (order === "reply") old.resolve(firstPage("obsolete"));
    else old.reject("changed");
    expect(await pending).toEqual(stale);
    expect(await service.graph("first", "refs", "obsolete")).toEqual(stale);
    ipc.snapshot.mockResolvedValueOnce({ ...checkout("first"), version: "edited" });
    await service.snapshot("first");
    ipc.graph.mockResolvedValueOnce(page);
    const continuation = service.graph("first", "refs", "new");
    expect(await service.graph("first", "refs", "new")).toEqual(stale);
    expect(await continuation).toEqual({ ok: true, value: page });
    expect(ipc.graph.mock.calls.map(([, , request]) => [request.attempt, request.next]))
      .toEqual([[1, null], [2, null], [2, "new"]]);
    expect(ipc.revoke).not.toHaveBeenCalled();
  });

  it("keeps the working tree and subscription after expiry or a graph transport failure", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.snapshot("first");
    const signal = deferred<GitNotice>();
    ipc.wait.mockReturnValueOnce(signal.promise);
    const waiting = service.waitForChange("first");
    ipc.graph.mockResolvedValueOnce(firstPage("token"))
      .mockRejectedValueOnce("stale").mockRejectedValueOnce(new Error("/private"));
    await service.graph("first", "refs");
    expect(await service.graph("first", "refs", "token")).toEqual(stale);
    expect(await service.graph("first", "refs")).toEqual({ ok: false, error: "unavailable" });
    signal.resolve("changed");
    expect(await waiting).toEqual({ ok: true, value: "changed" });
    expect((await service.snapshot("first")).ok).toBe(true);
    expect(ipc.revoke).not.toHaveBeenCalled();
  });

  it.each(["snapshot", "graph"])("reports a closed scope when %s fails first", async (order) => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    ipc.snapshot.mockResolvedValueOnce(checkout("first"));
    await service.snapshot("first");
    const read = deferred<GitSnapshot>();
    const graph = deferred<GitGraphPage>();
    const started = deferred<void>();
    ipc.snapshot.mockImplementationOnce(() => { started.resolve(); return read.promise; });
    ipc.graph.mockReturnValueOnce(graph.promise);
    const reading = service.snapshot("first");
    const walking = service.graph("first", "refs");
    await started.promise;
    if (order === "snapshot") {
      read.reject("unavailable");
      expect(await reading).toEqual({ ok: false, error: "unavailable" });
      graph.reject("revoked");
    } else {
      graph.reject("revoked");
      expect(await walking).toEqual(revoked);
      read.reject("unavailable");
    }
    expect(await walking).toEqual(revoked);
    expect(await reading).toEqual({ ok: false, error: "unavailable" });
    expect(await service.graph("first", "refs")).toEqual(revoked);
  });

  it("invalidates a pending page when refs change and return, or when the selection closes", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    ipc.snapshot.mockResolvedValue(checkout("first"));
    await service.snapshot("first");
    const old = deferred<GitGraphPage>();
    ipc.graph.mockReturnValueOnce(old.promise);
    const pending = service.graph("first", "refs");
    ipc.snapshot.mockResolvedValueOnce(checkout("first", "other"));
    await service.snapshot("first");
    await service.snapshot("first");
    old.resolve(page);
    expect(await pending).toEqual(stale);
    ipc.graph.mockResolvedValueOnce(page);
    const last = service.graph("first", "refs");
    service.close("first");
    expect(await last).toEqual(revoked);
  });
});

it("only starts setup on the matching trusted click and cancels that selection once", async () => {
  const { ipc, service } = fixture();
  ipc.discover.mockRejectedValueOnce("notCheckout");
  const { setup } = await service.discover(workspace);
  if (!setup) throw new Error("Missing setup");
  const controller = new AbortController();
  const request = { kind: "clone", url: "https://example.invalid/team/project" } as const;
  const run = (event: MouseEvent) => setup.run(request, event, controller.signal);
  expect(await run(new MouseEvent("click"))).toEqual(revoked);
  expect(await activate("gitSetup", "init", run)).toEqual(revoked);
  expect(ipc.setup).not.toHaveBeenCalled();
  const finished = deferred<"completed">();
  ipc.setup.mockReturnValueOnce(finished.promise);
  const started = activate("gitSetup", "clone", run);
  expect(ipc.setup).toHaveBeenCalledExactlyOnceWith("owner", 1, request);
  expect(await activate("gitSetup", "clone", run)).toEqual(revoked);
  controller.abort();
  expect(ipc.cancelSetup).toHaveBeenCalledExactlyOnceWith("owner", 1);
  finished.resolve("completed");
  expect(await started).toEqual({ ok: true, value: "completed" });
});

it.each(["failed cancel", "reselection"])("keeps a partial setup result after %s", async mode => {
  const { ipc, service } = fixture();
  ipc.discover.mockRejectedValueOnce("notCheckout");
  const { setup } = await service.discover(workspace);
  if (!setup) throw new Error("Missing setup");
  const controller = new AbortController();
  const finished = deferred<"partial">();
  ipc.setup.mockReturnValueOnce(finished.promise);
  const started = activate("gitSetup", "init", event =>
    setup.run({ kind: "init" }, event, controller.signal));
  if (mode === "failed cancel") {
    ipc.cancelSetup.mockRejectedValueOnce(new Error("lost reply"));
    controller.abort();
    await Promise.resolve();
  } else {
    await service.discover(workspace, "review");
  }
  finished.resolve("partial");
  expect(await started).toEqual({ ok: true, value: "partial" });
  expect(ipc.setup).toHaveBeenCalledOnce();
});

it("drops a setup capability on reselection and never grants one on a read error", async () => {
  const { ipc, service } = fixture();
  ipc.discover.mockRejectedValueOnce("notCheckout").mockRejectedValueOnce("unavailable");
  const { setup } = await service.discover(workspace);
  if (!setup) throw new Error("Missing setup");
  expect(await service.discover(workspace, "review")).toEqual({ ok: false, error: "unavailable" });
  expect(await activate("gitSetup", "init", event =>
    setup.run({ kind: "init" }, event, new AbortController().signal))).toEqual(revoked);
  expect(ipc.setup).not.toHaveBeenCalled();
});
