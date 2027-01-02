// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import type { GitGraphPage, GitGraphRow, GitGraphWindowPage, GitOperations, GitResult, GitSnapshot, VisibleView } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { Graph } from "./Graph";
import { createGraphModel } from "./graphModel";
import { commitHeight, createGraphWalk } from "./graphWalk";
import type { FirstPages } from "./history";
import { createSession } from "./session";

const panel: VisibleView = {
  place: "panel", interactive: true, selectedPaneId: null,
  workspace: { id: "ws", instance: "one", name: "Example", cwd: "/repo", panes: [], teams: [] },
};
const oid = (index: number) => index.toString(16).padStart(40, "0");
const head = { kind: "detached", oid: oid(0) } as const;
const snapshot: GitSnapshot = {
  scope: "repo", version: "status", head, changes: [], submodulesUnchecked: false,
  repository: { graphVersion: "g", refs: [], upstream: null, ahead: null, behind: null, resolved: [], operation: { kind: "none" } },
};
const ok = <T,>(value: T) => ({ ok: true, value } as const);
const total = 4096;

function row(index: number, extent = total): GitGraphRow {
  const parents = index === extent - 1 ? [] : [oid(index + 1)];
  if (index === 127) parents.push(oid(132));
  return { oid: oid(index), parents, subject: "commit " + index, author: "A", timestamp: index,
    subjectTruncated: false, authorTruncated: false };
}

function page(next?: string, extent = total): GitGraphPage {
  const from = Number(next ?? 0);
  return { scope: "repo", version: "g", rows: Array.from({ length: 128 }, (_, i) => row(from + i, extent)),
    next: from + 128 >= extent ? null : String(from + 128) };
}

async function fixture(checkoutId?: string, archiveExtent?: number) {
  const saved = new Map<number, GitGraphWindowPage>();
  const graphWindow = vi.fn<NonNullable<GitOperations["graphWindow"]>>()
    .mockImplementation(async (_, __, source, index) => ok(source === "history" ? saved.get(index - index % 128) ?? null : null));
  const git = {
    branchSummary: vi.fn<GitOperations["branchSummary"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    syncOptions: vi.fn<GitOperations["syncOptions"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    startSync: vi.fn<GitOperations["startSync"]>().mockResolvedValue({ ok: false, error: "stale" }),
    cancelSync: vi.fn<GitOperations["cancelSync"]>().mockResolvedValue(undefined),
    discover: vi.fn<GitOperations["discover"]>().mockResolvedValue(ok({ head, scope: "repo", checkoutId, linked: false, extent: "checkout" })),
    snapshot: vi.fn<GitOperations["snapshot"]>().mockResolvedValue(ok(snapshot)),
    waitForChange: vi.fn<GitOperations["waitForChange"]>().mockImplementation(() => new Promise(() => {})),
    ...(archiveExtent ? { graphWindow } : {}),
    graph: vi.fn<GitOperations["graph"]>().mockImplementation(async (_, __, next, record) => {
      const current = page(next, archiveExtent);
      if (record) saved.set(record.start, { ...current, start: record.start, lanes: record.lanes });
      return ok(current);
    }),
    search: vi.fn<GitOperations["search"]>().mockImplementation(async (_, __, query, next) =>
      ok(query.kind === "clear" ? { scope: "repo", version: "g", rows: [], next: null } : page(next))),
    conflict: vi.fn(), applyConflict: vi.fn(), planIntegration: vi.fn(), planBranch: vi.fn(), worktrees: vi.fn(), pickWorktreeParent: vi.fn(), openWorktree: vi.fn(), planWorktree: vi.fn(),
    remotes: vi.fn(), planRemote: vi.fn(), tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(), stashes: vi.fn(), planStash: vi.fn(), discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(), resetPoints: vi.fn(), planReset: vi.fn(), reflog: vi.fn(), planContact: vi.fn(), inspectContact: vi.fn(), acknowledgePush: vi.fn(), cancelContact: vi.fn(), startPlan: vi.fn(),
    saveResolution: vi.fn(), commit: vi.fn(), commitRequirements: vi.fn(), close: vi.fn(), tree: vi.fn(),
    changes: vi.fn(), file: vi.fn(), fileTrace: vi.fn(), planCommit: vi.fn(), publishCommit: vi.fn(), cancelCommit: vi.fn(),
    range: vi.fn(), exportPatch: vi.fn(), compareCommit: vi.fn(), review: vi.fn(), reviewAccess: vi.fn(), compareLocal: vi.fn(), changeIndex: vi.fn(),
  } satisfies GitOperations;
  const session = createSession(git, panel);
  const pages: FirstPages = new Map();
  const graph = createGraphModel(git, session, pages);
  const { history } = graph;
  function ready() {
    return new Promise<void>(resolve => {
      function check() {
        const state = history.getSnapshot();
        if (!state.rows.length || state.loading || graph.getSnapshot()?.loading) return;
        off();
        offSearch();
        resolve();
      }
      const off = history.subscribe(check);
      const offSearch = graph.subscribe(check);
      check();
    });
  }
  await ready();
  return { graph, history, session, pages, git, graphWindow, ready };
}

it.each(["new version", "same version", "replaced", "revoked"])("keeps the scroll frame on rediscovery of history (%s)", async mode => {
  const { graph, history, git, session } = await fixture("checkout");
  installResizeObserver();
  const unpin = pinListViewport("kdg-commits", 204, 640, commitHeight);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const onMenu = vi.fn();
  const render = (current: GitSnapshot) =>
    root.render(<Graph key={current.scope} graph={graph} snapshot={current} onMenu={onMenu} onTip={graph.openTip} />);
  const list = () => host.querySelector<HTMLElement>(".kdg-commits");
  const top = 154 * commitHeight + 7;
  const changed = { ok: false, error: "changed" } as const;
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "performance"] });
  try {
    await act(async () => {
      history.more();
      render(snapshot);
    });
    const previous = present(list(), "old list");
    const selected = present(history.getSnapshot().rows.at(158), "selected commit");
    await act(async () => {
      previous.scrollTop = top;
      previous.dispatchEvent(new Event("scroll"));
      history.select(selected);
    });
    expect(history.place()).toBe(top);
    expect(previous.scrollTop).toBe(top);

    const sameVersion = mode === "same version";
    const version = sameVersion ? "g" : "g2";
    const current = { ...snapshot, scope: "new", head: sameVersion ? head : { ...head, oid: oid(9000) },
      repository: { ...present(snapshot.repository, "repository"), graphVersion: version } };
    const rows = Array.from({ length: 256 }, (_, i) => row(i));
    if (!sameVersion) rows.unshift({ ...row(9000), parents: [head.oid] });
    const updated = (start = 0): GitGraphPage => ({ scope: current.scope, version,
      rows: rows.slice(start, start + 128), next: start + 128 < rows.length ? String(start + 128) : null });
    let finish!: (value: GitResult<GitGraphPage>) => void;
    git.graph.mockImplementation(async (_scope, _version, next) => next ? ok(updated(Number(next)))
      : new Promise(resolve => { finish = resolve; }));
    git.snapshot.mockResolvedValueOnce(changed).mockResolvedValueOnce(changed).mockResolvedValueOnce(changed)
      .mockResolvedValue(ok(current));
    git.discover.mockResolvedValue(ok({ scope: current.scope,
      checkoutId: mode === "replaced" ? "other" : "checkout", head: current.head, linked: false, extent: "checkout" }));
    await act(async () => {
      session.refresh();
      await vi.advanceTimersByTimeAsync(750);
      render(current);
    });
    if (mode === "replaced") {
      expect(list()).toBeNull();
    } else {
      expect(present(list(), "intermediate list").scrollTop).toBe(top);
      const stale = present(list()?.querySelector<HTMLButtonElement>(".kdg-commit"), "held row");
      expect(stale.disabled).toBe(true);
      stale.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
      expect(onMenu).not.toHaveBeenCalled();
    }

    await act(async () => {
      finish(mode === "revoked" ? { ok: false, error: "revoked" } : ok(updated()));
    });
    if (mode === "revoked") {
      expect(list()).toBeNull();
      expect(history.place()).toBeUndefined();
    } else {
      expect(present(list(), "confirmed list").scrollTop).toBe(mode === "replaced" ? 0 : top + (sameVersion ? 0 : commitHeight));
      expect(history.getSnapshot().selected?.oid).toBe(mode === "replaced" ? undefined : selected.oid);
    }
  } finally {
    act(() => root.unmount());
    vi.useRealTimers();
    graph.dispose();
    session.dispose();
    host.remove();
    unpin();
  }
});

it("keeps IME edits private, submits once on Enter and cancels pending input on Escape", async () => {
  const { graph, git, session } = await fixture();
  installResizeObserver();
  const restore = pinListViewport("kdg-commits", 204, 640, commitHeight);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    await act(async () => root.render(<Graph graph={graph} snapshot={snapshot} onMenu={vi.fn()} onTip={graph.openTip} />));
    const field = present(host.querySelector("input"), "history search");
    const set = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
    function type(text: string, isComposing = false) {
      act(() => {
        set.call(field, text);
        field.dispatchEvent(new InputEvent("input", { bubbles: true, isComposing }));
      });
    }
    function press(key: string, isComposing = false) {
      act(() => { field.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, isComposing })); });
    }
    type("k");
    type("ka", true);
    press("Enter", true);
    act(() => { vi.advanceTimersByTime(250); });
    expect(git.search).not.toHaveBeenCalled();
    type("か");
    press("Enter");
    expect(git.search).toHaveBeenCalledWith("repo", "g", { kind: "text", text: "か" }, undefined);
    await act(async () => { await vi.advanceTimersByTimeAsync(250); });
    press("Enter");
    expect(git.search).toHaveBeenCalledTimes(1);
    type("next");
    press("Escape");
    await act(async () => { await vi.advanceTimersByTimeAsync(250); });
    expect(field.value).toBe("");
    expect(graph.getSnapshot()).toBeNull();
    expect(git.search.mock.calls.map(call => call[2].kind)).toEqual(["text", "clear"]);
  } finally {
    act(() => root.unmount());
    vi.useRealTimers();
    host.remove();
    restore();
    graph.dispose();
    session.dispose();
  }
});

it("restores absolute scroll, selection and a merge crossing an evicted page in the mounted graph", async () => {
  const deep = 8192;
  const extent = deep + 128;
  const { graph, history, session, git, graphWindow, ready } = await fixture(undefined, extent);
  history.more();
  await ready();
  const selected = present(history.getSnapshot().rows.at(129), "selected");
  const line = graph.line(selected);
  expect(line?.incoming).toEqual([3]);
  history.select(selected);
  while (history.getSnapshot().more) {
    history.more();
    await ready();
  }
  const rows = history.getSnapshot().rows;
  expect(rows.length).toBe(extent);
  expect(rows.first).toBe(extent - 2048);
  expect(rows.at(129)).toBeUndefined();
  expect(graph.line(selected)).toBeUndefined();
  const top = 127 * commitHeight + 7;
  graph.remember(false, deep * commitHeight);
  installResizeObserver();
  const restore = pinListViewport("kdg-commits", 204, 640, commitHeight);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Graph graph={graph} snapshot={snapshot} onMenu={vi.fn()} onTip={graph.openTip} />));
    const list = present(host.querySelector<HTMLElement>(".kdg-commits"), "list");
    const scroll = (offset: number) => act(async () => {
      list.scrollTop = offset;
      list.dispatchEvent(new Event("scroll"));
      await ready();
    });
    expect(list.scrollTop).toBe(deep * commitHeight);
    const reads = git.graph.mock.calls.length;
    await scroll(top);
    expect(list.scrollTop).toBe(top);
    expect(list.scrollHeight).toBe(extent * commitHeight);
    expect(list.querySelector('[aria-pressed="true"] .kdg-subject')?.textContent).toBe("commit 129");
    const back = history.getSnapshot().rows;
    expect(graph.line(present(back.at(129), "restored"))).toEqual(line);
    expect(back.at(127)?.parents).toEqual([oid(128), oid(132)]);
    expect(Array.from({ length: 6 }, (_, i) => back.at(127 + i)?.oid))
      .toEqual(Array.from({ length: 6 }, (_, i) => oid(127 + i)));
    expect(history.getSnapshot().selected?.oid).toBe(oid(129));
    expect(back.end).toBe(256);
    graphWindow.mockClear();
    await scroll(253 * commitHeight);
    expect(list.scrollTop).toBe(253 * commitHeight);
    expect(Array.from({ length: 6 }, (_, i) =>
      list.querySelector(`[data-index="${253 + i}"] .kdg-subject`)?.textContent,
    )).toEqual(Array.from({ length: 6 }, (_, i) => `commit ${253 + i}`));
    expect(history.getSnapshot().selected?.oid).toBe(oid(129));
    expect(graphWindow.mock.calls.map(call => call[3])).toEqual([256]);
    await scroll(deep * commitHeight);
    expect(list.querySelector(`[data-index="${deep}"] .kdg-subject`)?.textContent).toBe(`commit ${deep}`);
    const boundary = history.getSnapshot().rows.first;
    graphWindow.mockClear();
    for (let i = 0; i < 5; i++) {
      const index = boundary - 81;
      await scroll(index * commitHeight);
      expect(history.getSnapshot().rows.at(index)?.oid).toBe(oid(index));
      await scroll(deep * commitHeight);
      expect(history.getSnapshot().rows.at(deep)?.oid).toBe(oid(deep));
    }
    expect(git.graph.mock.calls).toHaveLength(reads);
    expect(graphWindow.mock.calls.map(call => call[3])).toEqual(Array<number>(5).fill(boundary - 81));

    graphWindow.mockResolvedValueOnce(ok(null));
    await scroll(top);
    expect(list.scrollTop).toBe(top);
    expect(history.getSnapshot().rows.at(129)?.oid).toBe(selected.oid);
    expect(git.graph.mock.calls.slice(reads).filter(call => call[2] === undefined)).toHaveLength(1);
  } finally {
    act(() => root.unmount());
    host.remove();
    restore();
    graph.dispose();
    session.dispose();
  }
});

it("retargets a delayed search replay, ignores cancelled replies, and drops active pages on hide", async () => {
  const { graph, history, session, git, pages, ready } = await fixture();
  graph.find("commit");
  await ready();
  while (graph.getSnapshot()?.more) {
    graph.more();
    history.more();
    await ready();
  }
  const old = graph.getSnapshot()?.rows;
  expect(old?.length).toBe(total);
  expect(old?.at(1)).toBeUndefined();
  const graphReads = git.graph.mock.calls.length;
  let reply!: () => void;
  const pause = () => git.search.mockImplementationOnce(() => new Promise(resolve => {
    reply = () => resolve(ok(page()));
  }));
  pause();
  const before = git.search.mock.calls.length;
  graph.remember(true, commitHeight * 1500);
  graph.remember(true, commitHeight * 512 + 3);
  graph.remember(true, commitHeight * 128 + 7);
  expect(git.search.mock.calls.length).toBe(before + 1);
  expect(graph.getSnapshot()?.rows).toBe(old);
  reply();
  await ready();
  expect(graph.getSnapshot()?.rows.at(128)?.oid).toBe(oid(128));
  expect(graph.place(true)).toBe(commitHeight * 128 + 7);
  expect(git.search.mock.calls.length).toBe(before + 2);
  expect(git.graph.mock.calls.length).toBe(graphReads);
  graph.remember(true, commitHeight * 4000);
  await ready();
  pause();
  graph.remember(true, 0);
  graph.clear();
  expect(git.search).toHaveBeenLastCalledWith("repo", "g", { kind: "clear" });
  graph.find("A");
  reply();
  await ready();
  expect(graph.getSnapshot()?.mode).toBe("text");
  expect(graph.getSnapshot()?.rows.length).toBe(128);
  const kept = present(history.getSnapshot().rows.at(4000), "resident");
  session.update({ place: "hidden" });
  expect(git.close).toHaveBeenCalledWith("repo");
  expect(graph.line(kept)).toBeUndefined();
  expect(history.getSnapshot().rows.length).toBe(0);
  expect(graph.getSnapshot()).toBeNull();
  expect(pages.size).toBe(1);
  graph.dispose();
  session.dispose();
  expect(pages.size).toBe(0);
});

it("restores the requested row and pixel offset after expired graph and search cursors", async () => {
  const { graph, history, session, git, ready } = await fixture();
  graph.find("commit");
  await ready();
  while (history.getSnapshot().more) {
    history.more();
    graph.more();
    await ready();
  }
  history.select(present(history.getSnapshot().rows.at(4000), "selected"));
  for (const search of [false, true]) graph.remember(search, 1500 * commitHeight);
  await ready();
  const expired = { ok: false, error: "stale" } as const;
  const top = 4000 * commitHeight + 5;
  git.graph.mockResolvedValueOnce(expired);
  const reads = git.graph.mock.calls.length;
  graph.remember(false, top);
  await ready();
  expect(git.graph.mock.calls.length - reads).toBe(1 + total / 128);
  expect(graph.place(false)).toBe(top);
  expect(history.getSnapshot().rows.at(4000)?.oid).toBe(oid(4000));
  expect(history.getSnapshot().selected?.oid).toBe(oid(4000));
  git.search.mockResolvedValueOnce(expired);
  graph.remember(true, top);
  await ready();
  expect(graph.getSnapshot()?.failure).toBe("stale");
  graph.retry();
  await ready();
  expect(graph.place(true)).toBe(top);
  expect(graph.getSnapshot()?.rows.at(4000)?.oid).toBe(oid(4000));
  graph.find("A");
  await ready();
  expect(graph.place(true)).toBeUndefined();
  expect(graph.getSnapshot()?.rows.length).toBe(128);
  graph.dispose();
  session.dispose();
});

it("stops a second expiry during replay and permits an explicit retry", async () => {
  const { graph, history, session, git, ready } = await fixture();
  while (history.getSnapshot().more) {
    history.more();
    await ready();
  }
  const top = 1500 * commitHeight + 3;
  const expired = { ok: false, error: "stale" } as const;
  git.graph.mockResolvedValueOnce(expired).mockResolvedValueOnce(ok(page())).mockResolvedValueOnce(expired);
  const reads = git.graph.mock.calls.length;
  graph.remember(false, top);
  await vi.waitFor(() => expect(history.getSnapshot().failure).toBe("stale"));
  expect(git.graph.mock.calls.length - reads).toBe(3);
  history.retry();
  await ready();
  expect(graph.place(false)).toBe(top);
  expect(history.getSnapshot().rows.at(1500)?.oid).toBe(oid(1500));
  expect(history.getSnapshot().rows.end).toBe(13 * 128);
  graph.dispose();
  session.dispose();
});

it.each([33, 1500])("restores scroll at row %i in a new scope after hiding without retaining pages", async index => {
  const { graph, history, session, git, pages, ready } = await fixture();
  while (history.getSnapshot().rows.length < index + 256) {
    history.more();
    await ready();
  }
  history.select(present(history.getSnapshot().rows.at(index), "visible selection"));
  const top = index * commitHeight + 7;
  graph.remember(false, top);
  session.update({ place: "hidden" });
  expect(history.getSnapshot().rows.length).toBe(0);
  expect(history.getSnapshot().selected).toBeNull();
  expect(pages.size).toBe(0);
  const scope = "reopened";
  git.discover.mockResolvedValueOnce(ok({ head, scope, linked: false, extent: "checkout" as const }));
  git.snapshot.mockResolvedValueOnce(ok({ ...snapshot, scope }));
  git.graph.mockClear().mockImplementation(async (id, version, next) => ok({ ...page(next), scope: id, version }));
  session.update(panel);
  await ready();
  expect(git.graph.mock.calls[0]).toEqual([scope, "g"]);
  expect(git.graph).toHaveBeenCalledTimes(Math.ceil((index + 128) / 128));
  expect(history.getSnapshot().selected?.oid).toBe(oid(index));
  installResizeObserver();
  const restore = pinListViewport("kdg-commits", 204, 640, commitHeight);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Graph graph={graph} snapshot={{ ...snapshot, scope }} onMenu={vi.fn()} onTip={graph.openTip} />));
    const list = present(host.querySelector<HTMLElement>(".kdg-commits"), "list");
    expect(list.scrollTop).toBe(top);
    expect(list.querySelector('[aria-pressed="true"] .kdg-subject')?.textContent).toBe("commit " + index);
  } finally {
    act(() => root.unmount());
    host.remove();
    restore();
    graph.dispose();
    session.dispose();
  }
});

it.each(["target", "version"] as const)("drops the hidden scroll position on a different %s", async change => {
  const { graph, history, session, git, ready } = await fixture();
  history.more();
  await ready();
  graph.remember(false, 143 * commitHeight);
  session.update({ place: "hidden" });
  if (change === "version" && snapshot.repository) {
    git.snapshot.mockResolvedValueOnce(ok({ ...snapshot, repository: { ...snapshot.repository, graphVersion: "new" } }));
  }
  git.graph.mockClear().mockImplementation(async (scope, version) => ok({ ...page(), scope, version }));
  session.update(change === "target" ? { ...panel, workspace: { ...panel.workspace, instance: "two" } } : panel);
  await ready();
  expect(graph.place(false)).toBeUndefined();
  expect(history.getSnapshot().rows.length).toBe(128);
  expect(git.graph).toHaveBeenCalledOnce();
  graph.dispose();
  session.dispose();
});

it("bounds long subjects separately and refuses an unbounded live lane frontier", () => {
  const matches = createGraphWalk(false);
  for (let start = 0; start < 1024; start += 128) {
    if (start) expect(matches.advance()).toBe(true);
    const reply = page(String(start));
    for (const row of reply.rows) row.subject = "x".repeat(3600);
    const rows = matches.append(reply);
    if (!rows || typeof rows === "string" || "index" in rows) throw new Error("Missing page");
    expect(rows.end - rows.first).toBeLessThanOrEqual(512);
  }
  const graph = createGraphWalk(true);
  for (let i = 0; i < 4; i++) {
    if (i) expect(graph.advance()).toBe(true);
    const reply = page(String(i * 128));
    for (const row of reply.rows) row.parents = Array.from({ length: 10 }, (_, n) => oid(10000 + row.timestamp * 10 + n));
    const result = graph.append(reply);
    if (i < 3) expect(typeof result).toBe("object");
    else expect(result).toBe("limit");
  }
});

it("publishes new tips with their rows and caps a large insert at one short motion", async () => {
  const { graph, git, session } = await fixture();
  installResizeObserver();
  const restore = pinListViewport("kdg-commits", 204, 640, commitHeight);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Graph graph={graph} snapshot={snapshot} onMenu={vi.fn()} onTip={graph.openTip} />));
    const list = present(host.querySelector<HTMLElement>(".kdg-commits"), "list");
    const inner = present(list.querySelector("ul"), "rows");
    const cancel = vi.fn();
    const animate = vi.fn(() => ({ cancel }));
    Object.defineProperty(inner, "animate", { value: animate });
    const first = present(inner.querySelector(".kdg-commit"), "old head");
    const originals = Array.from({ length: total }, (_, index) => row(index));
    const firstHead = { ...row(6000), parents: [head.oid] };
    const single = [firstHead, ...originals];
    const bulk = Array.from({ length: 1000 }, (_, index) => ({
      ...row(7000 + index), parents: [index === 999 ? firstHead.oid : oid(7001 + index)],
    })).concat(single);
    const topic = { ...row(8100), parents: [firstHead.oid] };
    const refresh = async (version: string, tip: GitGraphRow, rows: GitGraphRow[], branch?: GitGraphRow) => {
      const refs = branch ? [{ name: "refs/heads/topic", oid: branch.oid, commit: branch.oid, upstream: null, symbolic: null }] : [];
      git.snapshot.mockResolvedValueOnce(ok({ ...snapshot, head: { ...head, oid: tip.oid },
        repository: { ...present(snapshot.repository, "repository"), graphVersion: version, refs } }));
      function read(start: number) {
        const end = start + 128;
        return ok({ scope: snapshot.scope, version, rows: rows.slice(start, end), next: end < rows.length ? String(end) : null });
      }
      let finishFirst!: () => void;
      let finishSecond: (() => void) | undefined;
      git.graph.mockImplementation(async (_scope, _version, next) => {
        if (!next) return new Promise(resolve => { finishFirst = () => resolve(read(0)); });
        if (next === "128" && (version === "bulk" || version === "scroll away")) {
          return new Promise(resolve => { finishSecond = () => resolve(read(128)); });
        }
        return read(Number(next));
      });
      await act(async () => session.refresh());
      return { finishFirst, finishSecond: () => present(finishSecond, "next page")() };
    };
    const update = await refresh("first", firstHead, single);
    expect(inner.querySelector(".kdg-commit")).toBe(first);
    expect(first.textContent).toContain("HEAD");
    expect(graph.labels(oid(0))).toBeUndefined();
    expect(first.hasAttribute("disabled")).toBe(true);
    await act(async () => update.finishFirst());
    expect(inner.querySelector('[data-index="1"] button')).toBe(first);
    expect(first.textContent).not.toContain("HEAD");
    expect(animate).toHaveBeenCalledWith(
      [{ transform: "translateY(-34px)" }, { transform: "translateY(0px)" }], expect.objectContaining({ duration: 200 }),
    );
    const large = await refresh("bulk", bulk[0], bulk);
    await act(async () => large.finishFirst());
    const newHead = present(inner.querySelector<HTMLButtonElement>(".kdg-commit"), "new head");
    expect(newHead.textContent).toContain(bulk[0].subject);
    expect(newHead.disabled).toBe(false);
    expect(animate).toHaveBeenCalledOnce();
    await act(async () => large.finishSecond());
    expect(graph.history.getSnapshot().prepend?.count).toBe(1000);
    expect(git.graph.mock.calls.filter(([, version]) => version === "bulk")).toHaveLength(8);
    expect(cancel).toHaveBeenCalledOnce();
    expect(animate).toHaveBeenCalledTimes(2);
    expect(animate).toHaveBeenLastCalledWith(
      [{ transform: "translateY(-102px)" }, { transform: "translateY(0px)" }], expect.objectContaining({ duration: 200 }),
    );
    list.dispatchEvent(new Event("wheel"));
    expect(cancel).toHaveBeenCalledTimes(2);
    const refs = await refresh("refs", bulk[0], bulk);
    await act(async () => refs.finishFirst());
    expect(animate).toHaveBeenCalledTimes(2);
    const added = await refresh("added", bulk[0], [topic, ...bulk], topic);
    await act(async () => added.finishFirst());
    expect(animate).toHaveBeenCalledTimes(3);
    const removed = await refresh("removed", bulk[0], bulk);
    await act(async () => removed.finishFirst());
    expect(animate).toHaveBeenCalledTimes(3);
    expect(graph.history.getSnapshot().prepend).toBeUndefined();
    const reset = await refresh("reset", originals[0], originals);
    await act(async () => reset.finishFirst());
    expect(animate).toHaveBeenCalledTimes(3);
    expect(graph.history.getSnapshot().prepend).toBeUndefined();
    expect(git.graph.mock.calls.filter(([, version]) => version === "reset")).toHaveLength(8);

    const scrollAway = await refresh("scroll away", bulk[0], bulk);
    await act(async () => scrollAway.finishFirst());
    await act(async () => {
      list.scrollTop = 2 * commitHeight;
      list.dispatchEvent(new Event("scroll"));
      list.scrollTop = 0;
      list.dispatchEvent(new Event("scroll"));
    });
    await act(async () => scrollAway.finishSecond());
    expect(animate).toHaveBeenCalledTimes(3);
    expect(git.graph.mock.calls.filter(([, version]) => version === "scroll away")).toHaveLength(2);
  } finally {
    act(() => root.unmount());
    restore();
    host.remove();
    graph.dispose();
    session.dispose();
  }
});

it("commits column widths only on release, supports cancellation and keeps the mounted history in place", async () => {
  const { graph, session } = await fixture();
  installResizeObserver();
  const restore = pinListViewport("kdg-commits", 204, 640, commitHeight);
  const unpin = pinListViewport("kdg-columns", 26, 640);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Graph graph={graph} snapshot={snapshot} onMenu={vi.fn()} onTip={graph.openTip} />));
    const list = present(host.querySelector<HTMLElement>(".kdg-commits"), "list");
    const handle = present(host.querySelector<HTMLElement>('[aria-label="Graph column width"]'), "graph separator");
    handle.setPointerCapture = vi.fn();
    handle.releasePointerCapture = vi.fn();
    const previous = Number(handle.getAttribute("aria-valuenow"));
    const pointer = (kind: string, clientX: number) => act(() => {
      handle.dispatchEvent(new PointerEvent(kind, { bubbles: true, pointerId: 7, clientX, button: 0 }));
    });
    const key = (key: string) => act(() => { handle.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })); });
    pointer("pointerdown", 10);
    pointer("pointermove", 36);
    expect(handle.getAttribute("aria-valuenow")).toBe(String(previous + 26));
    expect(graph.getWidths()?.graph).toBeUndefined();
    key("Escape");
    pointer("pointerup", 36);
    expect(handle.getAttribute("aria-valuenow")).toBe(String(previous));
    pointer("pointerdown", 20);
    pointer("pointerup", 44);
    expect(graph.getWidths()?.graph).toBe(previous + 24);
    key("ArrowLeft");
    expect(graph.getWidths()?.graph).toBe(previous + 16);
    act(() => { handle.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    expect(graph.getWidths()).toEqual({});
    expect(host.querySelector(".kdg-commits")).toBe(list);
  } finally {
    act(() => root.unmount());
    unpin();
    restore();
    host.remove();
    graph.dispose();
    session.dispose();
  }
});

it("keeps confirmed branch pages through a failed replay but drops them on a failed new filter", async () => {
  const { graph, git, history, session, ready } = await fixture();
  const unavailable = { ok: false, error: "unavailable" } as const;
  try {
    graph.openBranch({ kind: "commit", oid: oid(500) });
    await ready();
    graph.more();
    await ready();
    const rows = present(graph.displayed(), "branch commits").rows;
    const selected = present(rows.at(170), "second page");
    history.select(selected);
    graph.remember(true, 170 * commitHeight);
    git.search.mockResolvedValueOnce(unavailable);
    graph.more();
    await ready();
    expect(graph.displayed()?.rows).toBe(rows);
    git.search.mockResolvedValueOnce(ok(page())).mockResolvedValueOnce(unavailable);
    graph.retry();
    await ready();
    expect(graph.getSnapshot()?.failure).toBe("unavailable");
    expect(graph.displayed()?.rows).toBe(rows);
    expect(history.getSnapshot().selected).toBe(selected);
    expect(graph.place(true)).toBe(170 * commitHeight);

    git.search.mockImplementation(async (_, __, query) => query.kind === "clear" ? ok(page()) : unavailable);
    graph.find("different");
    expect(graph.displayed()?.rows).toBe(rows);
    await ready();
    expect(graph.displayed()?.rows.length).toBe(0);
    expect(history.getSnapshot().selected).toBeNull();
    git.search.mockResolvedValueOnce(ok({ ...page(), rows: [row(1000)], next: null }));
    graph.retry();
    await ready();
    expect(graph.displayed()?.rows.at(0)?.oid).toBe(oid(1000));
  } finally {
    graph.dispose();
    session.dispose();
  }
});
