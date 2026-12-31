// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import type { GitIndexRecovery } from "@keepdeck/plugin-api";
import { createActivity } from "./activity";
import { GitActivity } from "./GitActivity";

it("bounds receipts across checkouts and only exposes the requested checkout", () => {
  const activity = createActivity();
  activity.add("old", "stage", 99, "applied");
  for (let i = 1; i <= 50; i++) activity.add(i % 2 ? "one" : "two", "stage", i, "applied");
  expect(activity.forTarget("old")).toEqual([]);
  expect(activity.forTarget("one")).toHaveLength(25);
  expect(activity.forTarget("two")).toMatchObject(Array.from({ length: 25 }, (_, i) => ({ count: 50 - i * 2 })));
  activity.commit("two", "applied", "d".repeat(40));
  expect(activity.forTarget("one")).toHaveLength(24);
  expect(activity.forTarget("two")[0]).toMatchObject({ action: "commit", oid: "d".repeat(40) });
  activity.clear();
  expect(activity.forTarget("one")).toEqual([]);
  expect(activity.forTarget("two")).toEqual([]);
});

it("restores a stop as a conflict even when the previous command succeeded", () => {
  const activity = createActivity();
  const receipt = {
    kind: "integration", id: "paused", at: 1, operation: "merge", head: "a".repeat(40),
    target: "b".repeat(40), stopped: true, status: "applied", observed: "original", index: "changed",
  } as const;
  activity.restore("checkout", receipt);
  expect(activity.forTarget("checkout", receipt)).toMatchObject([{ outcome: "conflict" }]);
});

it("distinguishes a recovered rebase stop from an accepted step after a lost reply", () => {
  const host = document.createElement("div");
  const root = createRoot(host);
  const activity = createActivity();
  function reopen(recovery: GitIndexRecovery) {
    activity.restore("checkout", recovery);
    act(() => root.render(<GitActivity cancel={vi.fn()} refresh={vi.fn()} loading={false}
      index={undefined} recent={activity.forTarget("checkout", recovery)} />));
    return host.querySelector('[role="status"]')?.textContent;
  }
  try {
    activity.operation("checkout", "rebase", "unknown", "start");
    expect(reopen({ kind: "integration", operation: "rebase", id: "start", at: 1, stopped: true,
      status: "applied", head: "a".repeat(40), target: "b".repeat(40), observed: "other", index: "changed" }))
      .toBe("Rebase · Git stopped at a conflict.");
    const step = { kind: "conflict", at: 2, status: "applied" } as const;
    expect(reopen({ ...step, id: "next", action: { kind: "continue" }, stopped: true }))
      .toBe("Continue · Git stopped at a conflict.");
    expect(reopen({ ...step, id: "final", action: { kind: "skip" }, stopped: false }))
      .toBe("Skip · Git accepted the command.");
  } finally {
    act(() => root.unmount());
  }
});

it.each(["continue", "skip"] as const)("keeps the original HEAD for %s in either reply order", command => {
  const head = "c".repeat(40);
  const receipt = { kind: "conflict", id: "step", at: 2, status: "applied", action: { kind: command },
    stopped: false, head } as const;
  const activity = createActivity();
  for (const liveFirst of [true, false]) {
    activity.clear();
    const live = () => activity.operation("checkout", command, "completed", receipt.id);
    if (liveFirst) live();
    activity.restore("checkout", receipt);
    if (!liveFirst) live();
    expect(activity.forTarget("checkout", receipt)).toMatchObject([{ previousHead: head, outcome: "completed" }]);
  }
});

it("opens only a known previous HEAD while leaving an unreachable tip selectable", () => {
  const host = document.createElement("div");
  const root = createRoot(host);
  const head = "d".repeat(40);
  const receipt = { kind: "conflict", id: "step", at: 2, status: "applied", action: { kind: "continue" },
    stopped: false, head } as const;
  const activity = createActivity();
  activity.restore("checkout", receipt);
  const open = vi.fn();
  const render = (available: boolean) => act(() => root.render(<GitActivity cancel={vi.fn()} refresh={vi.fn()}
    loading={false} index={undefined} recent={activity.forTarget("checkout", receipt)}
    previous={oid => available && oid === head ? open : undefined} />));
  try {
    render(false);
    act(() => host.querySelector("button")?.click());
    expect(host.querySelector("code.kd-selectable")?.textContent).toBe(head);
    expect(host.querySelector("li button")).toBeNull();
    render(true);
    act(() => host.querySelector<HTMLButtonElement>("li button")?.click());
    expect(open).toHaveBeenCalledOnce();
    expect(host.querySelector("ol")).toBeNull();
  } finally {
    act(() => root.unmount());
  }
});

it("distinguishes empty picks, reverts and continuations from earlier completed receipts", () => {
  const operation = { kind: "integration", id: "pick", at: 1, operation: "cherryPick", head: "a".repeat(40),
    target: "b".repeat(40), stopped: false, status: "applied", observed: "original", index: "unknown" } as const;
  const restored = (receipt: GitIndexRecovery) => {
    const activity = createActivity();
    activity.restore("checkout", receipt);
    return activity.forTarget("checkout", receipt)[0]?.outcome;
  };
  expect(restored(operation)).toBe("completed");
  expect(restored({ ...operation, empty: true })).toBe("empty");
  expect(restored({ ...operation, operation: "revert", empty: true })).toBe("empty");
  expect(restored({ kind: "conflict", id: "continue", at: 2, stopped: false,
    action: { kind: "continue" }, status: "applied", empty: true })).toBe("empty");
});

it("keeps an earlier interruption separate from a later confirmed restore", () => {
  const activity = createActivity();
  const earlier = { kind: "reset", operation: "reset", mode: "hard", id: "original", at: 2,
    point: "original", before: "a", after: "b", status: "unknown" } as const;
  const latest = { ...earlier, operation: "restoreReset", id: "restore", at: 1, status: "applied" } as const;
  activity.operation("checkout", latest.operation, "completed", latest.id);
  activity.restore("checkout", earlier);
  activity.restore("checkout", latest);
  expect(activity.forTarget("checkout", latest, earlier)).toMatchObject([
    { command: "restoreReset", outcome: "completed" },
    { command: "reset", outcome: "unknown" },
  ]);
  expect(activity.forTarget("checkout", latest)).toHaveLength(1);
  expect(activity.forTarget("checkout")).toEqual([]);
});

it("identifies each recovered submodule at the same commit and leaves legacy paths unknown", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const activity = createActivity();
  const oid = "a".repeat(40);
  const legacy = { kind: "submodule", id: "old", at: 1, init: true, oid, status: "unknown" } as const;
  const earlier = { ...legacy, id: "first", path: "libs/a\nb" };
  const latest = { ...legacy, id: "second", path: "libs/a\\nb", init: false, at: 2 };
  const show = (receipt: GitIndexRecovery) => {
    activity.restore("checkout", receipt);
    act(() => root.render(<GitActivity cancel={vi.fn()} refresh={vi.fn()} loading={false}
      index={undefined} recent={activity.forTarget("checkout", receipt, earlier)} />));
  };
  try {
    activity.restore("checkout", earlier);
    show(latest);
    act(() => host.querySelector<HTMLButtonElement>('[aria-label="Activity"]')?.click());
    const rows = host.querySelectorAll("li");
    expect(rows[0]?.querySelector("bdi")?.textContent).toBe("libs/a\\\\nb");
    expect(rows[1]?.querySelector("bdi")?.textContent).toBe("libs/a\\nb");
    for (const row of rows) expect(row.querySelector("code")?.textContent).toBe(oid);
    show(legacy);
    expect(host.querySelector("li")?.textContent).toContain("Submodule path unavailable");
    expect(host.querySelector("li code")?.textContent).toBe(oid);
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});

it.each([true, false])("merges the session fetch name with local evidence, discovery first %s", first => {
  const activity = createActivity();
  const receipt = { kind: "fetch", id: "request", status: "after", at: 1 } as const;
  const observe = () => activity.restore("checkout", receipt);
  if (first) observe();
  activity.operation("checkout", "fetch", "unknown", receipt.id, { fetchRemote: "origin" });
  if (!first) observe();
  expect(activity.forTarget("checkout", receipt)).toMatchObject([
    { command: "fetch", fetchRemote: "origin", recovered: "after" },
  ]);
  const reopened = createActivity();
  reopened.restore("checkout", receipt);
  expect(reopened.forTarget("checkout", receipt)[0]).not.toHaveProperty("fetchRemote");
});

it("keeps a recovered commit confirmation when a late reply has been lost", () => {
  const activity = createActivity();
  const receipt = { kind: "commit", id: "same", oid: "f".repeat(40), status: "applied", index: "unknown", at: 1 } as const;
  activity.restore("checkout", receipt);
  activity.commit("checkout", "unknown", undefined, receipt.id);
  expect(activity.forTarget("checkout", receipt)).toMatchObject([{ outcome: "applied", oid: receipt.oid }]);
  expect(activity.forTarget("checkout")).toEqual([]);
});

it("offers cancellation before publication and refresh after uncertainty without repeating a write", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const cancel = vi.fn();
  const refresh = vi.fn();
  const activity = createActivity();
  const target = "/private/checkout";
  let recovery: GitIndexRecovery | undefined;
  function show(index?: ComponentProps<typeof GitActivity>["index"], loading = false) {
    act(() => root.render(<GitActivity cancel={cancel} refresh={refresh} loading={loading}
      recent={activity.forTarget(target, recovery)} index={index} />));
  }
  const button = (name: string) => [...host.querySelectorAll("button")].find(b => b.textContent?.includes(name));
  try {
    show();
    expect(host.querySelector("footer")).toBeNull();
    activity.operation(target, "publishTag", "completed");
    show();
    expect(host.textContent).toContain("Publish tag · Accepted by the server");
    activity.clear();
    activity.operation(target, "publishTag", "indexJournal");
    show();
    expect(host.textContent).toContain("Nothing was pushed");
    activity.operation(target, "publishTag", "unknown");
    show();
    expect(host.textContent).toContain("Server update not confirmed");
    expect(host.textContent).not.toContain("Nothing was pushed");
    activity.clear();
    recovery = { kind: "stash", id: "kept", operation: "applyStash", oid: "a".repeat(40), at: 1, status: "applied" };
    activity.restore(target, recovery);
    show();
    expect(host.textContent).toContain("Stash previously applied and kept");
    activity.clear();
    recovery = { ...recovery, operation: "dropStash", status: "unknown" };
    activity.restore(target, recovery);
    show();
    expect(host.textContent).toContain("Do not retry");
    act(() => button("Activity")?.click());
    expect(host.querySelector("code")?.textContent).toBe("git branch rescue-stash " + recovery.oid);
    act(() => button("Activity")?.click());
    activity.clear();
    recovery = {
      kind: "integration", operation: "merge", id: "interrupted", at: 1, stopped: false, status: "diverged",
      head: "a".repeat(40), target: "b".repeat(40), observed: "target", index: "same",
    };
    activity.restore(target, recovery);
    show();
    expect(host.querySelector('[role="status"]')?.textContent)
      .toContain("Merge unconfirmed. On open, HEAD matched the target, index unchanged");
    activity.clear();
    recovery = {
      kind: "integration", operation: "merge", id: "unverified", at: 1, stopped: false, status: "unknown",
      head: "a".repeat(40), target: "b".repeat(40), observed: "unknown", index: "unknown",
    };
    activity.restore(target, recovery);
    expect(activity.forTarget(target, recovery)).toMatchObject([
      { observation: { observed: "unknown", index: "unknown" } },
    ]);
    show();
    expect(host.querySelector('[role="status"]')?.textContent)
      .toContain("Merge unconfirmed. On open, HEAD unverified, index unverified");
    activity.clear();
    recovery = undefined;
    show({ kind: "preparing", action: "stage" });
    act(() => button("Cancel")?.click());
    expect(cancel).toHaveBeenCalledOnce();
    show({ kind: "cancelling", action: "stage" });
    expect(button("Cancel")).toBeUndefined();
    activity.add(target, "stage", 1, "cancelled");
    show({ kind: "publishing", action: "unstage" });
    expect(button("Cancel")).toBeUndefined();
    activity.add(target, "unstage", 2, "unknown");
    show(undefined, true);
    expect(button("Refresh")?.disabled).toBe(true);
    show();
    expect(host.querySelector('[role="status"]')?.textContent).toContain("Result unknown");
    act(() => button("Refresh")?.click());
    expect(refresh).toHaveBeenCalledOnce();
    act(() => button("Activity")?.click());
    const list = host.querySelector("ol");
    if (!list) throw new Error("Missing Git operation history");
    expect(list.children).toHaveLength(2);
    expect([...list.children].map(node => node.getAttribute("data-result"))).toEqual(["unknown", "cancelled"]);
    expect(host.innerHTML).not.toContain(target);
    act(() => { list.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    expect(host.querySelector("ol")).toBeNull();
    expect(document.activeElement).toBe(button("Activity"));
    activity.add(target, "stage", 1, "applied");
    show();
    expect(button("Refresh")).toBeUndefined();
    expect(host.querySelector('[role="status"]')?.getAttribute("data-result")).toBe("applied");
    for (const outcome of ["indexTooLarge", "indexUnsupported"] as const) {
      activity.add(target, "stage", 2, outcome);
      show();
      expect(button("Refresh")).toBeUndefined();
      expect(host.querySelector('[role="status"]')?.getAttribute("data-result")).toBe(outcome);
    }
    activity.add(target, "stage", 2, "indexUnsupported", "lines");
    show();
    expect(host.querySelector('[role="status"]')?.textContent).toMatch(/Git attributes.*free disk space/i);
    activity.add(target, "unstage", 2, "indexUnsupported", "lines");
    show();
    const message = host.querySelector('[role="status"]')?.textContent;
    expect(message).toMatch(/selected lines.*line endings/i);
    expect(message).not.toMatch(/attributes|disk space/i);
    const receipt = { kind: "receipt", id: "plan", at: 123, action: "stage", lines: false, count: 1 } as const;
    activity.add(target, "stage", 1, "unknown", "files", receipt.id);
    const size = activity.forTarget(target).length;
    recovery = { ...receipt, status: "after" };
    activity.restore(target, recovery);
    show();
    expect(activity.forTarget(target, recovery)).toHaveLength(size);
    expect(host.querySelector('[role="status"]')?.textContent).toMatch(/Result unknown.*matched the prepared changes/);
    recovery = { ...receipt, status: "applied" };
    activity.restore(target, recovery);
    show();
    expect(host.querySelector('[role="status"]')?.textContent).toContain("Previous operation · Staged 1 file");
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});

it.each([true, false])("distinguishes a partial fetch from the last source after a lost reply, discovery first %s", first => {
  const activity = createActivity();
  const a = { kind: "fetch", id: "a", status: "applied", at: 1, sync: { kind: "fetchAll", id: "batch", last: false } } as const;
  const b = { ...a, id: "b", sync: { ...a.sync, last: true } } as const;
  if (first) activity.restore("checkout", a);
  activity.operation("checkout", "fetch", "unknown", "batch");
  if (!first) activity.restore("checkout", a);
  expect(activity.forTarget("checkout", a)).toMatchObject([{ command: "fetch", outcome: "partial" }]);
  activity.restore("checkout", b);
  expect(activity.forTarget("checkout", b)).toMatchObject([{ command: "fetch", outcome: "completed" }]);
  expect(activity.forTarget("checkout")).toEqual([]);
});

it.each([true, false])("keeps the Pull failure and local evidence together, discovery first %s", first => {
  const activity = createActivity();
  const sync = { kind: "pull", id: "request" } as const;
  activity.restore("checkout", { kind: "fetch", id: "download", status: "applied", at: 1, sync });
  const merge = { kind: "integration", operation: "merge", id: "merge", at: 2, stopped: false, status: "unknown",
    head: "a".repeat(40), target: "b".repeat(40), observed: "original", index: "changed", sync } as const;
  if (first) activity.restore("checkout", merge);
  activity.operation("checkout", "pull", "partial", sync.id, {
    sync: { outcome: "partial", fetched: ["origin"], updated: 1, failure: "stale" },
  });
  if (!first) activity.restore("checkout", merge);
  expect(activity.forTarget("checkout", merge)).toMatchObject([{
    command: "pull", outcome: "partial", sync: { failure: "stale" }, previousHead: merge.head,
    observation: { observed: "original", index: "changed" },
  }]);
  const reopened = createActivity();
  const success = { ...merge, status: "applied" } as const;
  reopened.restore("checkout", success);
  expect(reopened.forTarget("checkout", success)).toMatchObject([{ command: "pull", outcome: "completed" }]);
});
