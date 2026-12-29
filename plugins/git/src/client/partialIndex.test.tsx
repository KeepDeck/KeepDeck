// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { GitChange, GitComparison, GitOperations, GitSnapshot, VisibleView } from "@keepdeck/plugin-api";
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
  const source = pinListViewport("kdg-merge-lines", 220, 320, 22);
  const diff = pinListViewport("kdg-comparison-scroll", 500, 640, 20);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  let snapshot: GitSnapshot = {
    scope: "scope", version: "first", head, submodulesUnchecked: false, changes: [row],
    repository: { graphVersion: "v", refs: [], upstream: null, ahead: null, behind: null, resolved: [], operation: { kind: "none" } },
  };
  let first = "one";
  const pairs: GitComparison[] = [];
  const changeIndex = vi.fn<GitOperations["changeIndex"]>().mockResolvedValue({ ok: true, value: "applied" });
  const commit = vi.fn<GitOperations["commit"]>();
  const commitRequirements = vi.fn<GitOperations["commitRequirements"]>();
  const conflict = vi.fn<GitOperations["conflict"]>();
  const applyConflict = vi.fn<GitOperations["applyConflict"]>();
  const saveResolution = vi.fn<GitOperations["saveResolution"]>();
  const git: GitOperations = {
    discover: async () => ({ ok: true, value: { scope: "scope", head, linked: false, extent: "checkout" } }),
    snapshot: async () => ({ ok: true, value: snapshot }),
    planIntegration: vi.fn(), planBranch: vi.fn(), worktrees: vi.fn(), pickWorktreeParent: vi.fn(), openWorktree: vi.fn(), planWorktree: vi.fn(),
    remotes: vi.fn(), planRemote: vi.fn(), startPlan: vi.fn(),
    conflict, applyConflict, saveResolution, commit, commitRequirements, waitForChange: () => new Promise(() => {}),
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
    changeIndex, close: vi.fn(), search: vi.fn(), tree: vi.fn(), changes: vi.fn(), file: vi.fn(), fileTrace: vi.fn(), range: vi.fn(), exportPatch: vi.fn(), compareCommit: vi.fn(),
  };
  const panel: VisibleView = {
    place: "panel", interactive: true, selectedPaneId: null,
    workspace: { id: "ws", name: "Workspace", instance: "one", cwd: "/repo", teams: [], panes: [] },
  };
  const instance = gitView(git, { writeText: vi.fn() }).create(panel);
  const reopen = async () => {
    await act(async () => { instance.update({ place: "hidden" }); });
    await act(async () => { instance.update(panel); });
  };
  cleanup.push(() => {
    act(() => root.unmount());
    instance.dispose();
    host.remove();
    source();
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
  const typeDraft = (value: string) => act(async () => {
    const field = present(host.querySelector("textarea"), "draft");
    const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
    set.call(field, value);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  return { host, button, click, render, reopen, conflict, applyConflict, saveResolution, changeIndex, commit, commitRequirements, typeDraft, pairs, update, refresh };
}

it("makes deletion explicit and invalidates confirmation if the file row changes", async () => {
  const { host, click, update, conflict, applyConflict, refresh, button } = await mount();
  const file: GitChange = { path: "notes", staged: "U", unstaged: "D",
    detail: { kind: "unmerged", sub: "N...", base: stage, ours: stage, theirs: { mode: 0, oid: "0".repeat(40) }, worktreeMode: stage.mode } };
  conflict.mockResolvedValue({ ok: false, error: "resolutionUnsupported" });
  applyConflict.mockResolvedValue({ ok: true, value: "unknown" });
  update("one", [file]);
  await refresh();
  await click("Conflicts, Deleted by them, notes");
  await click("Delete");
  expect(host.textContent).toContain("Delete the working file");
  expect(applyConflict).not.toHaveBeenCalled();
  update("two", [row, file]);
  await refresh();
  expect(host.textContent).not.toContain("Confirm delete");
  await click("Use ours");
  expect(button("Confirm use ours").dataset.gitConflict).toBe("ours-1");
  const event = await click("Confirm use ours");
  expect(applyConflict).toHaveBeenCalledExactlyOnceWith("scope", "two", { kind: "resolve", index: 1, choice: "ours" }, null, event);
  expect(host.textContent).toContain("Not confirmed");
});

it("keeps a merge draft across files and refuses to overwrite an external resolution", async () => {
  const { host, button, click, reopen, update, conflict, saveResolution, typeDraft, refresh, changeIndex } = await mount();
  const file: GitChange = { path: "notes", staged: "U", unstaged: "U",
    detail: { kind: "unmerged", sub: "N...", base: stage, ours: stage, theirs: stage, worktreeMode: stage.mode } };
  const working = "<<<<<<< HEAD\nleft\n=======\nright\n>>>>>>> branch\n";
  conflict.mockImplementation(async (scope, version, index) => ({ ok: true, value: {
    scope, version, index, token: version, working: version === "external" ? "other" : working,
    blocks: [{ kind: "conflict", base: "initial\n", ours: "left\n", theirs: "right\n" }],
  } }));
  update("stopped", [file, { ...row, path: "other" }]);
  await refresh();
  await click("Conflicts, Both modified, notes");
  const result = () => present(host.querySelector<HTMLTextAreaElement>(".kdg-output"), "merge result");
  expect(result().value).toBe(working);
  expect(button("Mark resolved").disabled).toBe(true);
  await click("Take Base");
  expect(result().value).toBe("initial\n");
  await click("Take Theirs");
  await typeDraft("right\nmanual\n");
  await click("Unstaged, Modified, other");
  await reopen();
  await click("Conflicts, Both modified, notes");
  expect(result().value).toBe("right\nmanual\n");
  expect(button("Save").disabled).toBe(false);
  update("external", [file]);
  await refresh();
  expect(result().value).toBe("right\nmanual\n");
  expect(button("Save").disabled).toBe(true);
  await click("Reload file");
  expect(result().value).toBe("other");
  await typeDraft("checked\n");
  saveResolution.mockResolvedValue({ ok: true, value: "unknown" });
  const clickEvent = await click("Save");
  expect(saveResolution).toHaveBeenCalledExactlyOnceWith("scope", "external", 0, "external", "checked\n", clickEvent);
  expect(host.textContent).toContain("Save not confirmed");
  expect(changeIndex).not.toHaveBeenCalled();
  await click("Close diff");
  update("staged", []);
  await refresh();
  await click("Recover draft · notes");
  expect(result().value).toBe("checked\n");
  expect(result().readOnly).toBe(true);
  await click("Discard draft");
  expect(host.textContent).not.toContain("Recover draft");
});

it("commits once directly, keeping the draft until Git confirms publication", async () => {
  const { host, button, click, typeDraft, commit, commitRequirements, update } = await mount();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: false } });
  expect(button("Commit").disabled).toBe(true);
  await typeDraft("Keep edits\n\nOnly the staged ones");
  commit.mockResolvedValueOnce({ ok: true, value: { kind: "unknown" } })
    .mockResolvedValueOnce({ ok: true, value: { kind: "committed", oid: "c".repeat(40) } });
  const clickEvent = await click("Commit");
  expect(commit).toHaveBeenCalledExactlyOnceWith("scope", "first", "Keep edits\n\nOnly the staged ones", clickEvent);
  expect(host.textContent).toContain("Check history");
  expect(host.querySelector("textarea")?.value).toContain("Keep edits");
  update("next", [{ ...row, staged: "." }]);
  await click("Commit");
  expect(commit).toHaveBeenCalledTimes(2);
  expect(host.querySelector("textarea")?.value).toBe("");
  expect(host.textContent).toContain("Committed cccccccccc");
  expect(host.querySelector('[data-group="unstaged"]')).toBeTruthy();
  expect(button("Commit").disabled).toBe(true);
});

it("leaves preview when the staged snapshot changes without submitting its replacement", async () => {
  const { host, click, typeDraft, commit, commitRequirements, update, refresh } = await mount();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: false } });
  await typeDraft("Review this");
  await click("Preview");
  expect(host.querySelector("header [data-git-commit]")).toBeTruthy();
  update("replacement", [row, { ...row, path: "late" }]);
  await refresh();
  expect(host.querySelector("header [data-git-commit]")).toBeNull();
  expect(host.querySelector("textarea")?.value).toBe("Review this");
  expect(commit).not.toHaveBeenCalled();
});

it("previews only staged sides and commits the same snapshot from the header", async () => {
  const { host, click, typeDraft, commit, commitRequirements, update, refresh, pairs } = await mount();
  update("ready", [{ ...row, staged: ".", path: "excluded" }, row, { ...row, path: "other" }]);
  await refresh();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: false } });
  commit.mockResolvedValue({ ok: false, error: "commitIdentity" });
  await typeDraft("Ready");
  await click("Preview");
  expect(commit).not.toHaveBeenCalled();
  expect(host.querySelectorAll('[data-group="staged"]')).toHaveLength(2);
  expect(host.querySelector('[data-group="unstaged"], [data-git-index]')).toBeNull();
  expect(host.querySelector(".kdg-panel > header [data-git-commit]")).toBeTruthy();
  await click("Next file");
  expect(pairs.map(pair => pair.after?.oid)).toEqual([stage.oid, stage.oid]);
  await click("Back to changes");
  expect(host.querySelector("textarea")?.value).toBe("Ready");
  await click("Preview");
  const clickEvent = await click("Commit");
  expect(commit).toHaveBeenCalledExactlyOnceWith("scope", "ready", "Ready", clickEvent);
  expect(host.querySelector("textarea")?.value).toBe("Ready");
  expect(host.textContent).toContain("user.email");
});

it("keeps the staged draft across a failed check and a retry without probing on every edit", async () => {
  const { host, commitRequirements, click, update, refresh, typeDraft: type, button } = await mount();
  const field = present(host.querySelector("textarea"), "draft");
  commitRequirements.mockResolvedValueOnce({ ok: false, error: "unavailable" })
    .mockResolvedValueOnce({ ok: true, value: { hooks: true, signing: true } });
  await type("   ");
  expect(commitRequirements).not.toHaveBeenCalled();
  await type("Update");
  await type("Update notes");
  expect(commitRequirements).toHaveBeenCalledExactlyOnceWith("scope");
  await click("Retry");
  expect(field.value).toBe("Update notes");
  expect(button("Commit").disabled).toBe(true);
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
