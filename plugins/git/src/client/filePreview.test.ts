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

async function fixture() {
  const snapshot: GitSnapshot = {
    scope: "repo", version: "status", head, changes: [], submodulesUnchecked: false,
    repository: { graphVersion: "refs", upstream: null, ahead: null, behind: null, resolved: [],
      operation: { kind: "none" }, refs: [from, to].map(tag => ({
        ...tag, symbolic: null, upstream: null, commit: tag === to ? target.oid : tag.oid,
      })) },
  };
  let history!: (value: GitResult<GitGraphPage>) => void;
  const git = {
    branchSummary: vi.fn<GitOperations["branchSummary"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    syncOptions: vi.fn<GitOperations["syncOptions"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    startSync: vi.fn<GitOperations["startSync"]>().mockResolvedValue({ ok: false, error: "stale" }),
    cancelSync: vi.fn<GitOperations["cancelSync"]>().mockResolvedValue(undefined),
    discover: vi.fn<GitOperations["discover"]>().mockResolvedValue(ok({ head, scope: "repo", linked: false, extent: "checkout" })),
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
  graph.openTags(to);
  async function source(selection: string): Promise<FileSource> {
    await vi.waitFor(() => expect(graph.getSnapshot()?.tagComparison?.target).toBe(target.oid));
    return { kind: "commit", index: 0, scope: "repo", version: "refs", path: "notes", selection,
      oid: target.oid, rangeRevision: graph.getSnapshot()?.revision };
  }
  const dispose = () => { preview.dispose(); graph.dispose(); session.dispose(); };
  return { git, graph, preview, history, source, dispose };
}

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
