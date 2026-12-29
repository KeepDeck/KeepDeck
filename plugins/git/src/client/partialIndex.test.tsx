// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { GitChange, GitComparison, GitOperations, GitSnapshot } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { gitView } from "./view";

const head = { kind: "branch", branch: "main", oid: "c".repeat(40) } as const;
const stage = { mode: 0o100644, oid: "a".repeat(40) };
const tracked = { kind: "tracked", sub: "N...", head: stage, index: stage, worktreeMode: stage.mode, movement: null } as const;
const row: GitChange = { path: "notes", staged: "M", unstaged: "M", detail: tracked };
const six = "same\r\n".repeat(6);
const seven = "context\n".repeat(7);
const text = (value: string) => ({ kind: "text", text: value } as const);
const cleanup: (() => void)[] = [];
afterEach(() => {
  for (const dispose of cleanup.splice(0)) dispose();
});

async function mount() {
  installResizeObserver();
  const list = pinListViewport("kdg-working", 300, 360, 28);
  const diff = pinListViewport("kdg-comparison-scroll", 500, 640, 20);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  let snapshot: GitSnapshot = {
    scope: "scope", version: "first", head, submodulesUnchecked: false, changes: [row],
    repository: { graphVersion: "v", refs: [], upstream: null, ahead: null, behind: null, operation: { kind: "none" } },
  };
  let first = "one";
  const pairs: GitComparison[] = [];
  const changeIndex = vi.fn<GitOperations["changeIndex"]>().mockResolvedValue({ ok: true, value: "applied" });
  const commitRequirements = vi.fn<GitOperations["commitRequirements"]>();
  const git: GitOperations = {
    discover: async () => ({ ok: true, value: { scope: "scope", head, linked: false, extent: "checkout" } }),
    snapshot: async () => ({ ok: true, value: snapshot }),
    commitRequirements, waitForChange: () => new Promise(() => {}),
    graph: async () => ({ ok: true, value: { scope: "scope", version: "v", rows: [], next: null } }),
    compareLocal: async (scope, version, _index, view) => {
      const pair: GitComparison = {
        scope, version,
        before: { ...stage, path: row.path, content: text("old\r\n" + six + "gone\n" + seven + "end") },
        after: { ...stage, path: row.path, oid: view.kind === "working" ? null : stage.oid,
          content: text(first + "\r\ntwo\nthree\n" + six + seven + "last") },
        edits: [
          { before: 0, after: 0, removed: 1, added: 3 },
          { before: 7, after: 9, removed: 1, added: 0 },
          { before: 15, after: 16, removed: 1, added: 1 },
        ],
      };
      pairs.push(pair);
      return { ok: true, value: pair };
    },
    changeIndex, close: vi.fn(), search: vi.fn(), tree: vi.fn(), changes: vi.fn(), file: vi.fn(), compareCommit: vi.fn(),
  };
  const instance = gitView(git, { writeText: vi.fn() }).create({
    place: "panel", interactive: true, selectedPaneId: null,
    workspace: { id: "ws", name: "Workspace", instance: "one", cwd: "/repo", teams: [], panes: [] },
  });
  cleanup.push(() => {
    act(() => root.unmount());
    instance.dispose();
    host.remove();
    diff();
    list();
  });
  const render = (key = 0) => act(async () => root.render(<instance.Component key={key} />));
  await render();
  const button = (label: string) => present([...host.querySelectorAll("button")].find(node =>
    node.getAttribute("aria-label") === label || node.textContent === label), label);
  async function click(label: string, shiftKey = false) {
    const event = new MouseEvent("click", { bubbles: true, shiftKey });
    await act(async () => { button(label).dispatchEvent(event); });
    return event;
  }
  function update(version: string, changes: GitChange[], start = first) {
    snapshot = { ...snapshot, version, changes };
    first = start;
  }
  const refresh = () => act(async () => { window.dispatchEvent(new Event("focus")); });
  return { host, button, click, render, changeIndex, commitRequirements, pairs, update, refresh };
}

it("keeps the staged draft across a failed check and a retry without probing on every edit", async () => {
  const { host, commitRequirements, click, update, refresh } = await mount();
  const field = present(host.querySelector("textarea"), "draft");
  const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
  const type = (text: string) => act(async () => {
    set.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  commitRequirements.mockResolvedValueOnce({ ok: false, error: "unavailable" })
    .mockResolvedValueOnce({ ok: true, value: { hooks: true, signing: true } });
  await type("   ");
  expect(commitRequirements).not.toHaveBeenCalled();
  await type("Update");
  await type("Update notes");
  expect(commitRequirements).toHaveBeenCalledExactlyOnceWith("scope");
  await click("Retry");
  expect(field.value).toBe("Update notes");
  expect(host.querySelector(".kdg-draft [role=status]")?.textContent).toMatch(/hooks.*sign/i);
  update("empty", [{ ...row, staged: "." }]);
  await refresh();
  expect(commitRequirements).toHaveBeenCalledTimes(2);
  expect(host.querySelector(".kdg-draft [role=status]")).toBeNull();
  expect(field.value).toBe("Update notes");
});

it("stages the exact split sides and a Shift range, then clears the selection across a refresh", async () => {
  const { host, click, button, update, changeIndex, pairs } = await mount();
  await click("Unstaged, Modified, notes");
  await click("Split");
  await click("Removed line 1");
  await click("Added line 2");
  await click("Added line 3", true);
  await click("Inline");
  expect(button("Added line 1").getAttribute("aria-pressed")).toBe("false");
  update("next", [row]);
  const event = await click("Stage selected");
  const [scope, version, action, choice, native] = changeIndex.mock.calls[0];
  expect([scope, version, action]).toEqual(["scope", "first", "stage"]);
  expect(native).toBe(event);
  expect(choice).toMatchObject({ kind: "lines", index: 0, ranges: [
    { edit: 0, side: "before", start: 0, end: 1 },
    { edit: 0, side: "after", start: 1, end: 3 },
  ] });
  expect(choice.kind === "lines" && choice.comparison).toBe(pairs[0]);
  expect(host.querySelector(".kdg-line-tools[data-review], .kdg-line-pick [aria-pressed=true]")).toBeNull();
  expect(host.querySelector(".kdg-activity-bar")?.textContent).toContain("Staged 3 lines");
  expect(button("Stage selected").disabled).toBe(true);
});

it("unstages a hunk through six lines of context and stops at seven even when expanded", async () => {
  const { click, host, changeIndex } = await mount();
  await click("Staged, Modified, notes");
  await click("Show 1 unchanged line");
  expect(host.querySelectorAll('[title="Toggle hunk"]')).toHaveLength(2);
  await click("Toggle hunk at removed line 1");
  await click("Unstage selected");
  expect(changeIndex.mock.calls[0].slice(2, 4)).toMatchObject(["unstage", { kind: "lines", ranges: [
    { edit: 0, side: "before", start: 0, end: 1 },
    { edit: 0, side: "after", start: 0, end: 3 },
    { edit: 1, side: "before", start: 0, end: 1 },
  ] }]);
});

it("keeps stale choices through a remount and requires review of the new pair and original row position", async () => {
  const { host, button, click, render, changeIndex, pairs, update, refresh } = await mount();
  await click("Unstaged, Modified, notes");
  await click("Added line 1");
  changeIndex.mockResolvedValueOnce({ ok: false, error: "stale" });
  const other = { ...row, path: "other" };
  update("moved", [other, row]);
  await click("Stage selected");
  await render(1);
  expect(button("Added line 1").getAttribute("aria-pressed")).toBe("true");
  expect(host.querySelector(".kdg-line-apply")).toBeNull();
  await click("File");
  await click("Review");
  expect(button("Hunks").getAttribute("aria-checked")).toBe("true");
  expect(changeIndex).toHaveBeenCalledOnce();
  const reviewed = pairs[pairs.length - 1];
  update("edited", [other, row], "different");
  changeIndex.mockResolvedValueOnce({ ok: false, error: "stale" });
  await click("Stage selected");
  const choice = changeIndex.mock.calls[1][3];
  expect(choice.kind === "lines" && choice.comparison).toBe(reviewed);
  expect(choice).toMatchObject({ index: 1 });
  await click("File");
  await click("Review");
  expect(host.querySelector(".kdg-comparison-scroll")?.textContent).toContain("different");
  expect(host.querySelector(".kdg-line-apply")).toBeNull();
  expect(button("Added line 1").getAttribute("aria-pressed")).toBe("false");
  await click("Previous selection");
  expect(button("Added line 1").getAttribute("aria-pressed")).toBe("true");
  update("gone", [other]);
  await refresh();
  expect(host.querySelector(".kdg-line-tools")?.getAttribute("data-review")).toBe("missing");
  expect(changeIndex).toHaveBeenCalledTimes(2);
  await click("Clear");
  expect(host.querySelector(".kdg-preview")).toBeNull();
});

it("blocks old coordinates when only the mode changes and drops them on a switch of side", async () => {
  const { host, click, update, refresh, changeIndex } = await mount();
  await click("Unstaged, Modified, notes");
  await click("Added line 1");
  update("mode", [{ ...row, detail: { ...tracked, worktreeMode: 0o100755 } }]);
  await refresh();
  await click("Review");
  expect(host.querySelector(".kdg-line-pick, .kdg-line-apply")).toBeNull();
  await click("Staged, Modified, notes");
  expect(host.querySelector(".kdg-line-tools")).toBeNull();
  expect(changeIndex).not.toHaveBeenCalled();
});
