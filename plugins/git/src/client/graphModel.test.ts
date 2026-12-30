import { expect, it, vi } from "vitest";
import type { GitGraphRow, GitOperations, GitSnapshot, VisibleView } from "@keepdeck/plugin-api";
import { createGraphModel } from "./graphModel";
import { createSession } from "./session";

const panel: VisibleView = {
  place: "panel", interactive: true, selectedPaneId: null,
  workspace: { id: "ws", instance: "one", name: "Example", cwd: "/repo", panes: [], teams: [] },
};
const ok = <T>(value: T) => ({ ok: true, value } as const);
const hit: GitGraphRow = {
  oid: "c".repeat(40), parents: [], subject: "match", author: "A", timestamp: 0,
  subjectTruncated: false, authorTruncated: false,
};

async function fixture(lost = true) {
  const head = { kind: "detached", oid: "a".repeat(40) } as const;
  const snapshot = (graphVersion: string): GitSnapshot => ({
    scope: "repo", version: "status", head, changes: [], submodulesUnchecked: false,
    repository: { graphVersion, refs: [], upstream: null, ahead: null, behind: null, resolved: [], operation: { kind: "none" } },
  });
  const git = {
    discover: vi.fn<GitOperations["discover"]>().mockResolvedValue(ok({ head, scope: "repo", linked: false, extent: "checkout" })),
    snapshot: vi.fn<GitOperations["snapshot"]>().mockResolvedValueOnce(ok(snapshot("a"))).mockResolvedValue(ok(snapshot("b"))),
    conflict: vi.fn(), applyConflict: vi.fn(), planIntegration: vi.fn(), planBranch: vi.fn(), worktrees: vi.fn(), pickWorktreeParent: vi.fn(), openWorktree: vi.fn(), planWorktree: vi.fn(),
    remotes: vi.fn(), planRemote: vi.fn(), tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(), stashes: vi.fn(), planStash: vi.fn(), discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(), resetPoints: vi.fn(), planReset: vi.fn(), reflog: vi.fn(), planContact: vi.fn(), inspectContact: vi.fn(), acknowledgePush: vi.fn(), cancelContact: vi.fn(), startPlan: vi.fn(), saveResolution: vi.fn(), commit: vi.fn(), commitRequirements: vi.fn(), waitForChange: vi.fn<GitOperations["waitForChange"]>().mockResolvedValue(ok("lost")),
    graph: vi.fn<GitOperations["graph"]>().mockImplementation(async (scope, version) =>
      ok({ scope, version, rows: [{ ...hit, oid: head.oid }], next: null })),
    search: vi.fn<GitOperations["search"]>().mockImplementation(async (scope, version) =>
      ok({ scope, version, rows: [hit], next: "next" })),
    close: vi.fn(), tree: vi.fn(), changes: vi.fn(), file: vi.fn(), fileTrace: vi.fn(), planCommit: vi.fn(), publishCommit: vi.fn(), cancelCommit: vi.fn(),
    range: vi.fn(), exportPatch: vi.fn(), compareCommit: vi.fn(), review: vi.fn(), reviewAccess: vi.fn(), compareLocal: vi.fn(), changeIndex: vi.fn(),
  } satisfies GitOperations;
  if (!lost) git.waitForChange.mockImplementation(() => new Promise(() => {}));
  const session = createSession(git, panel);
  const graph = createGraphModel(git, session, new Map());
  await vi.waitFor(() => expect(graph.history.getSnapshot().rows.length).toBe(1));
  expect(session.getSnapshot().watchLost).toBe(lost);
  return { git, session, graph, snapshot };
}

it("keeps all types of reference on a commit, peeling tags and preserving their names", async () => {
  const { graph, git, session, snapshot } = await fixture();
  const current = snapshot("next");
  if (!current.repository) throw new Error("Missing test repository");
  current.head = { kind: "branch", branch: "main", oid: hit.oid };
  current.repository.upstream = "origin/main";
  current.repository.refs = ["heads/main", "heads/kd/a", "remotes/origin/main", "tags/v1", "tags/latest"].map(name => ({
    name: "refs/" + name, oid: name === "tags/v1" ? "b".repeat(40) : hit.oid,
    commit: hit.oid, upstream: null, symbolic: null,
  }));
  git.snapshot.mockResolvedValue(ok(current));
  session.refresh();
  await vi.waitFor(() => expect(graph.tips(hit.oid)).toHaveLength(6));
  const tips = graph.tips(hit.oid);
  expect(tips?.map(t => [t.kind, t.label])).toEqual([
    ["head", "HEAD"], ["branch", "main"], ["branch", "kd/a"], ["remote", "origin/main"], ["tag", "v1"], ["tag", "latest"],
  ]);
  expect(tips?.[1].current).toBe(true);
  expect(tips?.[3].upstream).toBe(true);
  expect(graph.tips("b".repeat(40))).toBeUndefined();
  graph.dispose();
  session.dispose();
});

it("recomputes lanes when a new walk replaces a preview of the same length", async () => {
  const { git, graph, session, snapshot } = await fixture(false);
  const original = graph.history.getSnapshot().rows.at(0);
  session.update({ place: "hidden" });
  git.snapshot.mockResolvedValueOnce(ok(snapshot("a")));
  const fresh = { ...hit, parents: ["left", "right"] };
  git.graph.mockResolvedValueOnce(ok({ scope: "repo", version: "a", rows: [fresh], next: null }));
  let preview: GitGraphRow | undefined;
  graph.history.subscribe(() => {
    const state = graph.history.getSnapshot();
    if (state.loading) preview = state.rows.at(0);
  });
  session.update(panel);
  await vi.waitFor(() => expect(graph.history.getSnapshot().rows.at(0)).toBe(fresh));
  expect(preview).toBe(original);
  expect(graph.line(fresh)?.parents).toEqual([0, 1]);
  graph.dispose();
  session.dispose();
});

it("searches only the last edit across a window move and retires replies before the next search starts", async () => {
  const { graph, git, session } = await fixture(false);
  let reply!: () => void;
  git.search.mockImplementationOnce(() => new Promise(resolve => {
    reply = () => resolve({ ok: false, error: "revoked" });
  }));
  vi.useFakeTimers();
  try {
    graph.find("message", "Ad", "typing");
    vi.advanceTimersByTime(150);
    graph.find("author", "Ada", "typing");
    session.update({ ...panel, place: "window" });
    vi.advanceTimersByTime(150);
    expect(git.search).not.toHaveBeenCalled();
    vi.advanceTimersByTime(100);
    expect(git.search).toHaveBeenCalledWith("repo", "a", { kind: "author", text: "Ada" }, undefined);
    graph.find("author", "Adams", "typing");
    reply();
    await vi.advanceTimersByTimeAsync(250);
    expect(graph.getSnapshot()?.text).toBe("Adams");
    expect(git.search.mock.calls.map(call => call[2].kind)).toEqual(["author", "clear", "author"]);
  } finally {
    graph.dispose();
    session.dispose();
    vi.useRealTimers();
  }
});

it("keeps invalid queries and pending edits out of Git after navigation or a checkout change", async () => {
  const { graph, git, session } = await fixture(false);
  vi.useFakeTimers();
  try {
    graph.find("sha", "bad", "typing");
    graph.find("sha", "bad!", "typing");
    vi.advanceTimersByTime(250);
    graph.find("sha", "a".repeat(41));
    graph.find("path", "../outside");
    graph.find("message", "pending", "typing");
    graph.openTip("a".repeat(40));
    vi.advanceTimersByTime(250);
    expect(graph.history.getSnapshot().selected?.oid).toBe("a".repeat(40));
    graph.find("message", "old checkout", "typing");
    session.update({ ...panel, workspace: { ...panel.workspace, instance: "two" } });
    await vi.advanceTimersByTimeAsync(250);
    expect(session.getSnapshot().snapshot?.repository?.graphVersion).toBe("b");
    expect(graph.getInput().text).toBe("");
    graph.find("author", "hidden", "typing");
    session.update({ place: "hidden" });
    vi.advanceTimersByTime(250);
    expect(git.search).not.toHaveBeenCalled();
  } finally {
    graph.dispose();
    session.dispose();
    vi.useRealTimers();
  }
});

it("clears a revoked walk even after notifications stopped", async () => {
  const { git, graph, session } = await fixture();
  graph.find("message", "match");
  await vi.waitFor(() => expect(graph.getSnapshot()?.next).toBe("next"));
  git.search.mockResolvedValueOnce({ ok: false, error: "revoked" });
  graph.clear();
  await vi.waitFor(() => expect(session.getSnapshot().failure).toBe("revoked"));
  expect(graph.getSnapshot()).toBeNull();
  expect(graph.history.getSnapshot().rows.length).toBe(0);
  graph.dispose();
  session.dispose();
});

it("refreshes stale search once and restores a selected hit outside the loaded graph", async () => {
  const { git, graph, session } = await fixture(false);
  graph.find("message", "match");
  await vi.waitFor(() => expect(graph.getSnapshot()?.next).toBe("next"));
  graph.history.select(hit);
  git.search.mockResolvedValueOnce({ ok: false, error: "stale" });
  graph.more();
  await vi.waitFor(() => expect(git.snapshot).toHaveBeenCalledTimes(2));
  expect(git.search.mock.calls.map(call => call[1])).toEqual(["a", "a", "b"]);
  expect(graph.history.getSnapshot().selected?.oid).toBe(hit.oid);
  graph.dispose();
  session.dispose();
});

it("opens a pinned tip outside the loaded rows without displacing a later choice or restarting the walk", async () => {
  const { git, graph, session, snapshot } = await fixture(false);
  const updated = snapshot("b");
  const tag = "d".repeat(40);
  updated.repository?.refs.push({ name: "refs/tags/release", oid: tag, commit: hit.oid, symbolic: null, upstream: null });
  git.snapshot.mockResolvedValueOnce(ok(updated));
  session.refresh();
  await vi.waitFor(() => expect(graph.labels(hit.oid)).toEqual(["tag release"]));
  expect(graph.labels(tag)).toBeUndefined();
  git.search.mockResolvedValueOnce(ok({ scope: "repo", version: "b", rows: [hit], next: null }));
  graph.openTip(hit.oid);
  await vi.waitFor(() => expect(graph.history.getSnapshot().selected?.oid).toBe(hit.oid));
  expect(git.search).toHaveBeenCalledWith("repo", "b", { kind: "tip", oid: hit.oid }, undefined);
  const walks = git.graph.mock.calls.length;
  graph.openTip(hit.oid);
  graph.openTip("a".repeat(40));
  await Promise.all(git.search.mock.results.map(call => call.value));
  expect(graph.history.getSnapshot().selected?.oid).toBe("a".repeat(40));
  graph.openTip(hit.oid);
  graph.workingTree();
  await Promise.all(git.search.mock.results.map(call => call.value));
  expect(graph.history.getSnapshot().selected).toBeNull();
  expect(graph.getSnapshot()).toBeNull();
  expect(git.graph).toHaveBeenCalledTimes(walks);
  graph.dispose();
  session.dispose();
});
