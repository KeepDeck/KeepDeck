import { expect, it, vi } from "vitest";
import type { GitComparison, GitGraphPage, GitOperations, GitResult, GitSnapshot, VisibleView } from "@keepdeck/plugin-api";
import { createFilePreview, type FileSource } from "./filePreview";
import { createGraphModel } from "./graphModel";
import { createSession } from "./session";

const panel: VisibleView = {
  place: "panel", interactive: true, selectedPaneId: null,
  workspace: { id: "ws", instance: "one", name: "Example", cwd: "/repo", panes: [], teams: [] },
};
const from = { name: "refs/tags/v1", oid: "a".repeat(40) };
const to = { name: "refs/tags/v2", oid: "b".repeat(40) };
const target = { oid: "c".repeat(40), parents: [from.oid], author: "A", subject: "Release",
  timestamp: 0, authorTruncated: false, subjectTruncated: false };
const head = { kind: "detached", oid: target.oid } as const;
const page = { scope: "repo", version: "refs", rows: [target], next: null };
const ok = <T>(value: T) => ({ ok: true, value } as const);

async function fixture(tags = true) {
  const snapshot = {
    scope: "repo", version: "status", head, changes: [], submodulesUnchecked: false,
    repository: { graphVersion: "refs", upstream: null, ahead: null, behind: null, resolved: [],
      operation: { kind: "none" }, refs: [from, to].map(tag => ({
        ...tag, symbolic: null, upstream: null, commit: tag === to ? target.oid : tag.oid,
      })) },
  } satisfies GitSnapshot;
  let history!: (value: GitResult<GitGraphPage>) => void;
  const git = {
    branchSummary: vi.fn<GitOperations["branchSummary"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    syncOptions: vi.fn<GitOperations["syncOptions"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    startSync: vi.fn<GitOperations["startSync"]>().mockResolvedValue({ ok: false, error: "stale" }),
    cancelSync: vi.fn<GitOperations["cancelSync"]>().mockResolvedValue(undefined),
    discover: vi.fn<GitOperations["discover"]>().mockResolvedValue(ok({ head, scope: "repo", checkoutId: "checkout", linked: false, extent: "checkout" })),
    snapshot: vi.fn<GitOperations["snapshot"]>().mockResolvedValue(ok(snapshot)),
    graph: vi.fn<GitOperations["graph"]>().mockReturnValue(new Promise(resolve => { history = resolve; })),
    search: vi.fn<GitOperations["search"]>().mockResolvedValue(ok({ ...page, tagRange: { from, to } })),
    compareCommit: vi.fn<GitOperations["compareCommit"]>(),
    waitForChange: vi.fn<GitOperations["waitForChange"]>().mockImplementation(() => new Promise(() => {})),
    close: vi.fn(), conflict: vi.fn(), applyConflict: vi.fn(), planIntegration: vi.fn(), planBranch: vi.fn(),
    worktrees: vi.fn(), pickWorktreeParent: vi.fn(), openWorktree: vi.fn(), planWorktree: vi.fn(),
    remotes: vi.fn(), planRemote: vi.fn(), tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(),
    stashes: vi.fn(), planStash: vi.fn(), discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(),
    resetPoints: vi.fn(), planReset: vi.fn(), reflog: vi.fn(), planContact: vi.fn(), inspectContact: vi.fn(),
    acknowledgePush: vi.fn(), cancelContact: vi.fn(), startPlan: vi.fn(), saveResolution: vi.fn(), commit: vi.fn(),
    commitRequirements: vi.fn(), tree: vi.fn(), changes: vi.fn(), file: vi.fn(), fileTrace: vi.fn(), planCommit: vi.fn(),
    publishCommit: vi.fn(), cancelCommit: vi.fn(), range: vi.fn(), exportPatch: vi.fn(), review: vi.fn(),
    reviewAccess: vi.fn(), compareLocal: vi.fn(), changeIndex: vi.fn(),
  } satisfies GitOperations;
  const session = createSession(git, panel);
  const graph = createGraphModel(git, session, new Map());
  const preview = createFilePreview(git, session, graph.history, graph);
  await vi.waitFor(() => expect(session.getSnapshot().snapshot).toBe(snapshot));
  if (tags) graph.openTags(to);
  async function source(selection: string): Promise<FileSource> {
    await vi.waitFor(() => expect(graph.getSnapshot()?.tagComparison?.target).toBe(target.oid));
    return { kind: "commit", index: 0, scope: "repo", version: "refs", path: "notes", selection,
      oid: target.oid, rangeRevision: graph.getSnapshot()?.revision };
  }
  const dispose = () => { preview.dispose(); graph.dispose(); session.dispose(); };
  return { git, graph, preview, history, source, dispose, session, snapshot };
}

it.each(["graph first", "search first", "excluded", "checkout replaced"])(
  "holds the file and merge parent until the refreshed branch range is confirmed (%s)", async order => {
    const { git, graph, preview, history, session, snapshot, dispose } = await fixture(false);
    try {
      const selected = { ...target, parents: [from.oid, "e".repeat(40)] };
      const location = { oid: selected.oid, parent: selected.parents[1], key: "notes" };
      const previous = { kind: "commit", index: 0, scope: page.scope, version: page.version, path: "notes",
        selection: "old", oid: selected.oid, location } as const;
      const comparison = { scope: page.scope, version: page.version, before: null, after: null, edits: [] };
      git.compareCommit.mockResolvedValue(ok(comparison));
      history(ok({ ...page, rows: [selected] }));
      git.search.mockResolvedValueOnce(ok({ ...page, rows: [selected] }));
      graph.openBranch({ kind: "commit", oid: from.oid });
      await vi.waitFor(() => expect(graph.getSnapshot()?.revision).toBeDefined());
      graph.history.select(selected);
      preview.open(previous);
      await vi.waitFor(() => expect(preview.getSnapshot()?.comparison).toBe(comparison));

      const updated = { ...page, version: "updated", rows: [{ ...selected }] };
      let finishGraph!: (value: GitResult<GitGraphPage>) => void;
      let finishSearch!: (value: GitResult<GitGraphPage>) => void;
      git.graph.mockReturnValueOnce(new Promise(resolve => { finishGraph = resolve; }));
      git.search.mockReturnValueOnce(new Promise(resolve => { finishSearch = resolve; }));
      git.snapshot.mockResolvedValue(ok({ ...snapshot, repository: { ...snapshot.repository, graphVersion: updated.version } }));
      session.refresh();
      await vi.waitFor(() => expect(git.search).toHaveBeenLastCalledWith("repo", updated.version, expect.anything(), undefined));
      expect(preview.getSnapshot()).toBeNull();
      expect(preview.commitLocation()).toEqual(location);
      expect(preview.isRebinding()).toBe(false);
      expect(git.compareCommit).toHaveBeenCalledOnce();

      if (order !== "search first") {
        finishGraph(ok(updated));
        await vi.waitFor(() => expect(graph.history.getSnapshot().rowsVersion).toBe(updated.version));
        expect(graph.history.getSnapshot().selected).toBeNull();
        expect(preview.commitLocation()).toEqual(location);
      }

      finishSearch(ok({ ...updated, rows: [{ ...target, oid: from.oid, parents: [] }], next: "next" }));
      await vi.waitFor(() => expect(graph.getSnapshot()?.more).toBe(true));
      expect(preview.commitLocation()).toEqual(location);
      expect(graph.history.getSnapshot().selected).toBeNull();
      if (order === "checkout replaced") {
        git.discover.mockResolvedValueOnce(ok({ head, scope: "other", checkoutId: "other", extent: "checkout", linked: false }));
        git.snapshot.mockResolvedValueOnce(ok({ ...snapshot, scope: "other", repository: null }));
        session.invalidate("repo", "changed");
        await vi.waitFor(() => expect(session.getSnapshot().scope?.scope).toBe("other"));
        expect(preview.commitLocation()).toBeUndefined();
        return;
      }

      git.search.mockResolvedValueOnce(ok(order === "excluded" ? { ...updated, rows: [] } : updated));
      graph.more();
      await vi.waitFor(() => expect(graph.getSnapshot()?.more).toBe(false));
      if (order === "excluded") {
        expect(graph.history.getSnapshot().selected).toBeNull();
        expect(preview.commitLocation()).toBeUndefined();
        return;
      }
      if (order === "search first") {
        finishGraph(ok(updated));
        await vi.waitFor(() => expect(graph.history.getSnapshot().rowsVersion).toBe(updated.version));
      }
      expect(graph.history.getSnapshot().selected?.oid).toBe(selected.oid);
      expect(preview.commitLocation()).toEqual(location);
      preview.open({ ...previous, version: updated.version, selection: "new" });
      expect(git.compareCommit).toHaveBeenLastCalledWith("repo", updated.version, "new", 0, expect.any(AbortSignal));
      expect(preview.getSnapshot()?.source).toMatchObject({ path: "notes", location });
    } finally {
      dispose();
    }
  },
);

it("keeps a tag diff across a background history page and ignores a late reply after changing the start", async () => {
  const { git, graph, preview, history, source, dispose } = await fixture();
  try {
    let finish!: (value: GitResult<GitComparison>) => void;
    git.compareCommit.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    const first = await source("first");
    preview.open(first);
    history(ok(page));
    await vi.waitFor(() => expect(graph.history.getSnapshot().rows.length).toBe(1));
    expect(preview.getSnapshot()?.source).toBe(first);
    const signal = git.compareCommit.mock.calls[0][4];
    git.search.mockResolvedValueOnce(ok({ ...page, tagRange: { to, from: null } }));
    graph.openTags(to, { kind: "start" });
    expect(signal?.aborted).toBe(true);
    expect(preview.getSnapshot()).toBeNull();
    finish(ok({ ...page, before: null, after: null, edits: [] }));
    await vi.waitFor(() => expect(graph.getSnapshot()?.tagComparison?.range.from).toBeNull());
    preview.open(first);
    expect(git.compareCommit).toHaveBeenCalledOnce();
    expect(preview.getSnapshot()).toBeNull();
  } finally {
    dispose();
  }
});

it("retires an expired selection when reopening the same tag comparison and closes on exit", async () => {
  const { git, graph, preview, source, dispose } = await fixture();
  try {
    git.compareCommit.mockResolvedValueOnce({ ok: false, error: "stale" })
      .mockResolvedValue(ok({ ...page, before: null, after: null, edits: [] }));
    const first = await source("expired");
    preview.open(first);
    await vi.waitFor(() => expect(preview.getSnapshot()?.failure).toBe("stale"));
    graph.openTags(to);
    expect(preview.getSnapshot()).toBeNull();
    const next = await source("fresh");
    preview.open(first);
    preview.open(next);
    await vi.waitFor(() => expect(preview.getSnapshot()?.comparison).toBeDefined());
    expect(git.compareCommit.mock.calls.map(call => call[2])).toEqual(["expired", "fresh"]);
    graph.workingTree();
    expect(preview.getSnapshot()).toBeNull();
  } finally {
    dispose();
  }
});
