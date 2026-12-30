import { expect, it, vi } from "vitest";
import type {
  GitBranchSummary, GitBranchTarget, GitName, GitOperations, GitReference, GitResult, GitSnapshot,
  PluginKV, PluginStorage, VisibleView,
} from "@keepdeck/plugin-api";
import { branchChoices, createBranchHistory, type BranchChoice } from "./branchHistory";
import { referenceIndex } from "./navigationModel";
import { createSession } from "./session";

const panel: VisibleView = {
  place: "panel", interactive: true, selectedPaneId: null,
  workspace: { id: "ws", instance: "one", name: "Example", cwd: "/repo", panes: [], teams: [] },
};
const head = { kind: "branch", branch: "topic", oid: "a".repeat(40) } as const;
const initial = "b".repeat(40);
const moved = "c".repeat(40);
const main = "refs/remotes/origin/main";
const local = "refs/heads/base";
const ref = (name: GitName, oid = initial, symbolic: GitName | null = null): GitReference =>
  ({ name, oid, commit: oid, symbolic, upstream: null });
const origin = [ref(main), ref("refs/remotes/origin/HEAD", initial, main)];

function snapshot(refs: GitReference[], graphVersion = "refs", scope = "repo"): GitSnapshot {
  return {
    scope, version: "status", head, changes: [], submodulesUnchecked: false,
    repository: { graphVersion, refs, upstream: null, ahead: null, behind: null, resolved: [],
      creation: { branch: local, oid: initial }, operation: { kind: "none" } },
  };
}

const ok = <T>(value: T) => ({ ok: true, value } as const);
const result = (scope: string, version: string, target: GitBranchTarget) => ok<GitBranchSummary>({
  scope, version, target, headOnly: 2, baseOnly: 0, mergeBase: { kind: "unique", oid: target.base.oid }, shallow: false,
});

function pending() {
  let resolve!: (value: GitResult<GitBranchSummary>) => void;
  const promise = new Promise<GitResult<GitBranchSummary>>(done => { resolve = done; });
  return { promise, resolve };
}

function fixture(first: GitSnapshot, storage?: PluginStorage, checkoutId = "one") {
  const git = {
    discover: vi.fn<GitOperations["discover"]>().mockResolvedValue(ok({ head, scope: first.scope, linked: false, extent: "checkout", checkoutId })),
    snapshot: vi.fn<GitOperations["snapshot"]>().mockResolvedValue(ok(first)),
    branchSummary: vi.fn<GitOperations["branchSummary"]>().mockImplementation(async (...args) => result(...args)),
    syncOptions: vi.fn<GitOperations["syncOptions"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    startSync: vi.fn<GitOperations["startSync"]>().mockResolvedValue({ ok: false, error: "stale" }),
    cancelSync: vi.fn<GitOperations["cancelSync"]>().mockResolvedValue(undefined),
    waitForChange: vi.fn<GitOperations["waitForChange"]>().mockImplementation(() => new Promise(() => {})),
    close: vi.fn(), graph: vi.fn(), search: vi.fn(), tree: vi.fn(), changes: vi.fn(), file: vi.fn(), fileTrace: vi.fn(),
    conflict: vi.fn(), applyConflict: vi.fn(), planIntegration: vi.fn(), planBranch: vi.fn(), worktrees: vi.fn(),
    pickWorktreeParent: vi.fn(), openWorktree: vi.fn(), planWorktree: vi.fn(), remotes: vi.fn(), planRemote: vi.fn(),
    tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(), stashes: vi.fn(), planStash: vi.fn(),
    discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(), resetPoints: vi.fn(), planReset: vi.fn(),
    reflog: vi.fn(), planContact: vi.fn(), inspectContact: vi.fn(), acknowledgePush: vi.fn(), cancelContact: vi.fn(),
    startPlan: vi.fn(), saveResolution: vi.fn(), commit: vi.fn(), commitRequirements: vi.fn(), planCommit: vi.fn(),
    publishCommit: vi.fn(), cancelCommit: vi.fn(), range: vi.fn(), exportPatch: vi.fn(), compareCommit: vi.fn(),
    review: vi.fn(), reviewAccess: vi.fn(), compareLocal: vi.fn(), changeIndex: vi.fn(),
  } satisfies GitOperations;
  const session = createSession(git, panel, storage);
  const model = createBranchHistory(git, session);
  let groups = referenceIndex().groups;
  let version: string | undefined;
  const off = session.subscribe(() => {
    const current = session.getSnapshot().snapshot;
    if (version !== current?.repository?.graphVersion) {
      groups = referenceIndex(current).groups;
      version = current?.repository?.graphVersion;
    }
    model.sync(groups);
  });
  async function refresh(next: GitSnapshot) {
    git.snapshot.mockResolvedValue(ok(next));
    session.refresh();
    await vi.waitFor(() => expect(session.getSnapshot().snapshot).toBe(next));
  }
  const dispose = () => { off(); model.dispose(); session.dispose(); };
  return { git, model, session, refresh, dispose };
}

it("uses the exact symbolic origin HEAD or one unambiguous remote, keeping byte names distinct", () => {
  const bytes = [...new TextEncoder().encode("refs/remotes/fork/")];
  const raw = { bytes: [...bytes, 255] };
  const other = { bytes: [...bytes, 254] };
  const fork = [ref(raw), ref(other), ref("refs/remotes/fork/HEAD", initial, raw)];
  function choices(refs: GitReference[]) {
    const data = snapshot(refs);
    return branchChoices(referenceIndex(data).groups, data, { kind: "ref", name: raw });
  }
  const options = choices([...fork, ...origin, ref(local)]);
  expect(options[0].detail).toBe(main);
  expect(options.filter(row => row.selected).map(row => row.choice)).toEqual([{ kind: "ref", name: raw }]);
  expect(options.filter(row => row.choice.kind === "ref")).toHaveLength(4);
  expect(choices(fork)[0].detail).toBe("refs/remotes/fork/\\xff");
  expect(choices([...fork, ref("refs/remotes/peer/main"),
    ref("refs/remotes/peer/HEAD", initial, "refs/remotes/peer/main")])[0].detail).toBeUndefined();
  expect(choices([ref(main), ref("refs/remotes/origin/HEAD", moved, main)])[0].detail).toBeUndefined();
});

it("keeps a pending count through working edits and rejects late results after a branch moves or disappears", async () => {
  const name = vi.fn(() => local);
  const data = snapshot([...origin, { ...ref(local), get name() { return name(); } }]);
  const { model, git, refresh, dispose } = fixture(data);
  try {
    const late = pending();
    git.branchSummary.mockReturnValueOnce(late.promise);
    await vi.waitFor(() => expect(model.getSnapshot().loading).toBe(true));
    name.mockClear();
    const first = model.getSnapshot();
    await refresh({ ...data, version: "edit" });
    expect(model.getSnapshot()).toBe(first);
    expect(name).not.toHaveBeenCalled();
    expect(git.branchSummary).toHaveBeenCalledOnce();
    model.choose({ kind: "ref", name: local });
    expect(model.getSnapshot().target?.base).toEqual({ kind: "ref", name: local, oid: initial });
    await refresh(snapshot([...origin, ref(local, moved)], "new"));
    late.resolve({ ok: false, error: "revoked" });
    await late.promise;
    expect(model.getSnapshot().summary?.target.base).toEqual({ kind: "ref", name: local, oid: moved });
    await refresh(snapshot(origin, "gone"));
    expect(model.getSnapshot()).toMatchObject({ choice: { kind: "ref", name: local }, missing: "ref" });
    expect(model.getSnapshot().target).toBeUndefined();
    expect(git.branchSummary).toHaveBeenCalledTimes(3);
  } finally { dispose(); }
});

it.each(["creation", "commit"] as const)("rechecks a %s start after hiding and releases it in another checkout", async kind => {
  const { git, session, model, dispose } = fixture(snapshot([]));
  try {
    await vi.waitFor(() => expect(model.getSnapshot().missing).toBe("default"));
    const late = pending();
    git.branchSummary.mockReturnValueOnce(late.promise);
    const choice: BranchChoice = kind === "commit" ? { kind, oid: moved } : { kind };
    model.choose(choice);
    session.update({ place: "hidden" });
    expect(model.getSnapshot().target).toBeUndefined();
    git.discover.mockResolvedValue(ok({ head, scope: "new", linked: true, extent: "checkout", checkoutId: "one" }));
    git.snapshot.mockResolvedValue(ok(snapshot([], "refs", "new")));
    session.update(panel);
    await vi.waitFor(() => expect(model.getSnapshot().summary?.scope).toBe("new"));
    expect(model.getSnapshot().choice).toEqual(choice);
    expect(model.getSnapshot().target?.base).toEqual({ kind: "commit", oid: kind === "creation" ? initial : moved });
    late.resolve(result(...git.branchSummary.mock.calls[0]));
    session.update({ place: "hidden" });
    git.discover.mockResolvedValue(ok({ head, scope: "new", linked: true, extent: "checkout", checkoutId: "two" }));
    session.update(panel);
    await vi.waitFor(() => expect(model.getSnapshot().missing).toBe("default"));
    expect(git.branchSummary).toHaveBeenCalledTimes(2);
  } finally { dispose(); }
});

it("restores only the named branch for this checkout, resolving its new tip after reopening", async () => {
  let saved: unknown;
  const slot: PluginKV = {
    async get<T>(_key: string, accepts: (value: unknown) => value is T) { return accepts(saved) ? saved : undefined; },
    async set(_key, value) { saved = value; }, delete: vi.fn(),
  };
  const storage: PluginStorage = { workspace: () => slot, global: slot };
  const first = fixture(snapshot([ref(local)]), storage);
  await vi.waitFor(() => expect(first.model.getSnapshot().missing).toBe("default"));
  first.model.choose({ kind: "ref", name: local });
  first.dispose();
  const other = fixture(snapshot([ref(local)]), storage, "two");
  await vi.waitFor(() => expect(other.model.getSnapshot().missing).toBe("default"));
  other.dispose();
  const next = fixture(snapshot([ref(local, moved)]), storage);
  try {
    await vi.waitFor(() => expect(next.model.getSnapshot().summary?.target.base).toEqual({ kind: "ref", name: local, oid: moved }));
    expect(JSON.stringify(saved)).not.toContain(initial);
  } finally { next.dispose(); }
});

it("waits for the first commit and retries only an explicitly requested failed read", async () => {
  const { model, git, refresh, dispose } = fixture({ ...snapshot(origin), head: { kind: "unborn", branch: "topic" } });
  try {
    await vi.waitFor(() => expect(model.getSnapshot().missing).toBe("unborn"));
    expect(git.branchSummary).not.toHaveBeenCalled();
    git.branchSummary.mockResolvedValueOnce({ ok: false, error: "unavailable" });
    await refresh(snapshot(origin, "next"));
    expect(model.getSnapshot().failure).toBe("unavailable");
    const target = model.getSnapshot().target;
    model.retry();
    await vi.waitFor(() => expect(model.getSnapshot().summary?.headOnly).toBe(2));
    expect(model.getSnapshot().target).toBe(target);
    expect(git.branchSummary).toHaveBeenCalledTimes(2);
  } finally { dispose(); }
});
