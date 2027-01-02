import { expect, it, vi } from "vitest";
import type { GitGraphRow, GitOperations, GitReference, GitSnapshot, VisibleView } from "@keepdeck/plugin-api";
import { createGraphModel } from "./graphModel";
import { commitHeight } from "./graphWalk";
import { historyQuery } from "./historyQuery";
import { createSession } from "./session";
import { tagRef } from "./tagComparison";

const panel: VisibleView = {
  place: "panel", interactive: true, selectedPaneId: null,
  workspace: { id: "ws", instance: "one", name: "Example", cwd: "/repo", panes: [], teams: [] },
};
const ok = <T>(value: T) => ({ ok: true, value } as const);
const hit: GitGraphRow = {
  oid: "c".repeat(40), parents: [], subject: "match", author: "A", timestamp: 0,
  subjectTruncated: false, authorTruncated: false,
};

async function fixture(lost = true, checkoutId?: string, tags: GitReference[] = [], supportsBranchSolo?: true) {
  const head = { kind: "detached", oid: "a".repeat(40) } as const;
  const snapshot = (graphVersion: string, refs = tags): GitSnapshot => ({
    scope: "repo", version: "status", head, changes: [], submodulesUnchecked: false,
    repository: { graphVersion, refs: [...refs], upstream: null, ahead: null, behind: null, resolved: [], operation: { kind: "none" } },
  });
  const git = {
    supportsBranchSolo,
    branchSummary: vi.fn<GitOperations["branchSummary"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    syncOptions: vi.fn<GitOperations["syncOptions"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    startSync: vi.fn<GitOperations["startSync"]>().mockResolvedValue({ ok: false, error: "stale" }),
    cancelSync: vi.fn<GitOperations["cancelSync"]>().mockResolvedValue(undefined),
    discover: vi.fn<GitOperations["discover"]>().mockResolvedValue(ok({ head, scope: "repo", linked: false, extent: "checkout", checkoutId })),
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

it("keeps Solo on the exact branch through graph changes and restores the general reading position", async () => {
  const { graph, git, session, snapshot } = await fixture(false, "1".repeat(64), [], true);
  const remoteName = { bytes: [...new TextEncoder().encode("refs/remotes/origin/raw-"), 255] };
  const oid = (index: number) => index.toString(16).padStart(40, "0");
  const older = Array.from({ length: 400 }, (_, index) => ({
    ...hit, oid: oid(index + 1), parents: index < 399 ? [oid(index + 2)] : [],
  }));
  const oldest = older[older.length - 1];
  const common = { ...hit, oid: "b".repeat(40), parents: [older[0].oid] };
  const side = { ...hit, oid: "e".repeat(40), parents: [common.oid] };
  const head = { ...hit, oid: "a".repeat(40), parents: [side.oid] };
  const merge = { ...hit, parents: [common.oid, side.oid] };
  const updatedTip = { ...hit, oid: "f".repeat(40), parents: [merge.oid] };
  const peerCommit = { ...hit, oid: "d".repeat(40), parents: [side.oid] };
  const tracking = { name: remoteName, oid: merge.oid, commit: merge.oid, symbolic: null, upstream: null };
  const peer = { ...tracking, name: "refs/heads/peer" };
  const main = { ...peer, name: "refs/heads/main", oid: head.oid, commit: head.oid };
  const alias = { ...peer, name: "refs/remotes/origin/HEAD", symbolic: remoteName };
  const query = { kind: "branchSolo", name: remoteName, oid: merge.oid };
  function observe(version: string, refs: GitReference[]) {
    const updated = snapshot(version, refs);
    updated.head = { kind: "branch", branch: "main", oid: head.oid };
    git.snapshot.mockResolvedValue(ok(updated));
    session.refresh();
  }
  const all = [head, merge, side, common];
  git.graph.mockImplementation(async (scope, version) => ok({ scope, version, next: null,
    rows: version === "b" || version === "e" ? all : version === "d" ? [updatedTip, peerCommit, ...all] : [peerCommit, ...all],
  }));
  let releaseOldPage: (() => void) | undefined;
  let releaseConfirmation: (() => void) | undefined;
  const oldPage = new Promise<void>(resolve => { releaseOldPage = resolve; });
  const confirmation = new Promise<void>(resolve => { releaseConfirmation = resolve; });
  git.search.mockImplementation(async (scope, version, search, next) => {
    if (search.kind !== "branchSolo") return ok({ scope, version, rows: [], next: null });
    const chain = search.oid === merge.oid ? [merge, common, ...older] : [updatedTip, merge, common, ...older];
    if (version === "b" && next === "b:384") await oldPage;
    if (!next && search.after) {
      if (version === "c") await confirmation;
      const after = chain.findIndex(row => row.oid === search.after);
      if (after < 0 || version === "shallow") return { ok: false, error: "stale" };
      return ok({ scope, version, rows: [], next: after + 1 < chain.length ? `${version}:${after + 1}` : null });
    }
    const start = next ? Number(next.split(":")[1]) : 0;
    const end = start + 128;
    return ok({ scope, version, rows: chain.slice(start, end), next: end < chain.length ? `${version}:${end}` : null });
  });

  try {
    observe("b", [tracking, peer, main, alias]);
    await vi.waitFor(() => expect(graph.history.getSnapshot().rowsVersion).toBe("b"));
    expect(graph.canSolo(alias.name)).toBe(false);
    graph.remember(false, 2 * commitHeight);
    graph.openSolo(remoteName);
    await vi.waitFor(() => expect(graph.getSnapshot()?.more).toBe(true));
    expect(git.search).toHaveBeenLastCalledWith("repo", "b", query, undefined);
    expect(graph.getSnapshot()?.rows.at(0)?.parents).toEqual([common.oid, side.oid]);
    expect(graph.line(merge)).toMatchObject({ column: 0, width: 20, parents: [0], merge: true });
    expect(graph.rowRefs().labels.get(merge.oid)).toEqual(["origin/raw-\\xff"]);
    expect(graph.rowRefs().tips.get(merge.oid)?.[0].current).toBe(false);
    expect(graph.rowRefs().labels.get(head.oid)).toEqual(["HEAD"]);
    graph.more();
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.end).toBe(256));
    expect(git.search).toHaveBeenLastCalledWith("repo", "b", query, "b:128");
    graph.more();
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.end).toBe(384));
    expect(graph.getSnapshot()?.rows.locate(side.oid)).toBeUndefined();
    const top = 280 * commitHeight + 9;
    const selected = older[278];
    const window = graph.getSnapshot()?.rows;
    const revision = graph.getSnapshot()?.revision;
    const after = window?.at(383)?.oid;
    graph.history.select(selected);
    graph.remember(true, top);
    graph.more();
    expect(git.search).toHaveBeenLastCalledWith("repo", "b", query, "b:384");

    const newPeer = { ...peer, oid: peerCommit.oid, commit: peerCommit.oid };
    observe("c", [tracking, newPeer, main]);
    await vi.waitFor(() => expect(graph.history.getSnapshot().rowsVersion).toBe("c"));
    expect(graph.getSnapshot()?.revalidating).toBe(true);
    expect(graph.getSnapshot()?.rows).toBe(window);
    expect(graph.history.getSnapshot().selected).toBe(selected);
    releaseConfirmation?.();
    await vi.waitFor(() => expect(graph.getSnapshot()?.loading).toBe(false));
    expect(graph.getSnapshot()?.mode).toBe("branchSolo");
    expect(git.search.mock.calls.filter(([, version]) => version === "c")).toEqual([
      ["repo", "c", { ...query, after }],
    ]);
    expect(graph.place(true)).toBe(top);
    expect(graph.getSnapshot()?.rows).toBe(window);
    expect(graph.getSnapshot()?.revision).toBe(revision);
    expect(graph.history.getSnapshot().selected).toBe(selected);
    releaseOldPage?.();
    graph.more();
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.end).toBe(402));
    expect(git.search.mock.calls.filter(([, version]) => version === "c")).toEqual([
      ["repo", "c", { ...query, after }],
      ["repo", "c", query, "c:384"],
    ]);
    expect(graph.getSnapshot()?.rows.at(384)).toBe(older[382]);
    expect(graph.history.getSnapshot().selected).toBe(selected);

    const foreignTag = { ...newPeer, name: "refs/tags/also-peer" };
    observe("eof", [tracking, newPeer, main, foreignTag]);
    await vi.waitFor(() => expect(graph.history.getSnapshot().rowsVersion).toBe("eof"));
    await vi.waitFor(() => expect(graph.getSnapshot()?.loading).toBe(false));
    expect(git.search.mock.calls.filter(([, version]) => version === "eof")).toEqual([
      ["repo", "eof", { ...query, after: oldest.oid }],
    ]);
    expect(graph.getSnapshot()?.more).toBe(false);
    expect(graph.place(true)).toBe(top);
    expect(graph.history.getSnapshot().selected).toBe(selected);

    observe("shallow", [tracking, newPeer, main, foreignTag]);
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.end).toBe(128));
    expect(git.search.mock.calls.filter(([, version]) => version === "shallow")).toEqual([
      ["repo", "shallow", { ...query, after: oldest.oid }],
      ["repo", "shallow", query, undefined],
    ]);
    expect(graph.history.getSnapshot().selected).toBeNull();
    expect(graph.place(true)).toBeUndefined();

    const moved = { ...tracking, oid: updatedTip.oid, commit: updatedTip.oid };
    observe("d", [moved, newPeer, main]);
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.at(0)).toBe(updatedTip));
    expect(git.search).toHaveBeenLastCalledWith("repo", "d", { ...query, oid: updatedTip.oid }, undefined);
    await vi.waitFor(() => expect(graph.history.getSnapshot().rowsVersion).toBe("d"));
    graph.workingTree();
    expect(git.search).toHaveBeenLastCalledWith("repo", "d", { kind: "clear" });
    expect(graph.getSnapshot()).toBeNull();
    expect(graph.place(false)).toBe(4 * commitHeight);

    graph.openSolo(remoteName);
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.at(0)).toBe(updatedTip));
    observe("e", [peer, main]);
    await vi.waitFor(() => expect(graph.getSoloUnavailable()).toEqual(remoteName));
    expect(graph.getSnapshot()).toBeNull();
    expect(graph.canSolo(remoteName)).toBe(false);
    expect(git.search.mock.calls.some(([, version]) => version === "e")).toBe(false);
    expect(session.getSnapshot().snapshot?.head).toEqual({ kind: "branch", branch: "main", oid: head.oid });
    expect(git.planBranch).not.toHaveBeenCalled();
  } finally {
    releaseOldPage?.();
    releaseConfirmation?.();
    graph.dispose();
    session.dispose();
  }
});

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
  await vi.waitFor(() => expect(graph.rowRefs().tips.get(hit.oid)).toHaveLength(6));
  const tips = graph.rowRefs().tips.get(hit.oid);
  expect(tips?.map(t => [t.kind, t.label])).toEqual([
    ["head", "HEAD"], ["branch", "main"], ["branch", "kd/a"], ["remote", "origin/main"], ["tag", "v1"], ["tag", "latest"],
  ]);
  expect(tips?.[1].current).toBe(true);
  expect(tips?.[3].upstream).toBe(true);
  expect(graph.rowRefs().tips.get("b".repeat(40))).toBeUndefined();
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

it("searches literal paths and keeps hex words, human names and email addresses in the combined walk", () => {
  for (const text of ["deadbeef", "Alice", "A. B.", "sam@example.org", "Fix parser.ts", "линия 12"]) {
    expect(historyQuery(text)?.query).toEqual({ kind: "text", text });
  }
  for (const path of ["README.md", "Makefile", "src/a b.txt", ".gitignore", "docs/путь", "src/[foo]*"]) {
    expect(historyQuery(path)?.query).toEqual({ kind: "path", path });
  }
  expect(historyQuery("./notes")?.query).toEqual({ kind: "path", path: "notes" });
  expect(historyQuery("src/")?.query).toEqual({ kind: "path", path: "src" });
  for (const path of ["/outside", "a//b", "../x", "./", "x/../y", "x/./y", "a\0b", "a\nb", "가".repeat(1500)]) {
    expect(historyQuery(path)).toBeUndefined();
  }
});

it("tries the text walk once when an ambiguous path misses, and honors an explicit path", async () => {
  const { graph, git, session } = await fixture(false);
  git.search.mockImplementation(async (scope, version, query) => ok({
    scope, version, rows: query.kind === "text" ? [hit] : [], next: null,
  }));
  graph.find("release/one");
  await vi.waitFor(() => expect(graph.getSnapshot()?.rows.at(0)).toEqual(hit));
  graph.find("./release/one");
  await vi.waitFor(() => expect(graph.getSnapshot()?.loading).toBe(false));
  expect(graph.getSnapshot()?.rows.length).toBe(0);
  expect(git.search.mock.calls.map(call => call[2])).toEqual([
    { kind: "path", path: "release/one" }, { kind: "text", text: "release/one" }, { kind: "path", path: "release/one" },
  ]);
  graph.dispose();
  session.dispose();
});

it("retains a single completed page through typing, a late reply, failure and retry", async () => {
  const { graph, git, session } = await fixture(false);
  git.search.mockResolvedValueOnce(ok({ scope: "repo", version: "a", rows: [hit], next: null }));
  graph.find("hit");
  await vi.waitFor(() => expect(graph.displayed()?.rows.at(0)).toEqual(hit));
  const old = graph.displayed();
  let release!: () => void;
  git.search.mockImplementationOnce(() => new Promise(resolve => {
    release = () => resolve(ok({ scope: "repo", version: "a", rows: [], next: null }));
  }));
  graph.find("pending");
  expect(graph.displayed()).toBe(old);
  graph.find("new", "typing");
  expect(graph.displayed()).toBe(old);
  git.search.mockResolvedValueOnce({ ok: false, error: "unavailable" });
  graph.find("new");
  release();
  await vi.waitFor(() => expect(graph.getSnapshot()?.failure).toBe("unavailable"));
  expect(graph.displayed()).toBe(old);
  git.search.mockResolvedValueOnce(ok({ scope: "repo", version: "a", rows: [], next: null }));
  graph.retry();
  await vi.waitFor(() => expect(graph.displayed()?.rows.length).toBe(0));
  expect(graph.getSnapshot()?.text).toBe("new");
  graph.clear();
  expect(graph.displayed()).toBeUndefined();
  graph.dispose();
  session.dispose();
});

it("keeps a filtered branch walk pinned through a refresh and drops late results when selecting another base", async () => {
  const { graph, git, session } = await fixture(false);
  const first = { kind: "commit", oid: "b".repeat(40) } as const;
  const second = { kind: "commit", oid: "d".repeat(40) } as const;
  try {
    graph.openBranch(first);
    await vi.waitFor(() => expect(graph.getSnapshot()?.revision).toBeDefined());
    graph.find("./docs/path");
    const filtered = { kind: "branchRange", target: { head: "a".repeat(40), base: first }, filter: "./docs/path" };
    expect(git.search).toHaveBeenLastCalledWith("repo", "a", filtered, undefined);
    let reply!: () => void;
    git.search.mockImplementationOnce(() => new Promise(resolve => {
      reply = () => resolve(ok({ scope: "repo", version: "b", rows: [{ ...hit, subject: "old base" }], next: null }));
    }));
    session.refresh();
    await vi.waitFor(() => expect(git.search).toHaveBeenLastCalledWith("repo", "b", filtered, undefined));
    graph.openBranch(second);
    reply();
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.at(0)?.subject).toBe("match"));
    graph.find("before\nafter");
    expect(graph.getInput().invalid).toBe(true);
    graph.find("");
    expect(git.search).toHaveBeenLastCalledWith("repo", "b",
      { kind: "branchRange", target: { head: "a".repeat(40), base: second }, filter: null }, undefined);
    expect(git.search.mock.calls.every(([, , q]) => q.kind === "clear" || q.kind === "branchRange")).toBe(true);
  } finally {
    graph.dispose();
    session.dispose();
  }
});

it("searches only the last edit across a window move and retires replies before the next search starts", async () => {
  const { graph, git, session } = await fixture(false);
  let reply!: () => void;
  git.search.mockImplementationOnce(() => new Promise(resolve => {
    reply = () => resolve({ ok: false, error: "revoked" });
  }));
  vi.useFakeTimers();
  try {
    graph.find("Ad", "typing");
    vi.advanceTimersByTime(150);
    graph.find("Ada", "typing");
    session.update({ ...panel, place: "window" });
    vi.advanceTimersByTime(150);
    expect(git.search).not.toHaveBeenCalled();
    vi.advanceTimersByTime(100);
    expect(git.search).toHaveBeenCalledWith("repo", "a", { kind: "text", text: "Ada" }, undefined);
    graph.find("Adams", "typing");
    reply();
    await vi.advanceTimersByTimeAsync(250);
    expect(graph.getSnapshot()?.text).toBe("Adams");
    expect(git.search.mock.calls.map(call => call[2].kind)).toEqual(["text", "clear", "text"]);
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
    graph.find("bad", "typing");
    graph.find("a\0b", "typing");
    vi.advanceTimersByTime(250);
    graph.find("a".repeat(4097));
    graph.find("../outside");
    graph.find("pending", "typing");
    graph.openTip("a".repeat(40));
    vi.advanceTimersByTime(250);
    expect(graph.history.getSnapshot().selected?.oid).toBe("a".repeat(40));
    graph.find("old checkout", "typing");
    session.update({ ...panel, workspace: { ...panel.workspace, instance: "two" } });
    await vi.advanceTimersByTimeAsync(250);
    expect(session.getSnapshot().snapshot?.repository?.graphVersion).toBe("b");
    expect(graph.getInput().text).toBe("");
    graph.find("hidden", "typing");
    session.update({ place: "hidden" });
    vi.advanceTimersByTime(250);
    expect(git.search).not.toHaveBeenCalled();
  } finally {
    graph.dispose();
    session.dispose();
    vi.useRealTimers();
  }
});

it("replays the text only for the same verified checkout after the dock reopens", async () => {
  const { graph, git, session } = await fixture(false, "1".repeat(64));
  graph.find("latest");
  await vi.waitFor(() => expect(graph.getSnapshot()?.more).toBe(true));
  session.update({ place: "hidden" });
  expect(graph.displayed()).toBeUndefined();
  expect(graph.getSnapshot()).toBeNull();
  let resume!: () => void;
  git.search.mockImplementationOnce((scope, version) => new Promise(resolve => {
    resume = () => resolve(ok({ scope, version, rows: [hit], next: "next" }));
  }));
  session.update(panel);
  await vi.waitFor(() => expect(graph.history.getSnapshot().rows.length).toBe(1));
  expect(graph.displayed()?.rows.length).toBe(0);
  resume();
  await vi.waitFor(() => expect(graph.getSnapshot()?.more).toBe(true));
  expect(graph.getInput().text).toBe("latest");
  expect(git.search).toHaveBeenLastCalledWith("repo", "b", { kind: "text", text: "latest" }, undefined);
  session.update({ place: "hidden" });
  git.discover.mockResolvedValueOnce(ok({ head: { kind: "detached", oid: hit.oid },
    scope: "repo", linked: false, extent: "checkout", checkoutId: "2".repeat(64) }));
  session.update(panel);
  await vi.waitFor(() => expect(graph.history.getSnapshot().rows.length).toBe(1));
  expect(graph.getInput().text).toBe("");
  expect(graph.displayed()).toBeUndefined();
  expect(git.search).toHaveBeenCalledTimes(2);
  graph.dispose();
  session.dispose();
});

it("keeps a debounced edit pending when the graph version changes", async () => {
  const { graph, git, session } = await fixture(false);
  vi.useFakeTimers();
  try {
    graph.find("old", "typing");
    session.refresh();
    await vi.advanceTimersByTimeAsync(100);
    expect(session.getSnapshot().snapshot?.repository?.graphVersion).toBe("b");
    graph.find("new", "typing");
    await vi.advanceTimersByTimeAsync(150);
    expect(git.search).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(100);
    expect(git.search).toHaveBeenCalledOnce();
    expect(git.search).toHaveBeenCalledWith("repo", "b", { kind: "text", text: "new" }, undefined);
  } finally {
    graph.dispose();
    session.dispose();
    vi.useRealTimers();
  }
});

it("clears a revoked walk even after notifications stopped", async () => {
  const { git, graph, session } = await fixture();
  graph.find("match");
  await vi.waitFor(() => expect(graph.getSnapshot()?.more).toBe(true));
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
  graph.find("match");
  await vi.waitFor(() => expect(graph.getSnapshot()?.more).toBe(true));
  graph.history.select(hit);
  git.search.mockResolvedValueOnce({ ok: false, error: "stale" });
  graph.more();
  await vi.waitFor(() => expect(git.snapshot).toHaveBeenCalledTimes(2));
  expect(git.search.mock.calls.map(call => call[1])).toEqual(["a", "a", "b"]);
  expect(graph.history.getSnapshot().selected?.oid).toBe(hit.oid);
  graph.dispose();
  session.dispose();
});

const release = { name: "refs/tags/release/new", oid: "d".repeat(40), commit: hit.oid, symbolic: null, upstream: null };
const base = { ...release, name: "refs/tags/first", oid: "e".repeat(40), commit: "f".repeat(40) };
const alias = { ...release, name: "refs/tags/alias" };
const range = { to: tagRef(release), from: tagRef(base) };

it("keeps the confirmed lower bound while retrying tag pages from the top", async () => {
  const { graph, git, session } = await fixture(false, undefined, [release, base]);
  const commits = Array.from({ length: 257 }, (_, index) => ({
    ...hit, oid: (index + 1).toString(16).padStart(40, "0"), subject: "commit " + index,
  }));
  let thirdAvailable = false;
  git.search.mockImplementation(async (scope, version, _query, next) => {
    const start = Number(next ?? 0);
    if (start === 256 && !thirdAvailable) return { ok: false, error: "unavailable" };
    const end = Math.min(start + 128, commits.length);
    return ok({ scope, version, rows: commits.slice(start, end), next: end < commits.length ? String(end) : null,
      ...(start === 0 && { tagRange: range }) });
  });
  try {
    graph.openTags(range.to);
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.length).toBe(128));
    graph.more();
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.length).toBe(256));
    expect(graph.getSnapshot()?.more).toBe(true);
    graph.remember(true, 250 * commitHeight);
    graph.more();
    await vi.waitFor(() => expect(graph.getSnapshot()?.failure).toBe("unavailable"));

    graph.remember(true, 0);
    const revision = graph.getSnapshot()?.revision;
    thirdAvailable = true;
    graph.retry();
    await vi.waitFor(() => expect(graph.getSnapshot()?.loading).toBe(false));
    expect(graph.getSnapshot()).toMatchObject({ rows: { length: 256, end: 128 }, more: true, revision });
    expect(graph.place(true)).toBe(0);
    expect(git.search.mock.calls.map(call => call[3])).toEqual([undefined, "128", "256", undefined]);

    graph.remember(true, 118 * commitHeight);
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.end).toBe(256));
    expect(graph.getSnapshot()?.more).toBe(true);
    graph.more();
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.length).toBe(257));
    const result = graph.getSnapshot();
    expect(result?.more).toBe(false);
    expect(commits.map((_, index) => result?.rows.at(index)?.oid)).toEqual(commits.map(row => row.oid));
    expect(graph.place(true)).toBe(118 * commitHeight);
    expect(git.search.mock.calls.map(call => call[3])).toEqual([undefined, "128", "256", undefined, "128", "256"]);
  } finally {
    graph.dispose();
    session.dispose();
  }
});

it("keeps the confirmed range on continuation and returns from a selected commit to the same summary", async () => {
  const { graph, git, session } = await fixture(false, undefined, [release, base]);
  const page = { scope: "repo", version: "a", rows: [hit], next: null };
  git.search.mockResolvedValueOnce(ok({ ...page, tagRange: range, next: "second" }))
    .mockResolvedValueOnce(ok({ ...page, rows: [{ ...hit, oid: "b".repeat(40) }] }));
  graph.history.select(hit);
  graph.openTags(range.to);
  expect(graph.history.getSnapshot().selected).toBeNull();
  await vi.waitFor(() => expect(graph.getSnapshot()?.more).toBe(true));
  const first = graph.getSnapshot();
  expect(first?.tagComparison).toEqual({ range, target: hit.oid, choice: { kind: "direct", left: base.commit, right: hit.oid } });
  graph.history.select(hit);
  graph.more();
  await vi.waitFor(() => expect(graph.getSnapshot()?.rows.length).toBe(2));
  expect(git.search).toHaveBeenLastCalledWith("repo", "a", { kind: "tagRange", to: range.to, from: { kind: "auto" } }, "second");
  expect(graph.history.getSnapshot().selected).toBe(hit);
  graph.history.select(null);
  expect(graph.getSnapshot()?.revision).toBe(first?.revision);
  expect(graph.getSnapshot()?.tagComparison).toBe(first?.tagComparison);
  graph.workingTree();
  expect(graph.getSnapshot()).toBeNull();
  expect(graph.displayed()).toBeUndefined();
  expect(git.graph).toHaveBeenCalledOnce();
  graph.dispose();
  session.dispose();
});

it("holds just the last confirmed rows across rapid tag changes and ignores replies after replacement or exit", async () => {
  const { graph, git, session } = await fixture(false, undefined, [release, base, alias]);
  const page = { scope: "repo", version: "a", rows: [hit], next: null, tagRange: range };
  git.search.mockResolvedValueOnce(ok(page));
  graph.openTags(range.to);
  await vi.waitFor(() => expect(graph.getSnapshot()?.tagComparison).toBeDefined());
  const painted = graph.displayed();
  let releaseOld!: () => void;
  git.search.mockImplementationOnce(() => new Promise(resolve => {
    releaseOld = () => resolve({ ok: false, error: "revoked" });
  }));
  graph.openTags(range.to, { kind: "start" });
  expect(graph.displayed()).toBe(painted);
  const equal = { to: range.to, from: tagRef(alias) };
  git.search.mockResolvedValueOnce(ok({ ...page, rows: [] })) // clear
    .mockResolvedValueOnce(ok({ ...page, rows: [], tagRange: equal }));
  graph.openTags(range.to, { kind: "tag", tag: equal.from });
  expect(graph.getSnapshot()?.revision).toBeUndefined();
  expect(graph.getSnapshot()?.tagComparison).toBeUndefined();
  expect(graph.displayed()).toBe(painted);
  releaseOld();
  await vi.waitFor(() => expect(graph.getSnapshot()?.loading).toBe(false));
  expect(graph.getSnapshot()?.revision).not.toBe(painted?.revision);
  expect(graph.getSnapshot()?.tagComparison?.choice).toEqual({ kind: "direct", left: hit.oid, right: hit.oid });
  expect(graph.displayed()?.rows.length).toBe(0);
  let finish!: () => void;
  git.search.mockImplementationOnce(() => new Promise(resolve => { finish = () => resolve(ok(page)); }));
  graph.openTags(range.to);
  graph.workingTree();
  finish();
  await Promise.all(git.search.mock.results.map(call => call.value));
  expect(git.search.mock.calls.map(call => call[2].kind)).toEqual(["tagRange", "tagRange", "clear", "tagRange", "tagRange", "clear"]);
  expect(graph.getSnapshot()).toBeNull();
  expect(graph.displayed()).toBeUndefined();
  graph.dispose();
  session.dispose();
});

it("refuses a replaced starting tag on a new graph version without retrying its name", async () => {
  const { graph, git, session, snapshot } = await fixture(false, undefined, [release, base]);
  git.search.mockResolvedValue(ok({ scope: "repo", version: "a", rows: [hit], next: null, tagRange: range }));
  graph.openTags(range.to, { kind: "tag", tag: range.from });
  await vi.waitFor(() => expect(graph.getSnapshot()?.tagComparison).toBeDefined());
  graph.history.select(hit);
  git.snapshot.mockResolvedValue(ok(snapshot("b", [release, { ...base, oid: "9".repeat(40) }])));
  session.refresh();
  await vi.waitFor(() => expect(graph.getSnapshot()?.failure).toBe("stale"));
  expect(graph.getSnapshot()?.revision).toBeUndefined();
  expect(graph.getSnapshot()?.tagComparison).toBeUndefined();
  expect(graph.history.getSnapshot().selected).toBeNull();
  expect(git.search).toHaveBeenCalledOnce();
  graph.dispose();
  session.dispose();
});

it("resumes auto for the same checkout only and rejects stale continuations without a refresh loop", async () => {
  const { graph, git, session } = await fixture(false, "1".repeat(64), [release, base]);
  git.search.mockImplementation(async (scope, version) => ok({ scope, version, rows: [hit], next: "next",
    tagRange: version === "a" ? range : { to: range.to, from: null } }));
  graph.openTags(range.to);
  await vi.waitFor(() => expect(graph.getSnapshot()?.tagComparison?.choice).toBeDefined());
  graph.history.select(hit);
  session.update({ place: "hidden" });
  session.update(panel);
  await vi.waitFor(() => expect(graph.getSnapshot()?.tagComparison?.range.from).toBeNull());
  expect(graph.getSnapshot()?.tagComparison?.choice).toBeUndefined();
  expect(graph.history.getSnapshot().selected).toBeNull();
  expect(git.search).toHaveBeenLastCalledWith("repo", "b", { kind: "tagRange", to: range.to, from: { kind: "auto" } }, undefined);
  git.search.mockResolvedValueOnce({ ok: false, error: "stale" });
  graph.more();
  await vi.waitFor(() => expect(graph.getSnapshot()?.failure).toBe("stale"));
  expect(graph.getSnapshot()?.tagComparison).toBeUndefined();
  expect(graph.getSnapshot()?.revision).toBeUndefined();
  expect(git.snapshot).toHaveBeenCalledTimes(2);
  session.update({ place: "hidden" });
  git.discover.mockResolvedValueOnce(ok({ head: { kind: "detached", oid: hit.oid },
    scope: "repo", linked: false, extent: "checkout", checkoutId: "2".repeat(64) }));
  session.update(panel);
  await vi.waitFor(() => expect(graph.history.getSnapshot().rows.length).toBe(1));
  expect(graph.getSnapshot()).toBeNull();
  expect(graph.displayed()).toBeUndefined();
  expect(git.search).toHaveBeenCalledTimes(3);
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
  expect(git.search).toHaveBeenCalledOnce();
  expect(graph.history.getSnapshot().selected?.oid).toBe(hit.oid);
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

it.each(["graph", "search"])("restores only commits still in the branch range with %s finishing first", async first => {
  const name = "refs/remotes/origin/trunk";
  const trunk = { ...base, oid: base.commit, name };
  const head = { ...hit, oid: "a".repeat(40) };
  const { graph, git, session, snapshot } = await fixture(false, undefined, [trunk]);
  const page = { scope: "repo", rows: [head], next: null };
  try {
    git.search.mockResolvedValueOnce(ok({ ...page, version: "a" }));
    graph.openBranch({ kind: "ref", name });
    await vi.waitFor(() => expect(graph.getSnapshot()?.rows.at(0)).toBe(head));
    graph.history.select(head);

    git.graph.mockResolvedValueOnce(ok({ ...page, version: "b", rows: [hit], next: "more" }));
    git.search.mockResolvedValueOnce(ok({ ...page, version: "b", rows: [hit], next: "more" }))
      .mockResolvedValueOnce(ok({ ...page, version: "b" }));
    session.refresh();
    await vi.waitFor(() => expect(graph.getSnapshot()?.more).toBe(true));
    expect(graph.history.getSnapshot().selected).toBeNull();
    graph.more();
    await vi.waitFor(() => expect(graph.history.getSnapshot().selected).toBe(head));

    const merged = { ...trunk, oid: head.oid, commit: head.oid };
    git.snapshot.mockResolvedValueOnce(ok(snapshot("c", [merged])));
    let release!: () => void;
    const gate = new Promise<void>(resolve => { release = resolve; });
    git.graph.mockImplementationOnce(async () => {
      if (first === "search") await gate;
      return ok({ ...page, version: "c" });
    });
    git.search.mockImplementationOnce(async () => {
      if (first === "graph") await gate;
      return ok({ ...page, version: "c", rows: [] });
    });
    session.refresh();
    await vi.waitFor(() => expect(first === "graph" ? graph.history.getSnapshot().rowsVersion === "c"
      : graph.getSnapshot()?.rows.length === 0 && !graph.getSnapshot()?.loading).toBe(true));
    expect(graph.history.getSnapshot().selected).toBeNull();
    release();
    await vi.waitFor(() => {
      expect(graph.history.getSnapshot().rowsVersion).toBe("c");
      expect(graph.getSnapshot()?.loading).toBe(false);
    });
    expect(graph.history.getSnapshot().selected).toBeNull();
    expect(graph.getSnapshot()?.rows.length).toBe(0);
  } finally {
    graph.dispose();
    session.dispose();
  }
});
