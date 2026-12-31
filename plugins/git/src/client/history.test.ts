import { expect, it, vi } from "vitest";
import type {
  GitGraphPage, GitGraphRow, GitHead, GitOperations, GitResult, GitSnapshot, VisibleView,
} from "@keepdeck/plugin-api";
import { createHistory, type FirstPages, type History } from "./history";
import { commitHeight } from "./graphWalk";
import { createSession, targetOf } from "./session";

const panel: VisibleView = {
  place: "panel", interactive: true, selectedPaneId: null,
  workspace: {
    id: "ws", instance: "one", name: "Example", cwd: "/repo", panes: [],
    teams: [{ id: "review", name: "Review", cwd: "/review" }],
  },
};
const head: GitHead = { kind: "unborn", branch: "main" };
const ok = <T>(value: T) => ({ ok: true, value } as const);
const stale = { ok: false, error: "stale" } as const;
const row = (oid: string): GitGraphRow => ({
  oid, parents: [], subject: oid, author: "A", timestamp: 0, authorTruncated: false, subjectTruncated: false,
});
const snapshot = (scope: string, graphVersion = "g1", version = "w1"): GitSnapshot => ({
  scope, version, head, changes: [], submodulesUnchecked: false,
  repository: { graphVersion, refs: [], upstream: null, ahead: null, behind: null, resolved: [], operation: { kind: "none" } },
});
const page = (oids: string[], next: string | null = null, scope = "root", version = "g1") =>
  ok({ scope, version, rows: oids.map(row), next });

function fixture(pages: FirstPages = new Map(), checkoutId?: string) {
  const git = {
    branchSummary: vi.fn<GitOperations["branchSummary"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    syncOptions: vi.fn<GitOperations["syncOptions"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    startSync: vi.fn<GitOperations["startSync"]>().mockResolvedValue({ ok: false, error: "stale" }),
    cancelSync: vi.fn<GitOperations["cancelSync"]>().mockResolvedValue(undefined),
    discover: vi.fn<GitOperations["discover"]>().mockImplementation(async (_, team) =>
      ok({ scope: team ?? "root", checkoutId, head, linked: false, extent: "checkout" as const })),
    snapshot: vi.fn<GitOperations["snapshot"]>().mockImplementation(async (id) => ok(snapshot(id))),
    conflict: vi.fn(), applyConflict: vi.fn(), planIntegration: vi.fn(), planBranch: vi.fn(), worktrees: vi.fn(), pickWorktreeParent: vi.fn(), openWorktree: vi.fn(), planWorktree: vi.fn(),
    remotes: vi.fn(), planRemote: vi.fn(), tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(), stashes: vi.fn(), planStash: vi.fn(), discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(), resetPoints: vi.fn(), planReset: vi.fn(), reflog: vi.fn(), planContact: vi.fn(), inspectContact: vi.fn(), acknowledgePush: vi.fn(), cancelContact: vi.fn(), startPlan: vi.fn(), saveResolution: vi.fn(), commit: vi.fn(), commitRequirements: vi.fn(), waitForChange: vi.fn<GitOperations["waitForChange"]>().mockImplementation(() => new Promise(() => {})),
    graph: vi.fn<GitOperations["graph"]>().mockImplementation(async (id, version) => page(["first"], null, id, version)),
    close: vi.fn(), search: vi.fn(), tree: vi.fn(), changes: vi.fn(), file: vi.fn(), fileTrace: vi.fn(), planCommit: vi.fn(), publishCommit: vi.fn(), cancelCommit: vi.fn(),
    range: vi.fn(), exportPatch: vi.fn(), compareCommit: vi.fn(), review: vi.fn(), reviewAccess: vi.fn(), compareLocal: vi.fn(), changeIndex: vi.fn(),
  } satisfies GitOperations;
  const session = createSession(git, panel);
  const history = createHistory(git, session, pages);
  return { git, session, history };
}

async function until<T>(
  store: { getSnapshot(): T; subscribe(listener: () => void): () => void }, ready: (state: T) => boolean,
) {
  if (ready(store.getSnapshot())) return;
  await new Promise<void>((resolve) => {
    const off = store.subscribe(() => {
      if (!ready(store.getSnapshot())) return;
      off();
      resolve();
    });
  });
}

function loaded(history: History) {
  const { rows } = history.getSnapshot();
  return Array.from({ length: rows.length }, (_, i) => rows.at(i));
}

it("keeps the walk, cursor and selection through WIP, draft edits and moves between windows", async () => {
  const { git, session, history } = fixture();
  git.graph.mockResolvedValueOnce(page(["first"], "cursor")).mockResolvedValueOnce(page(["second"]));
  await until(history, (s) => s.more);
  history.select(row("first"));
  const initial = history.getSnapshot();
  session.setDraft("draft");
  session.update({ ...panel, place: "window", interactive: false });
  git.snapshot.mockResolvedValueOnce(ok(snapshot("root", "g1", "w2")));
  session.refresh();
  await until(session, (s) => s.snapshot?.version === "w2");
  session.update(panel);
  expect(history.getSnapshot()).toBe(initial);
  history.more();
  history.more();
  await until(history, (s) => !s.loading);
  history.more();
  expect(initial.rows.length).toBe(1);
  expect(initial.rows.at(1)).toBeUndefined();
  expect(initial.rows.at(0)).toBe(history.getSnapshot().rows.at(0));
  expect(loaded(history)).toEqual([row("first"), row("second")]);
  expect(history.getSnapshot()).toMatchObject({ loading: false, more: false, selected: row("first") });
  expect(git.graph.mock.calls).toEqual([["root", "g1"], ["root", "g1", "cursor"]]);
});

it("keeps the last four first pages across panels without sharing selections or rows between them", async () => {
  const pages: FirstPages = new Map();
  const panels = [];
  for (let i = 0; i < 5; i++) {
    const instance = fixture(pages);
    panels.push(instance);
    const { git, session, history } = instance;
    git.graph.mockResolvedValueOnce(page([String(i)], "cursor"));
    await until(history, s => s.more);
    history.select(row(String(i)));
    session.update({ place: "hidden" });
    expect(loaded(history)).toEqual([]);
  }
  expect(pages.size).toBe(4);
  for (const { git, session } of panels) {
    git.graph.mockReturnValueOnce(new Promise(() => {}));
    session.update(panel);
  }
  for (const { history } of panels) await until(history, s => s.loading);
  expect(panels.map(({ history }) => loaded(history))).toEqual([[], [row("1")], [row("2")], [row("3")], [row("4")]]);
  expect(panels.map(({ history }) => history.getSnapshot().selected?.oid)).toEqual([undefined, "1", "2", "3", "4"]);
  for (const { history, session } of panels) {
    history.dispose();
    session.dispose();
  }
  expect(pages.size).toBe(0);
});

it("replaces a cached page only in the owning view and drops it on an oversized refresh", async () => {
  const left: FirstPages = new Map();
  const right: FirstPages = new Map();
  const a = fixture(left);
  const b = fixture(right);
  await until(a.history, s => !!s.rows.length);
  await until(b.history, s => !!s.rows.length);
  a.session.update({ place: "hidden" });
  b.session.update({ place: "hidden" });
  a.git.graph.mockResolvedValueOnce(page(["x".repeat(65_536)]));
  a.session.update(panel);
  await until(a.history, s => s.loading);
  await until(a.history, s => !s.loading);
  expect(left.size).toBe(0);
  expect(right.size).toBe(1);
});

it.each([
  { count: 128, extra: 0, cached: true },
  { count: 128, extra: 1, cached: false },
  { count: 129, extra: 0, cached: false },
])("bounds a whole page of $count commits at 65536 + $extra UTF-16 units", async ({ count, extra, cached }) => {
  const pages: FirstPages = new Map();
  const { git, session, history } = fixture(pages);
  const rows = Array.from({ length: count }, (_, i) => ({ ...row(String(i)), parents: ["left", "right"] }));
  const used = (targetOf(panel)?.length ?? 0) + "g1".length + rows.reduce((sum, item) =>
    sum + item.oid.length + item.author.length + item.subject.length + item.parents.join("").length, 0);
  rows[0].subject += "x".repeat(65_536 + extra - used);
  git.graph.mockResolvedValueOnce(ok({ scope: "root", version: "g1", rows, next: null }));
  await until(history, s => !!s.rows.length);
  expect(history.getSnapshot().rows.length).toBe(count);
  session.update({ place: "hidden" });
  expect(pages.size).toBe(cached ? 1 : 0);
  session.update(panel);
  await until(history, s => s.loading);
  expect(history.getSnapshot().rows.length).toBe(cached ? count : 0);
});

it("drops the preview and selection if the checkout at the same path was replaced", async () => {
  const { git, session, history } = fixture();
  await until(history, s => !!s.rows.length);
  history.select(row("first"));
  session.update({ place: "hidden" });
  git.discover.mockResolvedValueOnce(ok({ scope: "new", checkoutId: "b".repeat(64), head, linked: false, extent: "checkout" as const }));
  const previews: string[] = [];
  history.subscribe(() => {
    if (history.getSnapshot().preview) previews.push("cached");
  });
  session.update(panel);
  await until(history, s => !!s.rows.length && !s.loading);
  expect(previews).toEqual([]);
  expect(history.getSnapshot().selected).toBeNull();
  history.dispose();
  session.dispose();
});

it("previews only the first page after a matching snapshot and resumes from the new walk", async () => {
  const { git, session, history } = fixture();
  git.graph.mockResolvedValueOnce(page(["first"], "old")).mockResolvedValueOnce(page(["second"], "unused"));
  await until(history, s => s.more);
  history.more();
  await until(history, s => !s.loading);
  history.scrolled(0);
  history.select(row("first"));
  session.update({ place: "hidden" });
  expect(git.close).toHaveBeenCalledWith("root");
  expect(loaded(history)).toEqual([]);

  git.discover.mockResolvedValueOnce(ok({ scope: "new", head, linked: false, extent: "checkout" }));
  let snapshotReady!: (result: GitResult<GitSnapshot>) => void;
  git.snapshot.mockReturnValueOnce(new Promise(resolve => { snapshotReady = resolve; }));
  let graphReady!: (result: GitResult<GitGraphPage>) => void;
  git.graph.mockReturnValueOnce(new Promise(resolve => { graphReady = resolve; }));
  session.update(panel);
  await until(session, s => !!s.scope);
  expect(loaded(history)).toEqual([]);
  snapshotReady(ok(snapshot("new", "g1", "w2")));
  await until(history, s => s.loading);
  expect(loaded(history)).toEqual([row("first")]);
  expect(history.getSnapshot()).toMatchObject({ more: false, selected: row("first") });
  history.more();
  session.setDraft("draft");
  expect(git.graph.mock.calls).toEqual([["root", "g1"], ["root", "g1", "old"], ["new", "g1"]]);

  const fresh = page(["first"], "fresh", "new");
  graphReady(fresh);
  await until(history, s => s.more);
  expect(history.getSnapshot().selected).toBe(fresh.value.rows[0]);
  git.graph.mockResolvedValueOnce(page(["different"], null, "new"));
  history.more();
  await until(history, s => !s.loading);
  expect(git.graph).toHaveBeenLastCalledWith("new", "g1", "fresh");
  expect(loaded(history)).toEqual([row("first"), row("different")]);
});

it.each(["target", "version", "revoked"] as const)("discards the first page on %s before reopening", async cause => {
  const { git, session, history } = fixture();
  await until(history, s => !!s.rows.length);
  session.update({ place: "hidden" });
  if (cause === "version") git.snapshot.mockResolvedValueOnce(ok(snapshot("root", "g2")));
  if (cause === "revoked") git.snapshot.mockResolvedValueOnce({ ok: false, error: "revoked" });
  session.update(cause === "target" ? { ...panel, workspace: { ...panel.workspace, instance: "two" } } : panel);
  if (cause === "revoked") {
    await until(session, s => s.failure === "revoked");
    expect(loaded(history)).toEqual([]);
    session.refresh();
  }
  await until(history, s => s.loading);
  expect(loaded(history)).toEqual([]);
});

it.each(["search", "preview"] as const)("keeps an explicit %s selection through graph failure and retry", async source => {
  const { git, session, history } = fixture();
  await until(history, s => !!s.rows.length);
  session.update({ place: "hidden" });
  git.graph.mockResolvedValueOnce({ ok: false, error: "unavailable" }).mockResolvedValueOnce(page(["other"]));
  session.update(panel);
  await until(history, s => s.loading);
  const selected = source === "search" ? row("match") : history.getSnapshot().rows.at(0);
  if (!selected) throw new Error("Missing first page");
  history.select(selected);
  await until(history, s => !!s.failure);
  expect(loaded(history)).toEqual([]);
  expect(history.getSnapshot().selected).toBe(selected);
  history.retry();
  expect(history.getSnapshot().selected).toBe(selected);
  await until(history, s => !s.loading);
  expect(history.getSnapshot().selected).toBe(selected);
  git.snapshot.mockResolvedValueOnce(ok(snapshot("root", "g2")));
  session.refresh();
  await until(history, s => s.loading);
  expect(history.getSnapshot().selected).toBeNull();
});

it("keeps a search selection during automatic and manual recovery of a stale preview", async () => {
  const { git, session, history } = fixture();
  await until(history, s => !!s.rows.length);
  session.update({ place: "hidden" });
  git.graph.mockResolvedValueOnce(stale).mockResolvedValueOnce(stale);
  session.update(panel);
  await until(history, s => s.loading);
  const hit = row("match");
  history.select(hit);
  const changes: (GitGraphRow | null)[] = [];
  history.subscribe(() => changes.push(history.getSnapshot().selected));
  await until(history, s => s.failure === "stale");
  history.retry();
  await until(history, s => !!s.rows.length && !s.loading);
  expect(changes.every(selected => selected === hit)).toBe(true);
});

it("clears a failed preview and ignores late replies after disposal", async () => {
  const { git, session, history } = fixture();
  await until(history, s => !!s.rows.length);
  history.select(row("first"));
  session.update({ place: "hidden" });
  git.graph.mockResolvedValueOnce({ ok: false, error: "unavailable" });
  session.update(panel);
  await until(history, s => !!s.failure);
  expect(history.getSnapshot()).toMatchObject({ selected: null, rows: { length: 0 } });
  session.update({ place: "hidden" });
  session.update(panel);
  await until(history, s => s.loading);
  expect(loaded(history)).toEqual([]);
  history.dispose();
  git.snapshot.mockResolvedValueOnce(ok(snapshot("root", "g2")));
  session.refresh();
  await until(session, s => s.snapshot?.repository?.graphVersion === "g2");
  expect(loaded(history)).toEqual([]);
});

it("drops a late page on team switch and restores the original selection only on its own page", async () => {
  const { git, session, history } = fixture();
  let resolve!: (value: GitResult<GitGraphPage>) => void;
  git.graph.mockResolvedValueOnce(page(["first"], "cursor"))
    .mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  await until(history, (s) => s.more);
  history.select(row("first"));
  history.more();
  session.select("review");
  expect(loaded(history)).toEqual([row("first")]);
  expect(history.getSnapshot()).toMatchObject({ selected: null, more: false, loading: false });
  history.more();
  history.select(row("first"));
  expect(git.graph).toHaveBeenCalledTimes(2);
  expect(history.getSnapshot().selected).toBeNull();
  resolve(page(["wrong"]));
  await until(session, s => s.snapshot?.scope === "review");
  await until(history, s => !s.loading && !!s.rows.length);
  expect(loaded(history)).toEqual([row("first")]);
  expect(history.getSnapshot().selected).toBeNull();
  session.update({ place: "hidden" });
  expect(history.getSnapshot()).toMatchObject({ rows: { length: 0 }, selected: null, loading: false, more: false });
  git.graph.mockResolvedValueOnce(page(["new"], "older")).mockResolvedValueOnce(page(["first"]));
  session.update(panel);
  session.select();
  await until(history, (s) => s.more);
  expect(history.getSnapshot().selected).toBeNull();
  history.more();
  await until(history, (s) => !s.loading);
  expect(history.getSnapshot().selected).toEqual(row("first"));
});

it("keeps the previous graph inert until the newest version restores the reading anchor and selection", async () => {
  const { git, session, history } = fixture();
  git.graph.mockResolvedValueOnce(page(["first", "anchor", "chosen"], "old"));
  await until(history, s => s.more);
  const previous = history.getSnapshot().rows;
  history.scrolled(commitHeight + 7);
  history.select(row("chosen"));
  let late!: (value: GitResult<GitGraphPage>) => void;
  let fresh!: (value: GitResult<GitGraphPage>) => void;
  git.graph.mockReturnValueOnce(new Promise(resolve => { late = resolve; }))
    .mockReturnValueOnce(new Promise(resolve => { fresh = resolve; }));
  const lengths: number[] = [];
  const off = history.subscribe(() => lengths.push(history.getSnapshot().rows.length));
  for (const version of ["g2", "g3"]) {
    git.snapshot.mockResolvedValueOnce(ok(snapshot("root", version)));
    session.refresh();
    await until(session, s => s.snapshot?.repository?.graphVersion === version);
    expect(history.getSnapshot()).toMatchObject({ rowsVersion: "g1", selected: null, selectedOid: "chosen", replacing: true });
    expect(history.getSnapshot().rows).toBe(previous);
    history.more();
    history.scrolled(0);
    history.select(previous.at(0) ?? null);
    expect(history.getSnapshot().selected).toBeNull();
  }
  git.graph.mockResolvedValueOnce(page(["anchor", "chosen"], null, "root", "g3"));
  fresh(page(["new", "first"], "fresh", "root", "g3"));
  await until(history, s => !s.loading);
  late({ ok: false, error: "revoked" });
  await Promise.all(git.graph.mock.results.map(result => result.value));
  off();
  expect(lengths).not.toContain(0);
  expect(history.getSnapshot()).toMatchObject({ rowsVersion: "g3", selected: row("chosen") });
  expect(history.place()).toBe(2 * commitHeight + 7);
  expect(git.graph.mock.calls).toEqual([["root", "g1"], ["root", "g2"], ["root", "g3"], ["root", "g3", "fresh"]]);
  history.scrolled(0);
  git.snapshot.mockResolvedValueOnce(ok(snapshot("root", "g4")));
  git.graph.mockResolvedValueOnce(page(["latest"], null, "root", "g4"));
  session.refresh();
  await until(history, s => s.rowsVersion === "g4");
  expect(history.place() ?? 0).toBe(0);
  expect(history.getSnapshot().selected).toBeNull();
  git.snapshot.mockResolvedValueOnce(ok(snapshot("root", "g5")));
  git.graph.mockResolvedValueOnce({ ok: false, error: "unavailable" });
  session.refresh();
  await until(history, s => !!s.failure);
  expect(history.getSnapshot().replacing).toBeFalsy();
  expect(loaded(history)).toEqual([]);
  history.dispose();
  session.dispose();
});

it("selects search hits outside the loaded graph and clears them without changing pagination", async () => {
  const { git, history } = fixture();
  git.graph.mockResolvedValueOnce(page([], "continue")).mockResolvedValueOnce(page(["recent"]));
  await until(history, (s) => s.more);
  history.more();
  history.select(row("older"));
  await until(history, (s) => !s.loading);
  expect(loaded(history)).toEqual([row("recent")]);
  expect(history.getSnapshot().selected).toEqual(row("older"));
  history.select(null);
  expect(history.getSnapshot().selected).toBeNull();
});

it("refreshes an expired walk at the latest graph version and bounds automatic recovery", async () => {
  const { git, session, history } = fixture();
  git.graph.mockResolvedValueOnce(page(["first"], "expired")).mockResolvedValueOnce(stale)
    .mockResolvedValueOnce(page(["latest"], "again", "root", "g2")).mockResolvedValueOnce(stale);
  await until(history, (s) => s.more);
  git.snapshot.mockResolvedValue(ok(snapshot("root", "g2")));
  history.more();
  await until(history, (s) => !s.loading);
  expect(loaded(history)).toEqual([row("latest")]);
  history.more();
  await until(history, (s) => !s.loading);
  expect(history.getSnapshot().failure).toBe("stale");
  expect(git.graph.mock.calls).toEqual([
    ["root", "g1"], ["root", "g1", "expired"], ["root", "g2"], ["root", "g2", "again"],
  ]);
  history.retry();
  await until(history, (s) => !s.loading && !s.failure);
  expect(session.getSnapshot().snapshot?.repository?.graphVersion).toBe("g2");
  expect(loaded(history)).toEqual([row("first")]);
});

it("restarts a failed graph independently and detaches without closing the session", async () => {
  const { git, session, history } = fixture();
  git.graph.mockResolvedValueOnce(page(["old"], "expired")).mockResolvedValueOnce({ ok: false, error: "unavailable" });
  await until(history, (s) => s.more);
  history.more();
  await until(history, (s) => !!s.failure);
  history.more();
  expect(history.getSnapshot().failure).toBe("unavailable");
  history.retry();
  await until(history, (s) => !s.loading);
  expect(loaded(history)).toEqual([row("first")]);
  expect(git.snapshot).toHaveBeenCalledOnce();
  history.dispose();
  git.snapshot.mockResolvedValueOnce(ok(snapshot("root", "g2")));
  session.refresh();
  await until(session, (s) => s.snapshot?.repository?.graphVersion === "g2");
  expect(git.graph).toHaveBeenCalledTimes(3);
  expect(git.close).not.toHaveBeenCalled();
});

it.each(["changed", "revoked"] as const)("retires a %s checkout even after its watcher was lost", async (error) => {
  const { git, session, history } = fixture();
  git.waitForChange.mockResolvedValueOnce(ok("lost" as const));
  git.graph.mockResolvedValueOnce(page(["old"], "next")).mockResolvedValueOnce({ ok: false, error });
  await until(history, (s) => s.more);
  await until(session, (s) => s.watchLost);
  history.select(row("old"));
  history.more();
  await until(history, (s) => !s.loading);
  expect(git.close).toHaveBeenCalledWith("root");
  expect(history.getSnapshot().selected).toBeNull();
  if (error === "changed") {
    await until(history, (s) => !!s.rows.length);
    expect(loaded(history)).toEqual([row("first")]);
    expect(git.discover).toHaveBeenCalledTimes(2);
  } else {
    expect(session.getSnapshot().failure).toBe("revoked");
    expect(loaded(history)).toEqual([]);
    expect(git.discover).toHaveBeenCalledOnce();
  }
});

it("keeps the reading anchor across repeated changes and a new HEAD only in the same checkout", async () => {
  const checkoutId = "a".repeat(64);
  const { git, session, history } = fixture(new Map(), checkoutId);
  const commits = Array.from({ length: 256 }, (_, i) => String(i));
  const changed = { ok: false, error: "changed" } as const;
  const fresh = { scope: "new", checkoutId, head, linked: false, extent: "checkout" } as const;
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "performance"] });
  try {
    git.graph.mockResolvedValueOnce(page(commits.slice(0, 128), "second"))
      .mockResolvedValueOnce(page(commits.slice(128), "old"));
    await until(history, s => s.more);
    history.more();
    await until(history, s => s.rows.length === 256);
    history.scrolled(154 * commitHeight + 7);
    const previous = history.getSnapshot().rows;
    history.select(previous.at(158) ?? null);
    git.discover.mockResolvedValue(ok(fresh));
    git.snapshot.mockResolvedValueOnce(changed).mockResolvedValueOnce(changed).mockResolvedValueOnce(changed)
      .mockResolvedValueOnce(ok({ ...snapshot("new", "g2"), head: { kind: "branch", branch: "main", oid: "tip" } }));
    let finish!: () => void;
    git.graph.mockImplementationOnce(() => new Promise(resolve => {
      finish = () => resolve(page(["tip", ...commits.slice(0, 127)], "fresh", "new", "g2"));
    })).mockResolvedValueOnce(page(commits.slice(127, 255), "last", "new", "g2"))
      .mockResolvedValueOnce(page(commits.slice(255), null, "new", "g2"));
    session.refresh();
    await vi.advanceTimersByTimeAsync(0);
    expect(history.getSnapshot().rows).toBe(previous);
    expect(session.getSnapshot().scope).toBeUndefined();
    await vi.advanceTimersByTimeAsync(750);
    expect(session.getSnapshot().snapshot?.scope).toBe("new");
    expect(history.getSnapshot().rows.length).toBe(256);
    expect(history.getSnapshot().replacing).toBe(true);
    history.select(previous.at(0) ?? null);
    history.more();
    expect(history.getSnapshot().selected).toBeNull();
    finish();
    await until(history, s => !s.loading);
    expect(history.getSnapshot().rows.at(0)?.oid).toBe("tip");
    expect(history.getSnapshot().selected?.oid).toBe("158");
    expect(history.place()).toBe(155 * commitHeight + 7);
    expect(git.graph.mock.calls.slice(2)).toEqual([["new", "g2"], ["new", "g2", "fresh"], ["new", "g2", "last"]]);

    // Let this retry series settle before simulating an independent change.
    await vi.advanceTimersByTimeAsync(1_000);
    git.discover.mockResolvedValueOnce(ok({ ...fresh, checkoutId: "b".repeat(64) }));
    git.snapshot.mockResolvedValueOnce(changed).mockResolvedValueOnce(ok(snapshot("new", "g2")));
    git.graph.mockReturnValueOnce(new Promise(() => {}));
    session.refresh();
    await vi.advanceTimersByTimeAsync(0);
    expect(history.getSnapshot().rows.length).toBe(0);
    expect(history.place()).toBeUndefined();
    expect(history.getSnapshot().selected).toBeNull();
  } finally {
    history.dispose();
    session.dispose();
    vi.useRealTimers();
  }
});
