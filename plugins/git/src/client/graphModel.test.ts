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
    scope: "repo", version: "status", head, changes: [],
    repository: { graphVersion, refs: [], upstream: null, ahead: null, behind: null, operation: { kind: "none" } },
  });
  const git = {
    discover: vi.fn<GitOperations["discover"]>().mockResolvedValue(ok({ head, scope: "repo", linked: false, extent: "checkout" })),
    snapshot: vi.fn<GitOperations["snapshot"]>().mockResolvedValueOnce(ok(snapshot("a"))).mockResolvedValue(ok(snapshot("b"))),
    waitForChange: vi.fn<GitOperations["waitForChange"]>().mockResolvedValue(ok("lost")),
    graph: vi.fn<GitOperations["graph"]>().mockImplementation(async (scope, version) =>
      ok({ scope, version, rows: [{ ...hit, oid: head.oid }], next: null })),
    search: vi.fn<GitOperations["search"]>().mockImplementation(async (scope, version) =>
      ok({ scope, version, rows: [hit], next: "next" })),
    close: vi.fn(), tree: vi.fn(), changes: vi.fn(), file: vi.fn(), compareCommit: vi.fn(), compareLocal: vi.fn(),
  } satisfies GitOperations;
  if (!lost) git.waitForChange.mockImplementation(() => new Promise(() => {}));
  const session = createSession(git, panel);
  const graph = createGraphModel(git, session, new Map());
  await vi.waitFor(() => expect(graph.history.getSnapshot().rows.length).toBe(1));
  expect(session.getSnapshot().watchLost).toBe(lost);
  return { git, session, graph, snapshot };
}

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
