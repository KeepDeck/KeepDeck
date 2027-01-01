// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GitHead, GitIndexResult, GitOperations, GitResult, GitScope, GitSnapshot, PluginKV, PluginStorage, VisibleView } from "@keepdeck/plugin-api";
import { canCommit, canPrepareCommit, createSession } from "./session";
import { createFilePreview } from "./filePreview";
import { createHistory } from "./history";
import { commitHeight } from "./graphWalk";
import { workingRows } from "./workingRows";
import { readPreferences } from "./viewPreferences";

const panel: VisibleView = {
  place: "panel", interactive: true, selectedPaneId: null,
  workspace: {
    id: "ws", instance: "one", name: "Example", cwd: "/repo", panes: [],
    teams: [{ id: "review", name: "Review", cwd: "/review" }],
  },
};
const main: GitHead = { kind: "unborn", branch: "main" };
const ok = <T>(value: T) => ({ ok: true, value } as const);
const scope = (id: string): GitScope => ({ scope: id, checkoutId: "a".repeat(64), head: main, linked: false, extent: "checkout" });
const snapshot = (id: string, version: string, head: GitHead = main): GitSnapshot => ({
  scope: id, version, head, changes: [], submodulesUnchecked: false, repository: null,
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((done, fail) => { resolve = done; reject = fail; });
  return { promise, resolve, reject };
}

function fixture() {
  return {
    discover: vi.fn<GitOperations["discover"]>().mockResolvedValue(ok(scope("root"))),
    branchSummary: vi.fn<GitOperations["branchSummary"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    syncOptions: vi.fn<GitOperations["syncOptions"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    startSync: vi.fn<GitOperations["startSync"]>().mockResolvedValue({ ok: false, error: "stale" }),
    cancelSync: vi.fn<GitOperations["cancelSync"]>().mockResolvedValue(undefined),
    snapshot: vi.fn<GitOperations["snapshot"]>().mockImplementation(async (id) => ok(snapshot(id, "v1"))),
    conflict: vi.fn(), applyConflict: vi.fn(), planIntegration: vi.fn(), planBranch: vi.fn(), worktrees: vi.fn(), pickWorktreeParent: vi.fn(), openWorktree: vi.fn(), planWorktree: vi.fn(),
    remotes: vi.fn(), planRemote: vi.fn(), tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(), stashes: vi.fn(), planStash: vi.fn(), discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(), resetPoints: vi.fn(), planReset: vi.fn(), reflog: vi.fn(), planContact: vi.fn(), inspectContact: vi.fn(), acknowledgePush: vi.fn(), cancelContact: vi.fn(), startPlan: vi.fn<GitOperations["startPlan"]>(),
    planCommit: vi.fn<GitOperations["planCommit"]>(), publishCommit: vi.fn<GitOperations["publishCommit"]>(),
    cancelCommit: vi.fn<GitOperations["cancelCommit"]>().mockResolvedValue(undefined),
    saveResolution: vi.fn(), commit: vi.fn<GitOperations["commit"]>(), commitRequirements: vi.fn<GitOperations["commitRequirements"]>(),
    waitForChange: vi.fn<GitOperations["waitForChange"]>().mockImplementation(() => new Promise(() => {})),
    close: vi.fn<GitOperations["close"]>(),
    graph: vi.fn(), search: vi.fn(), tree: vi.fn(), changes: vi.fn(), file: vi.fn(), fileTrace: vi.fn(), range: vi.fn(), exportPatch: vi.fn(), compareCommit: vi.fn(), review: vi.fn(), reviewAccess: vi.fn(), compareLocal: vi.fn(),
    changeIndex: vi.fn<GitOperations["changeIndex"]>(),
  } satisfies GitOperations;
}

it("blocks navigation during setup and keeps a late partial result with the original folder", async () => {
  const git = fixture();
  const reply = deferred<GitResult<"partial">>();
  const setup = { cwd: "/repo", run: vi.fn(() => reply.promise), close: vi.fn() };
  git.discover.mockResolvedValueOnce({ ok: false, error: "notCheckout", setup });
  const session = createSession(git, panel);
  await until(session, s => !!s.setup);
  const done = session.setup({ kind: "init" }, new MouseEvent("click"));
  session.select("review");
  session.select();
  expect(git.discover).toHaveBeenCalledOnce();
  session.update({ place: "hidden" });
  session.update(panel);
  await until(session, s => !!s.snapshot);
  session.select("review");
  await until(session, s => !!s.snapshot);
  reply.resolve(ok("partial"));
  await done;
  expect(session.getSnapshot().setupStatus).toBeUndefined();
  expect(session.getSnapshot().recent).toEqual([]);
  session.select();
  await until(session, s => !!s.snapshot);
  expect(session.getSnapshot().recent).toMatchObject([{ command: "initRepository", outcome: "partial" }]);
  git.discover.mockResolvedValueOnce(ok({ ...scope("replacement"), checkoutId: "b".repeat(64) }));
  session.invalidate("root", "changed");
  await until(session, s => s.snapshot?.scope === "replacement");
  expect(session.getSnapshot().recent).toEqual([]);
  expect(setup.run).toHaveBeenCalledOnce();
  session.dispose();
});

it("opens the repository created in the folder that was picked", async () => {
  const setup = { cwd: "/code", run: vi.fn(async () => ok("completed" as const)), close: vi.fn() };
  const reopen = vi.fn().mockResolvedValueOnce({ ok: false, error: "notCheckout", setup }).mockResolvedValue(ok(scope("code")));
  const git = { ...fixture(), folder: vi.fn(() => ({ path: "/code", reopen })) };
  const session = createSession(git, { ...panel, workspace: { ...panel.workspace, cwd: undefined, teams: [] } });
  session.openFolder("place");
  await until(session, s => !!s.setup);
  await session.setup({ kind: "init" }, new MouseEvent("click"));
  await until(session, s => s.snapshot?.scope === "code");
  expect(session.getSnapshot().worktree?.path).toBe("/code");
  expect(git.discover).not.toHaveBeenCalled();
  session.dispose();
});

it.each([true, false])("binds a setup reply received while hidden only to an identified checkout (checkoutId present: %s)", async identified => {
  const git = fixture();
  const reply = deferred<GitResult<"partial">>();
  const setup = { cwd: "/repo", run: vi.fn(() => reply.promise), close: vi.fn() };
  git.discover.mockResolvedValueOnce({ ok: false, error: "notCheckout", setup });
  const session = createSession(git, panel);
  await until(session, s => !!s.setup);
  const pending = session.setup({ kind: "init" }, new MouseEvent("click"));
  session.update({ place: "hidden" });
  reply.resolve(ok("partial"));
  await pending;
  expect(session.getSnapshot().setupStatus).toBeUndefined();
  expect(git.discover).toHaveBeenCalledOnce();
  if (!identified) {
    const legacy = scope("root");
    delete legacy.checkoutId;
    git.discover.mockResolvedValueOnce(ok(legacy));
  }
  session.update(panel);
  expect(session.getSnapshot().recent).toEqual([]);
  await until(session, s => !!s.snapshot);
  expect(session.getSnapshot().recent).toMatchObject(identified ? [{ command: "initRepository", outcome: "partial" }] : []);
  git.discover.mockResolvedValueOnce(ok({ ...scope("replacement"), checkoutId: "b".repeat(64) }));
  session.invalidate("root", "changed");
  await until(session, s => s.snapshot?.scope === "replacement");
  expect(session.getSnapshot().recent).toEqual([]);
  session.dispose();
});

it("clears cancellation without showing a late setup result in a replacement checkout at the same path", async () => {
  const git = fixture();
  const reply = deferred<GitResult<"partial">>();
  const setup = { cwd: "/repo", run: vi.fn(() => reply.promise), close: vi.fn() };
  git.discover.mockResolvedValueOnce({ ok: false, error: "notCheckout", setup });
  const session = createSession(git, panel);
  try {
    await until(session, s => !!s.setup);
    const pending = session.setup({ kind: "init" }, new MouseEvent("click"));
    session.update({ place: "hidden" });
    session.update(panel);
    await until(session, s => s.snapshot?.scope === "root");
    const replacement = { ...scope("replacement"), checkoutId: "b".repeat(64) };
    git.discover.mockResolvedValueOnce(ok(replacement));
    session.invalidate("root", "changed");
    await until(session, s => s.snapshot?.scope === replacement.scope);
    expect(session.getSnapshot()).toMatchObject({ scope: replacement, setupStatus: "cancelling" });

    reply.resolve(ok("partial"));
    await pending;
    expect(session.getSnapshot().setupStatus).toBeUndefined();
    expect(session.getSnapshot()).toMatchObject({ scope: replacement, snapshot: { scope: replacement.scope }, recent: [] });
  } finally {
    session.dispose();
  }
});

async function until<T>(session: { getSnapshot(): T; subscribe(listener: () => void): () => void }, ready: (state: T) => boolean) {
  if (ready(session.getSnapshot())) return;
  await new Promise<void>((resolve) => {
    const unsubscribe = session.subscribe(() => {
      if (!ready(session.getSnapshot())) return;
      unsubscribe();
      resolve();
    });
  });
}

function slot(read: () => Promise<unknown>, write: PluginKV["set"] = vi.fn()): PluginKV {
  return {
    async get<T>(_key: string, accepts: (value: unknown) => value is T) {
      const value = await read();
      return accepts(value) ? value : undefined;
    },
    set: write,
    delete: vi.fn(),
  };
}

it("saves only display settings in order across a late load, slow write and recreation", async () => {
  const load = deferred<unknown>();
  const writing = deferred<void>();
  const finish = deferred<void>();
  let saved: unknown;
  const write = vi.fn<PluginKV["set"]>().mockImplementationOnce(async (_key, value) => {
    writing.resolve();
    await finish.promise;
    saved = value;
  }).mockImplementation(async (_key, value) => { saved = value; });
  const kv = slot(() => saved ? Promise.resolve(saved) : load.promise, write);
  const storage: PluginStorage = { workspace: vi.fn(() => kv), global: slot(vi.fn()) };
  const first = createSession(fixture(), panel, storage);
  await until(first, s => !!s.snapshot);
  first.setDraft("private");
  first.setDiffMode("split");
  first.setWrap(false);
  first.setTagOrder("oldest");
  load.resolve({ diffMode: "inline", wrap: true, sidebarCollapsed: true, folded: ["tags"], tagOrder: "nameAsc", query: "private" });
  await writing.promise;
  expect(first.getSnapshot()).toMatchObject({ diffMode: "split", wrap: false, sidebarCollapsed: true, tagOrder: "oldest" });
  expect(first.getSnapshot().folded).toEqual(new Set(["tags"]));
  first.fold(new Set(["branches"]));
  first.setGraphWidths({ graph: 135, author: 160 });
  first.setGroupHeights({ branches: 1.5, tags: 3 });
  first.setMessageHeight(185);
  first.dispose();
  const second = createSession(fixture(), panel, storage);
  await until(second, s => !!s.snapshot);
  expect(write).toHaveBeenCalledOnce();
  finish.resolve();
  await until(second, s => s.diffMode === "split");
  expect(storage.workspace).toHaveBeenCalledWith({ id: "ws", instance: "one" });
  expect(write).toHaveBeenCalledTimes(2);
  expect(saved).toEqual({
    diffMode: "split", wrap: false, sidebarCollapsed: true, folded: ["branches"], tagOrder: "oldest",
    graphWidths: { graph: 135, author: 160 }, groupHeights: { branches: 1.5, tags: 3 }, messageHeight: 185,
  });
  expect(second.getSnapshot()).toMatchObject({ draft: "", wrap: false, sidebarCollapsed: true, tagOrder: "oldest",
    graphWidths: { graph: 135, author: 160 }, groupHeights: { branches: 1.5, tags: 3 } });
  expect(second.getSnapshot().folded).toEqual(new Set(["branches"]));
  expect(second.getSnapshot().messageHeight).toBe(185);
  second.setMessageHeight(undefined);
  expect(second.getSnapshot().messageHeight).toBeUndefined();
  await vi.waitFor(() => expect(saved).not.toHaveProperty("messageHeight"));
  second.dispose();
});

it("restores newest-first sorting from a saved name order", () => {
  expect(readPreferences({ tagOrder: "nameDesc" }).tagOrder).toBe("newest");
});

it("isolates late workspace preferences and rejects malformed fields independently", async () => {
  const load = deferred<unknown>();
  const old = slot(() => load.promise);
  const fresh = slot(async () => ({
    diffMode: "bad", wrap: 0, sidebarCollapsed: "yes", folded: ["tags", "invalid", 123], tagOrder: "bad",
    graphWidths: { graph: -1, refs: 160, author: 90000 }, groupHeights: { branches: 3, tags: -1 },
  }));
  const storage: PluginStorage = { workspace: ref => ref.id === "ws" ? old : fresh, global: slot(vi.fn()) };
  const session = createSession(fixture(), panel, storage);
  session.toggleSidebar();
  session.setDiffMode("file");
  session.setTagOrder("oldest");
  session.update({ ...panel, workspace: { ...panel.workspace, id: "different" } });
  expect(session.getSnapshot()).toMatchObject({ diffMode: "hunks", sidebarCollapsed: false, tagOrder: "newest" });
  await until(session, s => s.graphWidths?.refs === 160);
  load.resolve({ diffMode: "inline", wrap: false, tagOrder: "oldest" });
  const previous = createSession(fixture(), panel, storage);
  await until(previous, s => s.wrap === false);
  expect(session.getSnapshot()).toMatchObject({ diffMode: "hunks", wrap: true, sidebarCollapsed: false, tagOrder: "newest" });
  expect(session.getSnapshot().folded).toEqual(new Set(["tags"]));
  expect(session.getSnapshot().graphWidths).toEqual({ refs: 160 });
  expect(session.getSnapshot().groupHeights).toEqual({ branches: 3 });
  expect(old.set).toHaveBeenCalledOnce();
  expect(fresh.set).not.toHaveBeenCalled();
  previous.dispose();
  session.dispose();
});

it("keeps local display choices when workspace storage is unavailable", async () => {
  const failing = slot(async () => { throw new Error("offline"); }, async () => { throw new Error("offline"); });
  const storage: PluginStorage = { workspace: () => failing, global: slot(vi.fn()) };
  const session = createSession(fixture(), panel, storage);
  session.setDiffMode("inline");
  session.toggleSidebar();
  await until(session, s => !!s.snapshot);
  expect(session.getSnapshot()).toMatchObject({ diffMode: "inline", wrap: true, sidebarCollapsed: true });
  session.dispose();
});

const syncSnapshot: GitSnapshot = {
  ...snapshot("root", "first", { kind: "branch", branch: "main", oid: "a".repeat(40) }),
  repository: { graphVersion: "g", ahead: null, behind: null, refs: [], upstream: null, resolved: [], operation: { kind: "none" } },
};
const syncOption = { intentId: "private", remote: "origin", address: "https://example.test/a",
  access: "systemCredentials", reference: "refs/heads/main", reason: "chooseAccess", primary: false } as const;
const catalog = { scope: "root", version: "first", fetch: [syncOption], pull: [syncOption], push: [], fetchAll: null };

it("merges early sync choices with the saved destination and access, even when the panel closes during loading", async () => {
  const git = fixture();
  git.snapshot.mockResolvedValue(ok(syncSnapshot));
  git.syncOptions.mockResolvedValue(ok(catalog));
  const load = deferred<unknown>();
  let saved: unknown;
  const kv = slot(() => saved ? Promise.resolve(saved) : load.promise, async (_key, value) => { saved = value; });
  const storage: PluginStorage = { workspace: () => kv, global: slot(vi.fn()) };
  const first = createSession(git, panel, storage);
  await until(first, s => !!s.sync?.ok);
  first.chooseSync(syncSnapshot, { pull: "ffOnly" });
  first.dispose();
  const access = [{ remote: "fork", address: "https://example.test/b", direction: "fetch", access: "systemCredentials" }];
  load.resolve({ syncSettings: [[scope("root").checkoutId, { remote: "fork", access, pull: "rebase" }]] });
  const next = createSession(git, panel, storage);
  await until(next, s => !!s.sync?.ok && !!s.syncSettings?.size);
  expect(next.getSnapshot().syncPreferences).toEqual({ remote: "fork", access, pull: "ffOnly" });
  next.dispose();
});

it("keeps explicit sync choices within one checkout, without saving a grant or starting a contact", async () => {
  const git = fixture();
  git.snapshot.mockResolvedValue(ok(syncSnapshot));
  git.syncOptions.mockResolvedValue(ok(catalog));
  let saved: unknown;
  const kv = slot(async () => saved, async (_key, value) => { saved = value; });
  const storage: PluginStorage = { workspace: () => kv, global: slot(vi.fn()) };
  const first = createSession(git, panel, storage);
  await until(first, s => !!s.sync?.ok);
  first.chooseSync(syncSnapshot, { kind: "fetch", option: syncOption });
  first.chooseSync(syncSnapshot, { pull: "rebase" });
  first.dispose();
  const second = createSession(git, panel, storage);
  await until(second, s => s.syncPreferences?.pull === "rebase" && !!s.sync?.ok);
  expect(JSON.stringify(saved)).not.toContain("private");
  expect(git.syncOptions).toHaveBeenLastCalledWith("root", "first", {
    pull: "rebase", remote: "origin",
    access: [{ remote: "origin", address: syncOption.address, direction: "fetch", access: "systemCredentials" }],
  });
  git.discover.mockResolvedValueOnce(ok({ ...scope("root"), checkoutId: "b".repeat(64) }));
  second.invalidate("root", "changed");
  await until(second, s => !!s.sync?.ok);
  expect(git.syncOptions).toHaveBeenLastCalledWith("root", "first", { remote: null, pull: "ffOnly", access: [] });
  expect(git.startSync).not.toHaveBeenCalled();
  second.dispose();
});

it("rejects replaced sync grants and keeps the partial pull receipt after a single cancelled request", async () => {
  const git = fixture();
  git.snapshot.mockResolvedValue(ok(syncSnapshot));
  const old = deferred<Awaited<ReturnType<GitOperations["syncOptions"]>>>();
  git.syncOptions.mockReturnValueOnce(old.promise).mockResolvedValue(ok(catalog));
  const result = deferred<Awaited<ReturnType<GitOperations["startSync"]>>>();
  git.startSync.mockReturnValueOnce(result.promise);
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  session.chooseSync(syncSnapshot, { pull: "merge" });
  await until(session, s => !!s.sync?.ok);
  old.resolve(ok({ ...catalog, pull: [{ ...syncOption, intentId: "expired" }] }));
  await old.promise;
  const click = new MouseEvent("click");
  session.startSync(syncSnapshot, "pull", "expired", click);
  const done = session.startSync(syncSnapshot, "pull", syncOption.intentId, click);
  session.startSync(syncSnapshot, "pull", syncOption.intentId, click);
  expect(git.startSync).toHaveBeenCalledExactlyOnceWith("root", "first", syncOption.intentId, click);
  session.cancelSync();
  session.cancelSync();
  expect(git.cancelSync).toHaveBeenCalledExactlyOnceWith("root", syncOption.intentId);
  const partial = { outcome: "partial", updated: 1, fetched: ["origin"], failure: "remoteCancelled" } as const;
  result.resolve({ ok: true, value: { ...partial, fetched: ["origin"] }, receiptId: "one" });
  await done;
  expect(session.getSnapshot().recent?.[0]).toMatchObject({ command: "pull", sync: partial, receiptId: "one" });
  session.dispose();
});

it("publishes a current branch plan once and reconciles a lost reply on reopening", async () => {
  const git = fixture();
  const target = "a".repeat(40);
  const initial: GitSnapshot = {
    ...snapshot("root", "first", { kind: "detached", oid: target }),
    repository: { graphVersion: "g", ahead: null, behind: null, refs: [], upstream: null, resolved: [], operation: { kind: "none" } },
  };
  const plan = {
    scope: initial.scope, version: initial.version, token: "once", kind: "branch", head: target,
    action: { kind: "create", name: "work" }, target, branch: null, reference: null,
  } as const;
  git.snapshot.mockResolvedValueOnce(ok(initial));
  const response = deferred<Awaited<ReturnType<GitOperations["startPlan"]>>>();
  git.startPlan.mockReturnValueOnce(response.promise);
  const session = createSession(git, panel);
  await until(session, s => s.snapshot === initial);
  const click = new MouseEvent("click");
  session.startPlan(initial, { ...plan, version: "older" }, click);
  expect(git.startPlan).not.toHaveBeenCalled();
  const done = session.startPlan(initial, plan, click);
  session.startPlan(initial, plan, click);
  expect(git.startPlan).toHaveBeenCalledExactlyOnceWith("root", "once", click);
  expect(session.getSnapshot().applying).toBe("create");
  session.update({ place: "hidden" });
  git.discover.mockResolvedValueOnce(ok({ ...scope("new"), recovery: {
    kind: "branch", id: "receipt", at: 1, operation: "create", head: target, target, status: "applied",
  }, earlierRecovery: {
    kind: "conflict", id: "previous", at: 1, action: { kind: "continue" }, stopped: false, status: "unknown",
  } }));
  session.update(panel);
  await until(session, s => s.scope?.scope === "new");
  response.resolve({ ...ok("unknown" as const), receiptId: "receipt" });
  await done;
  expect(session.getSnapshot().recent).toMatchObject([
    { action: "operation", command: "create", outcome: "completed", previousHead: target, receiptId: "receipt" },
    { action: "operation", command: "continue", outcome: "unknown", receiptId: "previous" },
  ]);
  expect(git.startPlan).toHaveBeenCalledOnce();
  session.dispose();
});

it.each([
  ["completed", "main", true], ["unknown", "main", false], ["partial", "main", false], ["completed", "other", false],
] as const)("moves drafts only for a confirmed current branch rename (%s, %s)", async (outcome, branch, moved) => {
  const git = fixture();
  const oid = "a".repeat(40);
  const initial: GitSnapshot = {
    ...snapshot("root", "first", { kind: "branch", branch: "main", oid }),
    repository: { graphVersion: "g", ahead: null, behind: null, refs: [], upstream: null, resolved: [], operation: { kind: "none" } },
  };
  const plan = {
    scope: initial.scope, version: initial.version, token: "rename", kind: "branch", head: oid,
    action: { kind: "rename", name: "next" }, target: oid, branch: "main", reference: "refs/heads/" + branch,
  } as const;
  const after = deferred<GitResult<GitSnapshot>>();
  git.snapshot.mockResolvedValueOnce(ok(initial)).mockReturnValueOnce(after.promise);
  git.startPlan.mockResolvedValueOnce(ok(outcome));
  const session = createSession(git, panel);
  await until(session, s => s.snapshot === initial);
  session.setDraft("start");
  session.setCommitOptions({ amend: false, sign: true });
  const done = session.startPlan(initial, plan, new MouseEvent("click"));
  await until(session, s => s.loading);
  session.setDraft("edited during refresh");
  after.resolve(ok(snapshot("root", "renamed", { kind: "branch", branch: "next", oid })));
  await done;
  expect(session.getSnapshot().draft).toBe(moved ? "edited during refresh" : "");
  expect(session.getSnapshot().options?.sign).toBe(moved ? true : undefined);
  git.snapshot.mockResolvedValueOnce(ok({ ...initial, version: "again" }));
  session.refresh();
  await until(session, s => s.snapshot?.version === "again");
  expect(session.getSnapshot().draft).toBe(moved ? "" : "edited during refresh");
  expect(session.getSnapshot().options?.sign).toBe(moved ? undefined : true);
  session.dispose();
});

it("refreshes the reminder after a clear without reporting a successful rebase", async () => {
  const git = fixture();
  const head = "b".repeat(40);
  const initial: GitSnapshot = {
    ...snapshot("root", "first", { kind: "branch", branch: "main", oid: head }),
    repository: { graphVersion: "g", ahead: null, behind: null, refs: [], upstream: null, resolved: [],
      operation: { kind: "rewrite", status: { kind: "recoverable", id: "interrupted" } } },
  };
  git.snapshot.mockResolvedValueOnce(ok(initial));
  git.discover.mockResolvedValueOnce(ok(scope("root"))).mockResolvedValueOnce(ok(scope("reopened")));
  git.startPlan.mockResolvedValueOnce(ok("completed" as const));
  const session = createSession(git, panel);
  await until(session, state => state.snapshot === initial);
  await session.startPlan(initial, {
    scope: "root", version: "first", token: "clear", kind: "rebase", relation: "current",
    head, branch: "main", target: head, reference: null, commits: [], published: false,
    rewrite: { steps: [], groups: [], acknowledge: "interrupted" },
  }, new MouseEvent("click"));
  await until(session, state => state.scope?.scope === "reopened");
  expect(session.getSnapshot().recent).toMatchObject([
    { action: "operation", command: "clearRewrite", outcome: "completed", previousHead: undefined },
  ]);
  session.dispose();
});

async function writing() {
  const git = fixture();
  const initial: GitSnapshot = {
    ...snapshot("root", "first"),
    changes: [{ path: "new", staged: "?", unstaged: "?", detail: { kind: "untracked" } }],
    repository: { graphVersion: "v", ahead: null, behind: null, refs: [], upstream: null, resolved: [], operation: { kind: "none" } },
  };
  git.snapshot.mockResolvedValueOnce(ok(initial));
  const notice = deferred<GitResult<"changed">>();
  git.waitForChange.mockReturnValueOnce(notice.promise);
  const result = deferred<GitResult<GitIndexResult>>();
  git.changeIndex.mockReturnValueOnce(result.promise);
  const session = createSession(git, panel);
  await until(session, s => s.snapshot === initial);
  const click = new MouseEvent("click");
  const done = session.changeIndex(initial, "stage", { kind: "files", indices: [0] }, click);
  const [scope, version, action, selection, native, signal, publishing] = git.changeIndex.mock.calls[0];
  expect([scope, version, action, selection]).toEqual(["root", "first", "stage", { kind: "files", indices: [0] }]);
  expect(native).toBe(click);
  return { git, session, initial, signal, publishing, result, done, notice };
}

it.each(["cancel", "inactive", "hide", "retarget", "dispose"])("aborts preparation on %s and isolates late replies", async how => {
  const { session, git, initial, signal, result, done } = await writing();
  expect(session.getSnapshot().index?.kind).toBe("preparing");
  await session.changeIndex(initial, "stage", { kind: "files", indices: [0] }, new MouseEvent("click"));
  expect(git.changeIndex).toHaveBeenCalledOnce();
  if (how === "cancel") session.cancelIndex();
  if (how === "inactive") session.update({ ...panel, interactive: false });
  if (how === "hide") session.update({ place: "hidden" });
  if (how === "retarget") session.select("review");
  if (how === "dispose") session.dispose();
  expect(signal.aborted).toBe(true);
  result.resolve(how === "hide" ? { ok: false, error: "revoked" } : ok("cancelled"));
  await done;
  expect(session.getSnapshot().index).toBeUndefined();
  if (how === "inactive" || how === "cancel") {
    expect(session.getSnapshot().recent?.[0].outcome).toBe("cancelled");
  } else {
    expect(session.getSnapshot().recent?.length ?? 0).toBe(0);
  }
  if (how === "hide") {
    session.update(panel);
    expect(session.getSnapshot().recent).toEqual([]);
    await until(session, s => !!s.snapshot);
    expect(session.getSnapshot().recent?.[0].outcome).toBe("cancelled");
  }
  session.dispose();
});

it("reports a late publication without reopening a scope revoked by the watcher", async () => {
  const { session, git, publishing, notice, signal, result, done } = await writing();
  publishing("plan");
  notice.resolve({ ok: false, error: "revoked" });
  await until(session, s => s.failure === "revoked");
  expect(signal.aborted).toBe(false);
  result.resolve(ok("applied"));
  await done;
  expect(session.getSnapshot().recent?.[0]?.outcome).toBe("applied");
  expect(session.getSnapshot().scope).toBeUndefined();
  expect(session.getSnapshot().failure).toBe("revoked");
  expect(git.discover).toHaveBeenCalledOnce();
  expect(git.snapshot).toHaveBeenCalledOnce();
  session.dispose();
});

it("refreshes on an error and refuses the old row even when the scope is unchanged", async () => {
  const { session, git, initial, result, done } = await writing();
  git.snapshot.mockResolvedValueOnce(ok({ ...initial, version: "second" }));
  result.resolve({ ok: false, error: "stale" });
  await done;
  await until(session, s => s.snapshot?.version === "second");
  expect(session.getSnapshot().recent?.[0]).toMatchObject({ action: "stage", count: 1, outcome: "stale" });
  await session.changeIndex(initial, "stage", { kind: "files", indices: [0] }, new MouseEvent("click"));
  expect(git.changeIndex).toHaveBeenCalledOnce();
  session.dispose();
});

it("keeps an unknown publication with its checkout and never retries it", async () => {
  const { session, git, signal, publishing, result, done } = await writing();
  publishing("plan");
  session.cancelIndex();
  session.update({ ...panel, interactive: false });
  expect(session.getSnapshot().index?.kind).toBe("publishing");
  git.discover.mockResolvedValueOnce(ok(scope("other")));
  session.select("review");
  await until(session, s => s.snapshot?.scope === "other");
  expect(signal.aborted).toBe(false);
  result.resolve(ok("unknown"));
  await done;
  expect(session.getSnapshot().recent).toEqual([]);
  expect(git.snapshot.mock.calls).toEqual([["root"], ["other"]]);
  session.select();
  await until(session, s => s.snapshot?.scope === "root");
  expect(session.getSnapshot().recent?.[0].outcome).toBe("unknown");
  expect(git.changeIndex).toHaveBeenCalledOnce();
  session.dispose();
});

it.each(["before", "after", "diverged", "unknown", "applied", "failed"] as const)(
  "restores a %s receipt once and forgets it on checkout replacement", async status => {
    const git = fixture();
    const recovery = { kind: "receipt", id: "plan", at: 123, action: "unstage", lines: true, count: 2, status } as const;
    git.discover.mockResolvedValue(ok({ ...scope("root"), recovery }));
    const session = createSession(git, panel);
    await until(session, s => !!s.snapshot);
    session.update({ place: "hidden" });
    session.update(panel);
    await until(session, s => !!s.snapshot);
    expect(session.getSnapshot().recent).toMatchObject([{
      recovered: status, at: 123, action: "unstage", count: 2, unit: "lines",
      outcome: status === "applied" || status === "failed" ? status : "unknown",
    }]);
    git.discover.mockResolvedValueOnce(ok(scope("replacement")));
    session.invalidate("root", "changed");
    await until(session, s => s.snapshot?.scope === "replacement");
    expect(session.getSnapshot().recent).toEqual([]);
    expect(git.changeIndex).not.toHaveBeenCalled();
    session.dispose();
  },
);

it("rediscovers a lost push dismissal behind a newer index receipt without retrying", async () => {
  const git = fixture();
  const earlierRecovery = { kind: "push", id: "push", at: 1, operation: "publishTag", status: "unknown" } as const;
  const recovery = { kind: "receipt", id: "stage", at: 2, action: "stage", lines: false, count: 1, status: "unknown" } as const;
  const pendingPushes = [{ id: "push", remote: "origin", at: 1, reference: "refs/tags/v1", before: null, after: "a".repeat(40) }];
  git.discover.mockResolvedValueOnce(ok({ ...scope("old"), recovery, earlierRecovery, pendingPushes }))
    .mockResolvedValueOnce(ok({ ...scope("new"), recovery, pendingPushes: [] }));
  git.acknowledgePush.mockRejectedValueOnce(new Error("reply lost"));
  const session = createSession(git, panel);
  await until(session, s => s.snapshot?.scope === "old");
  expect(session.getSnapshot().recent).toMatchObject([{ receiptId: "stage" }, { receiptId: "push" }]);
  const current = session.getSnapshot().snapshot;
  if (!current) throw new Error("Missing snapshot");
  expect(await session.dismissPush(current, "push", new MouseEvent("click"))).toBe(false);
  session.refresh();
  expect(git.discover).toHaveBeenCalledTimes(2);
  await until(session, s => s.snapshot?.scope === "new");
  expect(session.getSnapshot().scope?.pendingPushes).toEqual([]);
  expect(session.getSnapshot().recent).toMatchObject([{ receiptId: "stage" }]);
  expect(git.acknowledgePush).toHaveBeenCalledOnce();
  expect(git.startPlan).not.toHaveBeenCalled();
  session.dispose();
});

it("rechecks an index lock on refresh without replaying the interrupted write", async () => {
  const git = fixture();
  const earlierRecovery = { kind: "commit", id: "request", at: 1, oid: "c".repeat(40),
    status: "before", index: "same" } as const;
  const recovery = { kind: "receipt", id: "plan", at: 2, action: "stage", lines: false, count: 1, status: "failed" } as const;
  git.discover.mockResolvedValueOnce(ok({ ...scope("locked"), recovery, earlierRecovery, indexLocked: true }))
    .mockResolvedValueOnce(ok({ ...scope("open"), recovery, earlierRecovery }));
  const session = createSession(git, panel);
  await until(session, s => s.snapshot?.scope === "locked");
  expect(session.getSnapshot().recent).toMatchObject([{ recovered: "failed" }, { recovered: "before" }]);
  session.refresh();
  await until(session, s => s.snapshot?.scope === "open");
  expect(session.getSnapshot().scope?.indexLocked).toBeUndefined();
  expect(git.changeIndex).not.toHaveBeenCalled();
  expect(git.commit).not.toHaveBeenCalled();
  session.dispose();
});

it("retains a confirmed receipt if publication loses its reply after reopening", async () => {
  const { session, git, publishing, result, done } = await writing();
  publishing("plan");
  session.update({ place: "hidden" });
  git.discover.mockResolvedValueOnce(ok({ ...scope("new"), recovery: {
    kind: "receipt", id: "plan", at: 123, action: "stage", lines: false, count: 1, status: "applied",
  } }));
  session.update(panel);
  await until(session, s => !!s.snapshot);
  result.resolve(ok("unknown"));
  await done;
  expect(session.getSnapshot().recent).toMatchObject([{ outcome: "applied", at: 123 }]);
  expect(git.changeIndex).toHaveBeenCalledOnce();
  session.dispose();
});

it.each(["snapshot", "waitForChange"] as const)("keeps verified commit evidence on %s failure but not on revocation", async read => {
  const git = fixture();
  const recovery = { kind: "commit", id: "request", at: 123, oid: "c".repeat(40), status: "after", index: "changed" } as const;
  git.discover.mockResolvedValue(ok({ ...scope("root"), recovery }));
  git[read].mockResolvedValueOnce({ ok: false, error: "unavailable" });
  const session = createSession(git, panel);
  await until(session, s => s.failure === "unavailable");
  expect(session.getSnapshot().recent).toMatchObject([{ recovered: "after", index: "changed" }]);
  git.snapshot.mockResolvedValueOnce({ ok: false, error: "revoked" });
  session.refresh();
  await until(session, s => s.failure === "revoked");
  expect(session.getSnapshot().recent).toEqual([]);
  session.dispose();
});

it.each(["revoked", "replacement", "reply last"] as const)("hides a recovered edit across checkout changes (%s)", async next => {
  const { session, git, publishing, result, done } = await writing();
  publishing("plan");
  session.update({ place: "hidden" });
  git.discover.mockResolvedValueOnce(ok({ ...scope("new"), recovery: {
    kind: "receipt", id: "plan", at: 123, action: "stage", lines: false, count: 1, status: "applied",
  } }));
  session.update(panel);
  await until(session, s => !!s.snapshot);
  if (next !== "reply last") {
    result.resolve(ok("applied"));
    await done;
  }
  expect(session.getSnapshot().recent).toMatchObject([{ outcome: "applied" }]);
  session.update({ place: "hidden" });
  git.discover.mockResolvedValueOnce(next === "revoked" ? { ok: false, error: "revoked" } : ok(scope("other")));
  session.update(panel);
  expect(session.getSnapshot().recent).toEqual([]);
  await until(session, s => !s.loading);
  if (next === "reply last") {
    result.resolve(ok("applied"));
    await done;
  }
  expect(session.getSnapshot().recent).toEqual([]);
  session.dispose();
});

it("rereads the reopened checkout when an earlier publication finishes", async () => {
  const { session, git, publishing, signal, result, done } = await writing();
  publishing("plan");
  session.update({ place: "hidden" });
  git.discover.mockResolvedValueOnce(ok(scope("reopened")));
  session.update(panel);
  await until(session, s => s.snapshot?.scope === "reopened");
  expect(signal.aborted).toBe(false);
  result.resolve(ok("applied"));
  await done;
  expect(session.getSnapshot().recent?.[0].outcome).toBe("applied");
  expect(git.snapshot.mock.calls).toEqual([["root"], ["reopened"], ["reopened"]]);
  session.dispose();
});

it("releases a late discovery without starting work or displacing the new workspace", async () => {
  const git = fixture();
  const old = deferred<GitResult<GitScope>>();
  git.discover.mockReturnValueOnce(old.promise).mockResolvedValueOnce(ok(scope("next")));
  const first = createSession(git, panel);
  first.update({ place: "hidden" });
  expect(git.discover.mock.calls[0][2]?.aborted).toBe(true);
  const workspace = {
    ...panel.workspace, id: "two", instance: "second",
    panes: [{ id: "pane", name: "Pane", agentType: "codex", team: "review" }],
  };
  const second = createSession(git, { ...panel, workspace, selectedPaneId: "pane" });
  expect(git.discover).toHaveBeenLastCalledWith({ id: "two", instance: "second" }, "review", expect.any(AbortSignal));
  old.resolve(ok(scope("old")));
  await until(second, (s) => !!s.snapshot);
  expect(git.close.mock.calls).toEqual([["old"]]);
  expect(git.snapshot.mock.calls).toEqual([["next"]]);
  expect(git.waitForChange.mock.calls).toEqual([["next"]]);
  first.dispose();
  second.dispose();
  second.dispose();
  expect(git.close.mock.calls).toEqual([["old"], ["next"]]);
});

it("cancels the pending selection on a target change and on disposal", () => {
  const git = fixture();
  const session = createSession(git, panel);
  session.select("review");
  expect(git.discover.mock.calls[0][2]?.aborted).toBe(true);
  expect(git.discover.mock.calls[1][2]?.aborted).toBe(false);
  session.dispose();
  expect(git.discover.mock.calls[1][2]?.aborted).toBe(true);
});

it("preserves input across window moves and coalesces changes while a manual read is pending", async () => {
  const git = fixture();
  const changed = deferred<GitResult<"changed">>();
  git.waitForChange.mockReturnValueOnce(changed.promise);
  const session = createSession(git, panel);
  await until(session, (s) => !!s.snapshot);
  session.setDraft("message");
  const pending = deferred<GitResult<GitSnapshot>>();
  git.snapshot.mockReturnValueOnce(pending.promise).mockResolvedValueOnce(ok(snapshot("root", "latest")));
  session.refresh();
  session.update({ ...panel, place: "window", interactive: false });
  session.update(panel);
  expect(session.getSnapshot()).toMatchObject({ draft: "message", loading: true });
  expect(git.discover).toHaveBeenCalledOnce();
  expect(git.waitForChange).toHaveBeenCalledOnce();
  changed.resolve(ok("changed"));
  session.refresh();
  expect(git.snapshot).toHaveBeenCalledTimes(2);
  pending.resolve(ok(snapshot("root", "before")));
  await until(session, (s) => s.snapshot?.version === "latest");
  expect(git.snapshot).toHaveBeenCalledTimes(3);
  expect(git.waitForChange).toHaveBeenCalledTimes(2);
  expect(session.getSnapshot()).toMatchObject({ draft: "message", loading: false });
  session.dispose();
});

function staged() {
  const git = fixture();
  const file = { mode: 0o100644, oid: "c".repeat(40) };
  git.snapshot.mockImplementation(async id => ok<GitSnapshot>({
    ...snapshot(id, "version"),
    changes: [{ path: "notes", staged: "M", unstaged: ".", detail: {
      kind: "tracked", sub: "N...", head: file, index: file, worktreeMode: file.mode, movement: null,
    } }],
    repository: { graphVersion: "g", ahead: null, behind: null, refs: [], upstream: null, resolved: [], operation: { kind: "none" } },
  }));
  return git;
}

it.each([false, true])("tracks only the applied index plan across Stage and Unstage (same-path replacement %s)", async replaced => {
  const git = staged();
  git.commitRequirements.mockResolvedValue(ok({ hooks: false, signing: false }));
  const base = await git.snapshot("root");
  if (!base.ok) throw new Error("Missing snapshot");
  const file = (hex: string) => ({ mode: 0o100644, oid: hex.repeat(40) });
  const head = file("a");
  const before = file("b");
  const after = file("d");
  const row = (index: typeof head, worktreeMode = head.mode) => ({
    path: "notes", staged: index === head ? "." : "M", unstaged: "M",
    detail: { kind: "tracked" as const, sub: "N...", head, index, worktreeMode, movement: null },
  });
  const next = (version: string, index: typeof head, mode?: number): GitSnapshot => ({
    ...base.value, version, changes: [row(index, mode), { ...row(before), path: "other" }],
  });
  const initial = next("start", before);
  const working = next("working", before, 0o100755);
  const unstaged = next("unstaged", head);
  const latest = next("staged", replaced ? file("e") : after);
  git.snapshot.mockResolvedValueOnce(ok(initial)).mockResolvedValueOnce(ok(working))
    .mockResolvedValueOnce(ok(unstaged)).mockResolvedValueOnce(ok(latest));
  git.changeIndex.mockImplementation(async (_scope, _version, action, _selection, _click, _signal, publishing) => {
    publishing("receipt", [action === "unstage" ? { path: "notes", before, after: head } : { path: "notes", before: head, after }]);
    return ok("applied" as const);
  });
  const session = createSession(git, panel);
  await until(session, state => state.snapshot === initial);
  session.setDraft("Keep my draft");
  await until(session, state => canCommit(state));
  session.refresh();
  await until(session, state => state.snapshot === working && typeof state.requirements === "object");
  expect(canCommit(session.getSnapshot())).toBe(true);
  const selection = { kind: "files" as const, indices: [0] };
  const click = new MouseEvent("click");
  await session.changeIndex(working, "unstage", selection, click);
  await until(session, state => state.snapshot === unstaged);
  expect(canCommit(session.getSnapshot())).toBe(true);
  await session.changeIndex(unstaged, "stage", selection, click);
  await until(session, state => state.snapshot === latest);
  session.setDraft("Keep my edited draft");
  expect(canCommit(session.getSnapshot())).toBe(!replaced);
  if (replaced) {
    await session.commit(latest, click);
    await session.commit(working, click, "preview");
    expect(git.commit).not.toHaveBeenCalled();
    expect(session.getSnapshot().draft).toBe("Keep my edited draft");
  }
  session.dispose();
});

it("keeps an uncertain commit visible even if the watch fails before the reply", async () => {
  const git = staged();
  const result = deferred<GitResult<{ kind: "unknown" }>>();
  const notice = deferred<GitResult<"changed">>();
  const allowed = { hooks: false, signing: false };
  git.waitForChange.mockReturnValueOnce(notice.promise);
  git.commitRequirements.mockResolvedValue(ok(allowed));
  git.commit.mockReturnValueOnce(result.promise);
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  session.setDraft("Keep my draft");
  await until(session, s => s.requirements === allowed);
  const initial = session.getSnapshot().snapshot;
  if (!initial) throw new Error("Missing snapshot");
  const pending = session.commit(initial, new MouseEvent("click"));
  notice.resolve({ ok: false, error: "unavailable" });
  await until(session, s => !!s.failure);
  result.resolve(ok({ kind: "unknown" }));
  await pending;
  expect(session.getSnapshot().recent?.[0]).toMatchObject({ action: "commit", outcome: "unknown" });
  session.refresh();
  await until(session, s => !!s.snapshot);
  expect(session.getSnapshot().draft).toBe("Keep my draft");
  expect(git.commit).toHaveBeenCalledOnce();
  session.dispose();
});

it("reconciles an unconfirmed commit by receipt without trusting an index match or reissuing the write", async () => {
  const git = staged();
  const allowed = { hooks: false, signing: false };
  git.commitRequirements.mockResolvedValue(ok(allowed));
  git.commit.mockResolvedValueOnce({ ...ok({ kind: "unknown" } as const), receiptId: "attempt" });
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  session.setDraft("Do not replay");
  await until(session, s => s.requirements === allowed);
  const initial = session.getSnapshot().snapshot;
  if (!initial) throw new Error("Missing snapshot");
  await session.commit(initial, new MouseEvent("click"));
  const receipt = { kind: "commit", id: "attempt", at: 123, oid: "c".repeat(40) } as const;
  git.discover.mockResolvedValueOnce(ok({ ...scope("again"), recovery: {
    ...receipt, status: "after", index: "changed",
  } }));
  session.refresh();
  await until(session, s => s.snapshot?.scope === "again");
  expect(session.getSnapshot().recent).toMatchObject([{
    action: "commit", at: 123, oid: receipt.oid, recovered: "after", index: "changed", outcome: "unknown",
  }]);
  expect(session.getSnapshot().draft).toBe("Do not replay");
  git.discover.mockResolvedValueOnce(ok(scope("different")));
  session.invalidate("again", "changed");
  await until(session, s => s.snapshot?.scope === "different");
  expect(session.getSnapshot().recent).toEqual([]);
  expect(git.commit).toHaveBeenCalledOnce();
  session.dispose();
});

it.each(["replacement", "legacy"])("isolates draft and live Activity at the same path on %s discovery", async mode => {
  const git = staged();
  git.commitRequirements.mockResolvedValue(ok({ hooks: false, signing: false }));
  git.commit.mockResolvedValue(ok({ kind: "unknown" }));
  const first = scope("root");
  if (mode === "legacy") delete first.checkoutId;
  git.discover.mockResolvedValueOnce(ok(first));
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  session.setDraft("Private notes");
  await until(session, canCommit);
  const initial = session.getSnapshot().snapshot;
  if (!initial) throw new Error("Missing snapshot");
  await session.commit(initial, new MouseEvent("click"));
  await until(session, s => !s.loading);
  session.setCommitOptions({ amend: false, sign: true });
  expect(session.getSnapshot().recent).toMatchObject([{ action: "commit", outcome: "unknown" }]);
  session.update({ place: "hidden" });
  const discovery = deferred<GitResult<GitScope>>();
  git.discover.mockReturnValueOnce(discovery.promise);
  session.update({ ...panel, place: "window" });
  expect(session.getSnapshot()).toMatchObject({ recent: [], draft: "", options: undefined });
  const next = { ...first, scope: "new" };
  if (mode === "replacement") next.checkoutId = "b".repeat(64);
  discovery.resolve(ok(next));
  await until(session, s => !!s.snapshot);
  expect(session.getSnapshot()).toMatchObject({ recent: [], draft: "", options: undefined, commitReview: undefined });
  session.dispose();
});

it("keeps a late commit reply with its original checkout after replacement in a window", async () => {
  const git = staged();
  git.commitRequirements.mockResolvedValue(ok({ hooks: false, signing: false }));
  const reply = deferred<GitResult<{ kind: "committed"; oid: string }>>();
  git.commit.mockReturnValueOnce(reply.promise);
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  session.setDraft("Same text");
  await until(session, canCommit);
  const initial = session.getSnapshot().snapshot;
  if (!initial) throw new Error("Missing snapshot");
  const pending = session.commit(initial, new MouseEvent("click"));
  session.update({ place: "hidden" });
  git.discover.mockResolvedValueOnce(ok({ ...scope("replacement"), checkoutId: "b".repeat(64) }));
  session.update({ ...panel, place: "window" });
  await until(session, s => !!s.snapshot);
  expect(session.getSnapshot()).toMatchObject({ committing: false, draft: "", recent: [] });
  session.setDraft("Same text");
  reply.resolve(ok({ kind: "committed", oid: "c".repeat(40) }));
  await pending;
  expect(session.getSnapshot()).toMatchObject({ draft: "Same text", recent: [] });
  expect(git.snapshot).toHaveBeenCalledTimes(2);
  session.update({ place: "hidden" });
  session.update(panel);
  await until(session, s => !!s.snapshot);
  expect(session.getSnapshot()).toMatchObject({ draft: "", recent: [{ action: "commit", outcome: "applied" }] });
  session.dispose();
});

it("lets another checkout work independently while a commit is pending", async () => {
  const git = staged();
  const result = deferred<GitResult<{ kind: "committed"; oid: string }>>();
  const allowed = { hooks: false, signing: false };
  git.commitRequirements.mockResolvedValue(ok(allowed));
  git.commit.mockReturnValueOnce(result.promise);
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  session.setDraft("Root");
  await until(session, s => s.requirements === allowed);
  const initial = session.getSnapshot().snapshot;
  if (!initial) throw new Error("Missing snapshot");
  const pending = session.commit(initial, new MouseEvent("click"));
  git.discover.mockResolvedValueOnce(ok(scope("team")));
  session.select("review");
  await until(session, s => s.snapshot?.scope === "team");
  session.setDraft("Team draft");
  expect(session.getSnapshot()).toMatchObject({ committing: false, draft: "Team draft" });
  result.resolve(ok({ kind: "committed", oid: "c".repeat(40) }));
  await pending;
  expect(session.getSnapshot()).toMatchObject({ draft: "Team draft", recent: [] });
  session.dispose();
});

it("does not submit twice or erase another branch's draft on a late commit reply", async () => {
  const git = staged();
  const result = deferred<GitResult<{ kind: "committed"; oid: string }>>();
  const allowed = { hooks: false, signing: false };
  git.commitRequirements.mockResolvedValue(ok(allowed));
  git.commit.mockReturnValueOnce(result.promise);
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  const initial = session.getSnapshot().snapshot;
  if (!initial) throw new Error("Missing snapshot");
  const other: GitSnapshot = { ...initial, version: "second", head: { kind: "unborn", branch: "other" } };
  git.snapshot.mockResolvedValueOnce(ok(other)).mockResolvedValueOnce(ok(initial));
  session.refresh();
  await until(session, s => s.snapshot === other);
  session.setDraft("Other branch");
  await until(session, s => s.requirements === allowed);
  session.refresh();
  await until(session, s => s.snapshot === initial);
  session.setDraft("First commit");
  await until(session, s => s.requirements === allowed);
  const pending = session.commit(initial, new MouseEvent("click"));
  await session.commit(initial, new MouseEvent("click"));
  expect(git.commit).toHaveBeenCalledOnce();
  git.snapshot.mockResolvedValueOnce(ok(other)).mockResolvedValueOnce(ok(other));
  session.refresh();
  await until(session, s => s.snapshot === other);
  result.resolve(ok({ kind: "committed", oid: "c".repeat(40) }));
  await pending;
  await until(session, s => !s.loading);
  expect(session.getSnapshot()).toMatchObject({ draft: "Other branch", snapshot: other, committing: false });
  session.refresh();
  await until(session, s => s.snapshot?.version === "version");
  expect(session.getSnapshot().draft).toBe("");
  session.dispose();
});

it("drops a pending hook check on hide and checks the restored draft on the new scope", async () => {
  const git = staged();
  const old = deferred<GitResult<{ hooks: boolean; signing: boolean }>>();
  const fresh = { hooks: false, signing: true };
  git.commitRequirements.mockReturnValueOnce(old.promise).mockResolvedValueOnce(ok(fresh));
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  session.setDraft("Prepare notes");
  expect(session.getSnapshot().requirements).toBe("checking");
  session.update({ place: "hidden" });
  expect(session.getSnapshot().requirements).toBeUndefined();
  git.discover.mockResolvedValueOnce(ok(scope("another")));
  session.update(panel);
  await until(session, s => s.requirements === fresh);
  old.resolve(ok({ hooks: true, signing: false }));
  await old.promise;
  await Promise.resolve();
  expect(git.commitRequirements.mock.calls).toEqual([["root"], ["another"]]);
  expect(session.getSnapshot()).toMatchObject({ draft: "Prepare notes", requirements: fresh });
  session.dispose();
});

it("keeps a switch pending until the latest checkout settles and drops late scopes", async () => {
  const git = fixture();
  const teams = [...panel.workspace.teams, { id: "third", cwd: "/third", name: "Third" }];
  const session = createSession(git, { ...panel, workspace: { ...panel.workspace, teams } });
  await until(session, s => !!s.snapshot);
  const old = session.getSnapshot();
  const delayed = deferred<GitResult<GitScope>>();
  const fresh = deferred<GitResult<GitSnapshot>>();
  git.discover.mockReturnValueOnce(delayed.promise).mockResolvedValueOnce(ok(scope("again")));
  git.snapshot.mockReturnValueOnce(fresh.promise);
  session.select("review");
  expect(session.getSnapshot()).toMatchObject({ switching: true, snapshot: undefined, scope: undefined });
  session.select("third");
  await until(session, s => s.scope?.scope === "again");
  delayed.resolve(ok(scope("late")));
  await delayed.promise;
  expect(session.getSnapshot().switching).toBe(true);
  if (old.snapshot) await session.changeIndex(old.snapshot, "stage", { kind: "files", indices: [0] }, new MouseEvent("click"));
  expect(git.changeIndex).not.toHaveBeenCalled();
  fresh.resolve({ ok: false, error: "unavailable" });
  await until(session, s => !s.loading);
  expect(session.getSnapshot()).toMatchObject({ switching: false, failure: "unavailable" });
  expect(git.close.mock.calls).toEqual([["root"], ["late"], ["again"]]);
  session.refresh();
  await until(session, s => !!s.snapshot);
  expect(git.waitForChange.mock.calls).toEqual([["root"], ["root"]]);
  session.dispose();
});

it.each(["hide", "dispose"])("releases a pending handoff on %s and closes its late scope", async reason => {
  const git = fixture();
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  const pending = deferred<GitResult<GitScope>>();
  git.discover.mockReturnValueOnce(pending.promise);
  session.select("review");
  expect(session.getSnapshot().switching).toBe(true);
  if (reason === "hide") session.update({ place: "hidden" });
  else session.dispose();
  pending.resolve(ok(scope("late")));
  await pending.promise;
  await Promise.resolve();
  expect(session.getSnapshot().switching).toBeFalsy();
  expect(git.close.mock.calls).toEqual([["root"], ["late"]]);
  expect(git.waitForChange).toHaveBeenCalledOnce();
  session.dispose();
});

it.each(["removed", "moved", "replaced", "notCheckout"])("returns to the root when the hidden team is %s", async reason => {
  const git = fixture();
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  git.discover.mockResolvedValueOnce(ok(scope("team")));
  session.select("review");
  await until(session, s => s.snapshot?.scope === "team");
  session.update({ place: "hidden" });
  if (reason === "replaced") git.discover.mockResolvedValueOnce(ok({ ...scope("other"), checkoutId: "b".repeat(64) }));
  if (reason === "notCheckout") git.discover.mockResolvedValueOnce({ ok: false, error: "notCheckout" });
  const teams = reason === "removed" ? [] : reason === "moved"
    ? [{ ...panel.workspace.teams[0], cwd: "/new" }] : panel.workspace.teams;
  session.update({ ...panel, workspace: { ...panel.workspace, teams } });
  await until(session, s => s.snapshot?.scope === "root");
  expect(session.getSnapshot().teamId).toBeUndefined();
  expect(git.discover).toHaveBeenLastCalledWith({ id: "ws", instance: "one" }, undefined, expect.any(AbortSignal));
  if (reason === "replaced") expect(git.close).toHaveBeenCalledWith("other");
  expect(git.snapshot.mock.calls.map(([id]) => id)).toEqual(["root", "team", "root"]);
  session.dispose();
});

it.each(["hide", "unavailable", "revoked", "legacy"] as const)("checks checkout identity for team conflict edits during rediscovery (%s)", async reason => {
  const git = fixture();
  const stage = { mode: 0o100644, oid: "a".repeat(40) };
  const data: GitSnapshot = {
    ...snapshot("team", "v"),
    changes: [{ path: "notes", staged: "U", unstaged: "U", detail: {
      kind: "unmerged", sub: "N...", base: stage, ours: stage, theirs: stage, worktreeMode: stage.mode,
    } }],
    repository: { graphVersion: "g", ahead: null, behind: null, refs: [], upstream: null, resolved: [], operation: { kind: "none" } },
  };
  git.graph.mockImplementation(async (scope, version) => ok({ scope, version, rows: [], next: null }));
  git.conflict.mockImplementation(async (scope: string, version: string, index: number) =>
    ok({ scope, version, index, working: "original", token: scope + "-token", blocks: [] }));
  const session = createSession(git, panel);
  const history = createHistory(git, session, new Map());
  const preview = createFilePreview(git, session, history);
  await until(session, s => !!s.snapshot);
  const first = scope("team");
  if (reason === "legacy") delete first.checkoutId;
  git.discover.mockResolvedValueOnce(ok(first));
  git.snapshot.mockResolvedValueOnce(ok(data));
  session.select("review");
  await until(session, s => s.snapshot === data);
  const inputs = preview.reviewInputs;
  preview.open({ kind: "local", key: workingRows(data.changes)[1].key, path: "notes", index: 0,
    scope: "team", version: "v", view: { kind: "conflict", before: "ours", after: "working" } });
  await until(preview, s => !!s?.merge);
  const file = preview.getSnapshot();
  if (!file?.merge) throw new Error("Missing editor");
  preview.mergeControls(file)?.change({ ...file.merge.draft, text: "manual" });
  preview.suspend();
  session.update({ place: "hidden" });
  const pending = deferred<GitResult<GitScope>>();
  const fresh = { ...first, scope: "fresh" };
  if (reason !== "legacy") git.discover.mockReturnValueOnce(pending.promise);
  git.discover.mockResolvedValueOnce(ok(fresh));
  git.snapshot.mockResolvedValueOnce(ok({ ...data, scope: "fresh" }));
  session.update(panel);
  if (reason === "hide") {
    preview.suspend();
    session.update({ place: "hidden" });
    session.update(panel);
    pending.resolve(ok(scope("late")));
  } else if (reason !== "legacy") {
    pending.resolve({ ok: false, error: reason });
    await until(session, s => s.failure === reason);
    session.refresh();
  }
  await until(session, s => s.snapshot?.scope === "fresh");
  expect(git.discover).toHaveBeenLastCalledWith({ id: "ws", instance: "one" }, "review", expect.any(AbortSignal));
  if (reason === "legacy") {
    expect(preview.hasDrafts()).toBe(false);
    expect(preview.reviewInputs).not.toBe(inputs);
    preview.open({ ...file.source, scope: "fresh" });
  }
  await until(preview, s => !!s?.merge);
  expect(preview.getSnapshot()?.merge).toMatchObject({
    draft: { text: reason === "legacy" ? "original" : "manual" }, file: { scope: "fresh", token: "fresh-token" },
  });
  if (reason !== "legacy") expect(preview.reviewInputs).toBe(inputs);
  expect(git.saveResolution).not.toHaveBeenCalled();
  preview.dispose();
  history.dispose();
  session.dispose();
});

it("reopens from fresh facts after hiding and keeps drafts with the selected directory and branch", async () => {
  const git = fixture();
  const notice = deferred<GitResult<"changed">>();
  git.waitForChange.mockReturnValueOnce(notice.promise);
  const session = createSession(git, panel);
  await until(session, (s) => !!s.snapshot);
  session.setDraft("workspace");
  git.discover.mockResolvedValueOnce(ok(scope("team")));
  session.select("review");
  notice.resolve(ok("changed"));
  await until(session, (s) => s.snapshot?.scope === "team");
  expect(session.getSnapshot().draft).toBe("");
  session.setDraft("review draft");
  session.update({ place: "hidden" });
  expect(session.getSnapshot()).toMatchObject({ teamId: "review", loading: false });
  expect(session.getSnapshot().snapshot).toBeUndefined();
  expect(session.getSnapshot().scope).toBeUndefined();
  expect(git.close.mock.calls).toEqual([["root"], ["team"]]);
  session.refresh();
  git.discover.mockResolvedValueOnce(ok(scope("resumed")));
  session.update(panel);
  await until(session, s => s.snapshot?.scope === "resumed");
  expect(session.getSnapshot()).toMatchObject({ teamId: "review", draft: "review draft" });
  session.update({ ...panel, workspace: { ...panel.workspace, teams: [] } });
  expect(session.getSnapshot().failure).toBe("revoked");
  const removed = session.getSnapshot();
  session.select("review");
  expect(session.getSnapshot()).toBe(removed);
  expect(git.discover).toHaveBeenCalledTimes(3);
  git.discover.mockResolvedValueOnce(ok(scope("moved")));
  session.update({ ...panel, workspace: { ...panel.workspace, teams: [{ ...panel.workspace.teams[0], cwd: "/new" }] } });
  await until(session, (s) => s.snapshot?.scope === "moved");
  expect(session.getSnapshot().draft).toBe("");
  expect(git.discover).toHaveBeenLastCalledWith({ id: "ws", instance: "one" }, "review", expect.any(AbortSignal));
  git.discover.mockResolvedValueOnce(ok(scope("back")));
  session.update(panel);
  await until(session, (s) => s.snapshot?.scope === "back");
  expect(session.getSnapshot().draft).toBe("review draft");
  git.snapshot.mockResolvedValueOnce(ok(snapshot("back", "other", { kind: "branch", branch: "other", oid: "a" })));
  session.refresh();
  await until(session, (s) => s.snapshot?.version === "other");
  expect(session.getSnapshot().draft).toBe("");
  session.select();
  await until(session, (s) => s.snapshot?.scope === "root");
  expect(session.getSnapshot().draft).toBe("workspace");
  session.dispose();
});

it.each(["while hidden", "before hiding"])("opens the new team when the stage changes %s", async when => {
  const git = fixture();
  const teams = [...panel.workspace.teams, { id: "other", name: "Other", cwd: "/other" }];
  const first: VisibleView = { ...panel, openTeamId: "review", workspace: { ...panel.workspace, teams } };
  const second: VisibleView = { ...first, openTeamId: "other" };
  git.discover.mockResolvedValueOnce(ok(scope("review")));
  const session = createSession(git, first);
  try {
    expect(git.discover.mock.calls.map(([, team]) => team)).toEqual(["review"]);
    await until(session, s => s.snapshot?.scope === "review");
    session.setDraft("Review draft");
    const late = deferred<GitResult<GitSnapshot>>();
    git.snapshot.mockReturnValueOnce(late.promise);
    session.refresh();
    if (when === "before hiding") {
      session.update({ ...second, interactive: false });
      session.update({ ...second, place: "window" });
      expect(session.getSnapshot()).toMatchObject({ teamId: "review", draft: "Review draft" });
      expect(git.discover).toHaveBeenCalledOnce();
    }

    session.update({ place: "hidden" });
    git.discover.mockResolvedValueOnce(ok(scope("other")));
    session.update(second);
    expect(git.discover.mock.calls.map(([, team]) => team)).toEqual(["review", "other"]);
    expect(session.getSnapshot()).toMatchObject({ teamId: "other", draft: "", scope: undefined, snapshot: undefined });
    await until(session, s => s.snapshot?.scope === "other");
    late.resolve(ok(snapshot("review", "late")));
    await late.promise;
    expect(session.getSnapshot()).toMatchObject({ snapshot: { scope: "other" }, draft: "" });
    expect(git.close.mock.calls).toEqual([["review"]]);
  } finally {
    session.dispose();
  }
});

it("keeps an explicit root in the same team until its checkout is replaced", async () => {
  const git = fixture();
  const team: VisibleView = { ...panel, openTeamId: "review" };
  const session = createSession(git, team);
  try {
    session.select();
    await until(session, s => !!s.snapshot);
    session.setDraft("Root draft");
    session.update({ place: "hidden" });
    session.update(team);
    await until(session, s => !!s.snapshot);
    expect(session.getSnapshot()).toMatchObject({ teamId: undefined, draft: "Root draft" });

    git.snapshot.mockResolvedValueOnce({ ok: false, error: "unavailable" });
    session.refresh();
    await until(session, s => s.failure === "unavailable");
    session.update({ place: "hidden" });
    git.discover.mockResolvedValueOnce(ok({ ...scope("replacement"), checkoutId: "b".repeat(64) }))
      .mockResolvedValueOnce(ok(scope("review")));
    session.update(team);
    await until(session, s => !s.loading);
    expect(session.getSnapshot()).toMatchObject({ teamId: "review", draft: "", snapshot: { scope: "review" } });
    expect(git.discover.mock.calls.map(([, team]) => team)).toEqual(["review", undefined, undefined, undefined, "review"]);
    expect(git.close).toHaveBeenCalledWith("replacement");
  } finally {
    session.dispose();
  }
});

it.each(["folder", "legacy checkout", "setup", "pending"] as const)("reopens an explicitly selected root with %s in the same team", async kind => {
  const git = fixture();
  git.discover.mockResolvedValueOnce(ok(scope("team")));
  const team: VisibleView = { ...panel, openTeamId: "review" };
  const session = createSession(git, team);
  const pending = deferred<GitResult<GitScope>>();
  const folder = { ...scope("root"), extent: kind === "legacy checkout" ? "checkout" as const : "folder" as const };
  delete folder.checkoutId;
  const firstSetup = { cwd: "/repo", run: vi.fn(), close: vi.fn() };
  const nextSetup = { ...firstSetup, close: vi.fn() };
  try {
    await until(session, s => !!s.snapshot);
    if (kind === "pending") git.discover.mockReturnValueOnce(pending.promise);
    else if (kind === "setup") git.discover.mockResolvedValueOnce({ ok: false, error: "notCheckout", setup: firstSetup });
    else git.discover.mockResolvedValueOnce(ok(folder));
    session.select();
    if (kind !== "pending") await until(session, s => !s.loading);
    if (kind === "legacy checkout") session.setDraft("Old draft");

    session.update({ place: "hidden" });
    expect(git.discover.mock.calls[1][2]?.aborted).toBe(kind === "pending");
    if (kind === "setup") git.discover.mockResolvedValueOnce({ ok: false, error: "notCheckout", setup: nextSetup });
    else git.discover.mockResolvedValueOnce(ok({ ...folder, scope: "reopened" }));
    session.update(team);
    expect(git.discover.mock.calls.map(([, teamId]) => teamId)).toEqual(["review", undefined, undefined]);
    await until(session, s => !s.loading);
    expect(session.getSnapshot()).toMatchObject({ teamId: undefined, draft: "", recent: [] });
    if (kind === "setup") {
      expect(firstSetup.close).toHaveBeenCalledOnce();
      expect(session.getSnapshot().setup).toBe(nextSetup);
    } else {
      expect(session.getSnapshot().snapshot?.scope).toBe("reopened");
    }
    if (kind === "pending") {
      pending.resolve(ok(folder));
      await pending.promise;
      await Promise.resolve();
      expect(git.close).toHaveBeenCalledWith("root");
      expect(git.snapshot).not.toHaveBeenCalledWith("root");
    }
  } finally {
    session.dispose();
  }
});

it("uses the root while the open team is provisioning, then opens its working directory", async () => {
  const git = fixture();
  const team: VisibleView = { ...panel, openTeamId: "review" };
  const provisioning: VisibleView = {
    ...team, workspace: { ...team.workspace, teams: [{ id: "review", name: "Review" }] },
  };
  const session = createSession(git, provisioning);
  try {
    await until(session, s => s.snapshot?.scope === "root");
    session.update(team);
    expect(git.discover).toHaveBeenCalledOnce();
    session.update({ place: "hidden" });
    git.discover.mockResolvedValueOnce(ok(scope("review")));
    session.update(team);
    expect(git.discover.mock.calls.map(([, team]) => team)).toEqual([undefined, "review"]);
    await until(session, s => s.snapshot?.scope === "review");
  } finally {
    session.dispose();
  }
});

it("stops a lost watch until explicit refresh and ignores a late snapshot after hiding", async () => {
  const git = fixture();
  git.waitForChange.mockResolvedValueOnce(ok("lost"));
  const session = createSession(git, panel);
  await until(session, (s) => s.watchLost);
  expect(git.waitForChange).toHaveBeenCalledOnce();
  const pending = deferred<GitResult<GitSnapshot>>();
  git.discover.mockResolvedValueOnce(ok(scope("reopened")));
  git.snapshot.mockReturnValueOnce(pending.promise);
  session.refresh();
  await until(session, (s) => s.scope?.scope === "reopened");
  session.update({ place: "hidden" });
  pending.resolve(ok(snapshot("reopened", "stale")));
  git.discover.mockResolvedValueOnce(ok(scope("fresh")));
  session.update(panel);
  await until(session, (s) => s.snapshot?.scope === "fresh");
  expect(git.waitForChange.mock.calls).toEqual([["root"], ["fresh"]]);
  expect(session.getSnapshot().watchLost).toBe(false);
  session.dispose();
});

it("retries a revoked initial discovery only when the same directory is explicitly selected", async () => {
  const git = fixture();
  git.discover.mockResolvedValueOnce({ ok: false, error: "revoked" });
  const session = createSession(git, panel);
  await until(session, s => s.failure === "revoked");
  session.update({ ...panel, place: "window" });
  expect(git.discover).toHaveBeenCalledOnce();
  expect(git.snapshot).not.toHaveBeenCalled();

  session.select();
  expect(session.getSnapshot()).toMatchObject({ loading: true, failure: undefined });
  session.select();
  await until(session, s => !!s.snapshot);
  session.select();
  expect(git.discover).toHaveBeenCalledTimes(2);
  expect(git.snapshot.mock.calls).toEqual([["root"]]);
  expect(git.close).not.toHaveBeenCalled();
  session.dispose();
});

it("keeps a picked working tree while the project has several folders, and opens none of them by itself", async () => {
  const git = fixture();
  const several = { ...panel.workspace, cwd: undefined };
  const facts = { ...panel, openTeamId: "review", workspace: several };
  const session = createSession(git, facts);
  await until(session, s => !!s.snapshot);
  const reopen = vi.fn().mockResolvedValue(ok(scope("returned")));
  git.openWorktree.mockResolvedValue({ ...ok(undefined), selection: { scope: scope("picked"), worktree: { path: "/b", reopen } } });
  await session.openWorktree("root", "b", new MouseEvent("click"));
  await until(session, s => s.snapshot?.scope === "picked");
  expect(session.getSnapshot()).toMatchObject({ worktree: { path: "/b" }, failure: undefined });
  // Another folder, or the last one left, does not move the choice.
  session.update({ ...facts, workspace: panel.workspace });
  session.update(facts);
  expect(reopen).not.toHaveBeenCalled();
  session.update({ place: "hidden" });
  session.update(facts);
  await until(session, s => s.scope?.scope === "returned");
  expect(reopen).toHaveBeenCalledOnce();
  session.dispose();

  git.discover.mockClear();
  const empty = createSession(git, { ...panel, workspace: { ...several, teams: [] } });
  expect(empty.getSnapshot()).toMatchObject({ failure: "revoked", loading: false });
  expect(git.discover).not.toHaveBeenCalled();
  empty.dispose();
});

it.each(["replacement", "revoked"] as const)("retires a displayed checkout as soon as discovery reports %s", async reason => {
  const git = fixture();
  const session = createSession(git, panel);
  await until(session, s => !!s.snapshot);
  session.setDraft("old branch");
  const probe = deferred<GitResult<GitScope>>();
  const fresh = deferred<GitResult<GitSnapshot>>();
  git.discover.mockReturnValueOnce(probe.promise);
  git.snapshot.mockResolvedValueOnce({ ok: false, error: "changed" }).mockReturnValueOnce(fresh.promise);
  session.refresh();
  await until(session, s => !!s.rechecking);
  expect(session.getSnapshot()).toMatchObject({ switching: true, scope: undefined, snapshot: undefined, draft: "" });
  expect(git.close).toHaveBeenCalledExactlyOnceWith("root");
  probe.resolve(reason === "revoked" ? { ok: false, error: "revoked" }
    : ok({ ...scope("new"), checkoutId: "other" }));
  await until(session, s => !s.rechecking);
  expect(session.getSnapshot()).toMatchObject({ switching: false, snapshot: undefined, draft: "" });
  if (reason === "replacement") {
    fresh.resolve(ok(snapshot("new", "after")));
    await until(session, s => !!s.snapshot);
    expect(session.getSnapshot().draft).toBe("");
  } else {
    expect(session.getSnapshot().failure).toBe("revoked");
    expect(git.snapshot).toHaveBeenCalledTimes(2);
  }
  expect(git.discover).toHaveBeenCalledTimes(2);
  session.dispose();
});

describe("while the repository keeps changing", () => {
  const changed = { ok: false, error: "changed" } as const;
  beforeEach(() => { vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "performance"] }); });
  afterEach(() => { vi.useRealTimers(); });

  it("opens by itself once the writers stop, without running Git back to back", async () => {
    const git = fixture();
    git.snapshot.mockResolvedValue(changed);
    const session = createSession(git, panel);
    await vi.advanceTimersByTimeAsync(0);
    expect(git.discover).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(60_000);
    const attempts = git.discover.mock.calls.length;
    expect(attempts).toBeLessThan(20);
    expect(git.close).toHaveBeenCalledTimes(attempts);
    expect(session.getSnapshot()).toMatchObject({ loading: true, unsettled: true, failure: undefined, scope: undefined });

    const head: GitHead = { kind: "branch", branch: "main", oid: "b".repeat(40) };
    git.snapshot.mockResolvedValue(ok(snapshot("root", "settled", head)));
    await vi.advanceTimersByTimeAsync(5_000);
    expect(session.getSnapshot()).toMatchObject({ loading: false, unsettled: false, snapshot: { version: "settled", head } });
    expect(git.waitForChange).toHaveBeenCalledOnce();

    // After a quiet interval, the next race retries at once.
    git.snapshot.mockResolvedValueOnce(changed);
    session.refresh();
    await vi.advanceTimersByTimeAsync(0);
    expect(session.getSnapshot().snapshot?.version).toBe("settled");
    expect(git.discover).toHaveBeenCalledTimes(attempts + 2);
    session.dispose();
  });

  it("backs off even when each failed graph read follows a successful snapshot", async () => {
    const git = fixture();
    const repository = { graphVersion: "g", ahead: null, behind: null, refs: [], upstream: null, resolved: [], operation: { kind: "none" as const } };
    git.snapshot.mockImplementation(async id => ok({ ...snapshot(id, "v"), repository }));
    for (let i = 0; i < 30; i++) git.graph.mockResolvedValueOnce(changed);
    git.graph.mockImplementation(async (scope, version) => ok({ scope, version, rows: [], next: null }));
    const session = createSession(git, panel);
    const history = createHistory(git, session, new Map());
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(git.discover).toHaveBeenCalledTimes(2);
      expect(git.graph).toHaveBeenCalledTimes(2);
      await vi.advanceTimersByTimeAsync(60_000);
      expect(git.discover).toHaveBeenCalledTimes(17);
      expect(git.graph).toHaveBeenCalledTimes(17);
      expect(session.getSnapshot()).toMatchObject({ loading: true, unsettled: true });

      git.graph.mockReset().mockImplementation(async (scope, version) => ok({ scope, version, rows: [], next: null }));
      await vi.advanceTimersByTimeAsync(5_000);
      expect(git.graph).toHaveBeenCalledOnce();
      expect(history.getSnapshot()).toMatchObject({ rowsVersion: "g", loading: false });
      expect(session.getSnapshot()).toMatchObject({ loading: false, unsettled: false });

      const attempts = git.snapshot.mock.calls.length;
      session.refresh();
      await vi.advanceTimersByTimeAsync(0);
      expect(git.snapshot).toHaveBeenCalledTimes(attempts + 1);
      expect(git.graph).toHaveBeenCalledOnce();

      git.graph.mockResolvedValue(changed);
      session.invalidate("root", "changed");
      await vi.advanceTimersByTimeAsync(0);
      expect(session.getSnapshot()).toMatchObject({ loading: true, scope: undefined });
      session.update({ place: "hidden" });
      const before = git.discover.mock.calls.length;
      await vi.advanceTimersByTimeAsync(60_000);
      expect(git.discover).toHaveBeenCalledTimes(before);
      expect(git.graph).toHaveBeenCalledTimes(2);
    } finally {
      history.dispose();
      session.dispose();
    }
  });

  it("holds the graph for the same checkout only and grants nothing on it", async () => {
    const git = fixture();
    const repository = { graphVersion: "g", ahead: null, behind: null, refs: [], upstream: null, resolved: [], operation: { kind: "none" as const } };
    const rows = Array.from({ length: 5 }, (_, n) => ({ oid: String(n).repeat(40), parents: [], author: "A", timestamp: 1,
      subject: "Commit " + n, authorTruncated: false, subjectTruncated: false }));
    git.graph.mockImplementation(async (scope, version) => ok({ scope, version, rows, next: null }));
    git.snapshot.mockImplementation(async id => ok({ ...snapshot(id, "v"), repository }));
    const session = createSession(git, panel);
    const history = createHistory(git, session, new Map());
    session.select("review");
    await vi.advanceTimersByTimeAsync(0);
    history.select(history.getSnapshot().rows.at(3) ?? null);
    history.scrolled(2 * commitHeight + 7);

    git.snapshot.mockResolvedValue(changed);
    session.refresh();
    await vi.advanceTimersByTimeAsync(3_000);
    expect(session.getSnapshot()).toMatchObject({
      switching: true, rechecking: "a".repeat(64), snapshot: undefined, scope: undefined, failure: undefined,
    });
    expect(history.getSnapshot().rows.length).toBe(5);

    // Hiding stops the attempts and still returns to the same team.
    session.update({ place: "hidden" });
    const before = git.discover.mock.calls.length;
    await vi.advanceTimersByTimeAsync(60_000);
    expect(git.discover).toHaveBeenCalledTimes(before);
    session.update(panel);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(session.getSnapshot()).toMatchObject({ teamId: "review", loading: true });

    git.snapshot.mockImplementation(async id => ok({ ...snapshot(id, "v2"), repository }));
    await vi.advanceTimersByTimeAsync(5_000);
    expect(session.getSnapshot().snapshot?.version).toBe("v2");
    expect(history.getSnapshot().selected?.oid).toBe(rows[3].oid);
    expect(history.place()).toBe(2 * commitHeight + 7);

    git.snapshot.mockResolvedValue(changed);
    session.refresh();
    await vi.advanceTimersByTimeAsync(1_000);
    git.discover.mockResolvedValue(ok({ ...scope("other"), checkoutId: "b".repeat(64) }));
    await vi.advanceTimersByTimeAsync(5_000);
    expect(session.getSnapshot()).toMatchObject({ switching: false, rechecking: undefined, loading: true });
    expect(history.getSnapshot().rows.length).toBe(0);
    session.dispose();
  });

  it("retries on request, can be left, and never reclaims a revoked scope", async () => {
    const git = fixture();
    git.snapshot.mockResolvedValue(changed);
    const session = createSession(git, panel);
    await vi.advanceTimersByTimeAsync(10_000);
    const attempts = git.discover.mock.calls.length;
    session.refresh();
    await vi.advanceTimersByTimeAsync(0);
    expect(git.discover).toHaveBeenCalledTimes(attempts + 1);
    session.stopWaiting();
    expect(session.getSnapshot()).toMatchObject({ failure: "changed", loading: false, unsettled: false });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(git.discover).toHaveBeenCalledTimes(attempts + 1);

    session.refresh();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(session.getSnapshot().unsettled).toBe(true);
    const setup = { cwd: "/repo", run: vi.fn(), close: vi.fn() };
    git.discover.mockResolvedValueOnce({ ok: false, error: "notCheckout", setup });
    await vi.advanceTimersByTimeAsync(5_000);
    expect(session.getSnapshot()).toMatchObject({ setup, unsettled: false, loading: false });

    session.refresh();
    await vi.advanceTimersByTimeAsync(300);
    git.discover.mockResolvedValue({ ok: false, error: "revoked" });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(session.getSnapshot()).toMatchObject({ failure: "revoked", scope: undefined, loading: false });
    expect(vi.getTimerCount()).toBe(0);
    session.dispose();
  });
});

it.each([false, true])("drops amend but keeps the draft on an unborn branch (sign %s)", async sign => {
  const git = staged();
  git.commitRequirements.mockResolvedValue(ok({ hooks: false, signing: false }));
  const first = await git.snapshot("root");
  if (!first.ok) throw new Error("Missing snapshot");
  git.snapshot.mockResolvedValueOnce(ok<GitSnapshot>({ ...first.value, version: "attached",
    head: { kind: "branch", branch: "main", oid: "c".repeat(40) } }));
  const session = createSession(git, panel);
  await until(session, state => state.snapshot?.version === "attached");
  session.setDraft("Preserve message");
  session.setCommitOptions({ amend: true, sign });
  await until(session, state => typeof state.requirements === "object");
  session.refresh();
  await until(session, state => state.snapshot?.head.kind === "unborn" && typeof state.requirements === "object");
  const state = session.getSnapshot();
  expect(state.draft).toBe("Preserve message");
  expect(state.options).toEqual(sign ? { sign: true, amend: false } : undefined);
  expect(canPrepareCommit(state)).toBe(true);
  expect(canCommit(state)).toBe(!sign);
  session.dispose();
});

it("retries a rejected cancellation only while the same signing request is pending", async () => {
  const git = staged();
  git.commitRequirements.mockResolvedValue(ok({ hooks: false, signing: false }));
  const plan = { token: "approved", version: "version", scope: "root", fingerprint: "key", amend: null, tree: "e".repeat(40) };
  git.planCommit.mockResolvedValue(ok(plan));
  const publication = deferred<Awaited<ReturnType<GitOperations["publishCommit"]>>>();
  git.publishCommit.mockReturnValueOnce(publication.promise);
  const retry = deferred<void>();
  git.cancelCommit.mockRejectedValueOnce(new Error("IPC")).mockReturnValueOnce(retry.promise);
  const session = createSession(git, panel);
  await until(session, state => !!state.snapshot);
  session.setDraft("Keep signing");
  session.setCommitOptions({ amend: false, sign: true });
  await until(session, state => typeof state.requirements === "object");
  const current = session.getSnapshot().snapshot;
  if (!current) throw new Error("Missing snapshot");
  await session.prepareCommit(current, "ssh-ed25519 " + "A".repeat(68));
  const done = session.commit(current, new MouseEvent("click"), plan);
  session.cancelCommit();
  session.cancelCommit();
  expect(git.cancelCommit).toHaveBeenCalledOnce();
  await until(session, state => state.cancellation === "failed");
  expect(session.getSnapshot()).toMatchObject({ committing: true, draft: "Keep signing" });
  session.cancelCommit();
  expect(git.cancelCommit).toHaveBeenCalledTimes(2);
  expect(git.cancelCommit).toHaveBeenLastCalledWith("root", "approved");
  publication.resolve(ok({ kind: "committed" as const, oid: "c".repeat(40) }));
  await done;
  retry.reject(new Error("Late reply"));
  await Promise.resolve();
  expect(session.getSnapshot()).toMatchObject({ committing: false, draft: "", cancellation: undefined });
  expect(git.publishCommit).toHaveBeenCalledOnce();
  session.dispose();
});

it("retires a late signing plan on hide without falling back to an unsigned commit", async () => {
  const git = staged();
  git.commitRequirements.mockResolvedValue(ok({ hooks: false, signing: false }));
  const response = deferred<Awaited<ReturnType<GitOperations["planCommit"]>>>();
  git.planCommit.mockReturnValueOnce(response.promise);
  const session = createSession(git, panel);
  await until(session, state => !!state.snapshot);
  session.setDraft("Keep signing");
  session.setCommitOptions({ amend: false, sign: true });
  await until(session, state => typeof state.requirements === "object");
  const current = session.getSnapshot().snapshot;
  if (!current) throw new Error("Missing snapshot");
  const pending = session.prepareCommit(current, "ssh-ed25519 " + "A".repeat(68));
  expect(git.planCommit).toHaveBeenCalledOnce();
  session.update({ place: "hidden" });
  session.update(panel);
  await until(session, state => typeof state.requirements === "object");
  const plan = { token: "late", version: "version", scope: "root", fingerprint: "key", amend: null, tree: "e".repeat(40) };
  response.resolve(ok(plan));
  await pending;
  expect(session.getSnapshot().draft).toBe("Keep signing");
  expect(session.getSnapshot().commitReview).toBeUndefined();
  const next = session.getSnapshot().snapshot;
  if (!next) throw new Error("Missing snapshot");
  await session.commit(next, new MouseEvent("click"), plan);
  await session.commit(next, new MouseEvent("click"));
  expect(git.commit).not.toHaveBeenCalled();
  expect(git.publishCommit).not.toHaveBeenCalled();
  session.dispose();
});
