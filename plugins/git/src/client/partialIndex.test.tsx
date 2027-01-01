// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { GitChange, GitComparison, GitOperations, GitSnapshot, PaneSnapshot, VisibleView } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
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

async function mount(panes: PaneSnapshot[] = [], discovery?: Promise<void>) {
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
    branchSummary: vi.fn<GitOperations["branchSummary"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    syncOptions: vi.fn<GitOperations["syncOptions"]>().mockResolvedValue({ ok: false, error: "unavailable" }),
    startSync: vi.fn<GitOperations["startSync"]>().mockResolvedValue({ ok: false, error: "stale" }),
    cancelSync: vi.fn<GitOperations["cancelSync"]>().mockResolvedValue(undefined),
    discover: async () => {
      if (discovery) await discovery;
      return { ok: true, value: { scope: "scope", checkoutId: "checkout", head, linked: false, extent: "checkout" } };
    },
    snapshot: async () => ({ ok: true, value: snapshot }),
    planIntegration: vi.fn(), planBranch: vi.fn(), worktrees: vi.fn(), pickWorktreeParent: vi.fn(), openWorktree: vi.fn(), planWorktree: vi.fn(),
    remotes: vi.fn(), planRemote: vi.fn(), tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(), stashes: vi.fn(), planStash: vi.fn(), discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(), resetPoints: vi.fn(), planReset: vi.fn(), reflog: vi.fn(), planContact: vi.fn(), inspectContact: vi.fn(), acknowledgePush: vi.fn(), cancelContact: vi.fn(), startPlan: vi.fn(),
    planCommit: vi.fn(), publishCommit: vi.fn(), cancelCommit: vi.fn().mockResolvedValue(undefined),
    conflict, applyConflict, saveResolution, commit, commitRequirements, waitForChange: () => new Promise(() => {}),
    graph: async () => ({ ok: true, value: { scope: "scope", version: "v", rows: [], next: null } }),
    review: vi.fn(), reviewAccess: vi.fn(), compareLocal: async (scope, version, _index, view) => {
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
    workspace: { id: "ws", name: "Workspace", instance: "one", cwd: "/repo", teams: [], panes },
  };
  const writeText = vi.fn().mockResolvedValue(undefined);
  const instance = gitView(git, { writeText }).create(panel);
  const switchWorkspace = () => act(async () => {
    instance.update({ ...panel, workspace: { ...panel.workspace, instance: "two" } });
  });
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
  const rename = (next: PaneSnapshot[]) => act(async () => {
    instance.update({ ...panel, workspace: { ...panel.workspace, panes: next } });
  });
  return { host, instance, panel, button, click, render, reopen, rename, writeText, switchWorkspace, git, conflict, applyConflict, saveResolution, changeIndex, commit, commitRequirements, typeDraft, pairs, update, refresh };
}

it.each([false, true])("delays the cold overlay and enters once per checkout with reduced motion %s", async reduced => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const media = window.matchMedia("(prefers-reduced-motion: reduce)");
  Object.defineProperty(media, "matches", { value: reduced, configurable: true });
  const motion = vi.spyOn(window, "matchMedia").mockReturnValue(media);
  try {
    let finish!: () => void;
    const pending = new Promise<void>(resolve => { finish = resolve; });
    const { host, instance, panel, render, click, refresh } = await mount([], pending);
    const content = present(host.querySelector<HTMLElement>(".kdg-panel"), "Git panel");
    const overlay = present(host.querySelector(".kdg-switch"), "opening overlay");
    expect(content.hasAttribute("inert")).toBe(true);
    expect(content.dataset.enter).toBeUndefined();
    act(() => { vi.advanceTimersByTime(119); });
    expect(overlay.getAttribute("aria-hidden")).toBe("true");
    act(() => { vi.advanceTimersByTime(1); });
    expect(overlay.getAttribute("aria-hidden")).toBe("false");
    await act(async () => finish());
    expect(overlay.getAttribute("aria-hidden")).toBe("true");
    expect(content.hasAttribute("inert")).toBe(false);
    expect(content.dataset.enter).toBe(reduced ? undefined : "checkout");
    const end = new Event("animationend", { bubbles: true });
    Object.defineProperty(end, "animationName", { value: "kdg-checkout-in" });
    act(() => { content.dispatchEvent(end); });
    await refresh();
    await click("Unstaged, Modified, notes");
    expect(content.dataset.enter).toBeUndefined();
    await act(async () => instance.update({ ...panel, place: "window" }));
    await render(1);
    expect(host.querySelector(".kdg-panel[data-enter]")).toBeNull();
  } finally {
    motion.mockRestore();
    vi.useRealTimers();
  }
});

it("keeps the existing rows inert through discovery and the expanded navigation lists", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const { host, instance, panel, git, button, render, pairs } = await mount();
  const unpin = pinListViewport("kdg-nav-list", 312, 240, 26);
  const Observer = globalThis.ResizeObserver;
  globalThis.ResizeObserver = class extends Observer {
    override observe(target: Element) {
      if (target.classList.contains("kdg-panel")) Object.defineProperty(target, "clientWidth", { value: 1200 });
      super.observe(target);
    }
  };
  try {
    const teams = [{ id: "team", name: "Team", cwd: "/team" }];
    git.worktrees = async () => ({ ok: true, value: [] });
    git.remotes = async () => ({ ok: true, value: [{ name: "origin", url: null, push: null }] });
    await act(async () => instance.update({ ...panel, workspace: { ...panel.workspace, teams } }));
    await render(1);
    const file = button("Unstaged, Modified, notes");
    const remote = button("origin");
    let discover!: () => void;
    let finish!: () => void;
    git.discover = () => new Promise(resolve => {
      discover = () => resolve({ ok: true, value: { scope: "new", checkoutId: "team", head, linked: true, extent: "checkout" } });
    });
    git.remotes = () => new Promise(resolve => { finish = () => resolve({ ok: true, value: [] }); });
    git.snapshot = async scope => ({ ok: true, value: {
      scope, version: "next", head, changes: [], submodulesUnchecked: false,
      repository: { graphVersion: "v", refs: [], upstream: null, ahead: null, behind: null, resolved: [], operation: { kind: "none" } },
    } });
    git.graph = async (scope, version) => ({ ok: true, value: { scope, version, rows: [], next: null } });
    await act(async () => { button("Team").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    const overlay = present(host.querySelector(".kdg-switch"), "checkout overlay");
    expect(overlay.getAttribute("aria-hidden")).toBe("true");
    expect(host.querySelector(".kdg-panel[data-enter]")).toBeNull();
    expect(file.isConnected && file.closest("[inert]") !== null).toBe(true);
    await act(async () => file.click());
    expect(pairs).toHaveLength(0);
    await act(async () => discover());
    act(() => { vi.advanceTimersByTime(120); });
    expect(overlay.getAttribute("aria-hidden")).toBe("false");
    expect(remote.isConnected && remote.closest("[inert]") !== null).toBe(true);
    expect(host.textContent).not.toContain("Reading remotes");
    await act(async () => finish());
    expect(overlay.getAttribute("aria-hidden")).toBe("true");
    expect(host.querySelector(".kdg-panel[data-enter]")).not.toBeNull();
    expect(button("Team").closest("[inert]")).toBeNull();
    expect(remote.isConnected).toBe(false);
    await act(async () => { button("Workspace").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    expect(host.querySelector(".kdg-panel[data-enter]")).toBeNull();
    await act(async () => discover());
    await act(async () => finish());
    act(() => { vi.advanceTimersByTime(120); });
    expect(overlay.getAttribute("aria-hidden")).toBe("true");
    expect(host.querySelector(".kdg-panel[data-enter]")).not.toBeNull();
    await act(async () => { button("Team").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    await act(async () => instance.update({ place: "hidden" }));
    act(() => { vi.advanceTimersByTime(120); });
    expect(overlay.isConnected).toBe(false);
  } finally {
    vi.useRealTimers();
    globalThis.ResizeObserver = Observer;
    unpin();
  }
});

it("keeps the explicit mode and wrapping across files and a hidden panel", async () => {
  const { click, button, reopen } = await mount();
  await click("Unstaged, Modified, notes");
  await click("Split");
  await click("Wrap");
  await click("Close diff");
  await click("Staged, Modified, notes");
  expect(button("Split").getAttribute("aria-checked")).toBe("true");
  await reopen();
  expect(button("Split").getAttribute("aria-checked")).toBe("true");
  expect(button("Wrap").getAttribute("aria-pressed")).toBe("false");
});

it("resumes a working diff only while the matching checkout and snapshot still own the file", async () => {
  const { host, click, reopen, pairs, update, git } = await mount();
  await click("Unstaged, Modified, notes");
  await reopen();
  expect(host.querySelector(".kdg-preview")).not.toBeNull();
  expect(pairs).toHaveLength(2);
  update("new", [row]);
  await reopen();
  expect(host.querySelector(".kdg-preview")).toBeNull();
  await click("Unstaged, Modified, notes");
  git.discover = async () => ({ ok: true, value: { scope: "scope", checkoutId: "replacement", head, linked: false, extent: "checkout" } });
  await reopen();
  expect(host.querySelector(".kdg-preview")).toBeNull();
  expect(pairs).toHaveLength(3);
});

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

it("edits amend and signing through a background refresh without enabling publication", async () => {
  const { host, git, typeDraft, refresh, commit, commitRequirements } = await mount();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: false } });
  const choices = () => [...host.querySelectorAll<HTMLInputElement>(".kdg-options-row .kd-checkbox")];
  const toggle = async (index: number) => {
    const option = choices()[index];
    expect(option.disabled).toBe(false);
    await act(async () => option.click());
  };
  await typeDraft("Initial message");
  const snapshot = git.snapshot;
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  git.snapshot = async scope => { await pending; return snapshot(scope); };
  await refresh();
  await toggle(0);
  await toggle(1);
  await typeDraft("Changed subject\n\nDescription");
  expect(choices().map(box => box.checked)).toEqual([true, true]);
  expect(host.querySelector(".kdg-approval button")).toBeNull();
  await toggle(0);
  expect(choices().map(box => box.checked)).toEqual([false, true]);
  await act(async () => release());
  expect(choices().map(box => box.checked)).toEqual([false, true]);
  await toggle(0);
  await toggle(1);
  expect(choices().map(box => box.checked)).toEqual([true, false]);
  expect(host.querySelector("textarea")?.value).toBe("Changed subject\n\nDescription");
  expect(git.planCommit).not.toHaveBeenCalled();
  expect(commit).not.toHaveBeenCalled();
});

it("ignores an amendment prepared before the user changed signing", async () => {
  const { host, git, typeDraft, click, commitRequirements } = await mount();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: false } });
  let finish!: (value: Awaited<ReturnType<GitOperations["planCommit"]>>) => void;
  vi.mocked(git.planCommit).mockImplementation(() => new Promise(resolve => { finish = resolve; }));
  const [amend, sign] = host.querySelectorAll<HTMLInputElement>(".kdg-options-row input");
  await typeDraft("Updated");
  await act(async () => amend.click());
  await click("Review amendment");
  await act(async () => sign.click());
  await act(async () => finish({ ok: false, error: "unavailable" }));
  expect(host.querySelector(".kdg-approval [role=alert]")).toBeNull();
  expect(host.querySelector('.kdg-approval input[type="text"]')).not.toBeNull();
  expect(git.publishCommit).not.toHaveBeenCalled();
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

it("requires a fresh preview for a replaced staged blob with the same MM status", async () => {
  const { host, button, click, typeDraft, commit, commitRequirements, update, refresh, pairs } = await mount();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: false } });
  commit.mockResolvedValue({ ok: false, error: "commitIdentity" });
  await typeDraft("Keep my message");
  expect(button("Commit").disabled).toBe(false);
  update("replacement", [{ ...row, detail: { ...tracked, index: { ...stage, oid: "b".repeat(40) } } }], "replacement");
  await refresh();
  expect(host.querySelector("textarea")?.value).toBe("Keep my message");
  expect(host.textContent).toContain("Open Preview");
  expect(button("Commit").disabled).toBe(true);
  await click("Preview");
  expect(pairs[pairs.length - 1]?.version).toBe("replacement");
  expect(commit).not.toHaveBeenCalled();
  const event = await click("Commit");
  expect(commit).toHaveBeenCalledExactlyOnceWith("scope", "replacement", "Keep my message", event);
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

it("explains how to commit with OpenPGP when signing is required", async () => {
  const { host, button, typeDraft, commitRequirements } = await mount();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: true } });
  await typeDraft("Sign this");
  expect(host.querySelector(".kdg-requirements")?.textContent).toMatch(/if Git is configured for SSH.*OpenPGP.*terminal/i);
  expect(button("Commit").disabled).toBe(true);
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

async function reviewOptions(host: HTMLElement, label: string) {
  const picker = present(pickerNamed(label, host), label);
  await act(async () => picker.click());
  const menu = present(document.getElementById(picker.getAttribute("aria-controls") ?? ""), label);
  return [...menu.querySelectorAll<HTMLButtonElement>('[role="option"]')];
}

async function choose(host: HTMLElement, label: string, text: string) {
  const options = await reviewOptions(host, label);
  const choice = present(options.find(item => item.textContent?.startsWith(text)), text);
  await act(async () => choice.click());
}

it("switches private draft pages without composing against a hidden review", async () => {
  const { host, click, git } = await mount();
  const review = vi.mocked(git.review);
  const scope = { snapshot: "s", recipients: [], ok: true as const };
  const draft = (id: string) => ({
    message: { reviewUid: id, messageId: id }, threadId: id, round: 1, version: 1, anchor: null, body: id,
  });
  const recent = { ...scope, result: { kind: "drafts" as const, before: 4, items: [draft("recent")] } };
  review.mockResolvedValueOnce(recent)
    .mockResolvedValueOnce({ ...scope, result: { kind: "reviews", items: [], before: null } })
    .mockResolvedValueOnce({ ...scope, result: { kind: "drafts", before: null, items: [draft("earlier")] } })
    .mockResolvedValueOnce(recent);
  await click("Unstaged, Modified, notes");
  await click("Code review");
  await choose(host, "Review", "Private draft");
  expect(host.querySelector(".kdg-publish")?.textContent).toContain("recent");
  await click("Older drafts");
  expect(pickerNamed("Review", host)?.textContent).toBe("New review");
  expect(host.querySelector(".kdg-publish")).toBeNull();
  await choose(host, "Review", "Private draft");
  expect(host.querySelector(".kdg-publish")?.textContent).toContain("earlier");
  await click("Newer drafts");
  await choose(host, "Review", "Private draft");
  expect(host.querySelector(".kdg-publish")?.textContent).toContain("recent");
  await choose(host, "Review", "New review");
  expect(host.querySelector(".kdg-publish")).toBeNull();
});

it("checks a past publication in place and keeps retry available if the first request fails", async () => {
  const { host, click, git } = await mount();
  const review = vi.mocked(git.review);
  const scope = { snapshot: "s", recipients: [], ok: true as const };
  const summary = { current: { reviewUid: "uid", number: 2 }, number: 7, snapshot: "s" };
  const revision = {
    message: { reviewUid: "uid", messageId: "m" }, body: "Check this", threadId: "thread",
    round: 1, version: 1, anchor: null,
  };
  review.mockResolvedValueOnce({ ...scope, result: { kind: "drafts", before: null, items: [] } })
    .mockResolvedValueOnce({ ...scope, result: { kind: "reviews", items: [summary], before: null } })
    .mockResolvedValueOnce({ ...scope, result: {
      kind: "review", review: summary, assignment: null, next: null,
      items: { kind: "threads", rows: [{
        root: { author: { kind: "user" }, publicationId: "past", revision }, status: "open", version: 0,
        canMarkReady: false, canDecide: false, canResolve: false, canReopen: false,
      }] },
    } })
    .mockResolvedValueOnce({ ok: false, error: "unavailable" })
    .mockResolvedValueOnce({ ...scope, result: {
      kind: "deliveries", items: [{ recipient: { kind: "user" }, status: "delivered" }],
    } });
  await click("Unstaged, Modified, notes");
  await click("Code review");
  await choose(host, "Review", "Review #7 ");
  await click("Check delivery");
  const report = () => host.querySelector(".kdg-post [role=status]")?.textContent;
  expect(report()).toContain("Delivery status unavailable");
  await click("Check delivery");
  expect(report()).toContain("Delivered");
  expect(report()).not.toContain("unavailable");
  expect(review.mock.calls.slice(3).map(([, , action]) => action))
    .toEqual(Array(2).fill({ kind: "deliveries", publicationId: "past" }));
});

it("keeps a past reply and its round visible with the delivery report after Refresh closes the thread", async () => {
  const { host, click, git } = await mount();
  const review = vi.mocked(git.review);
  const scope = { snapshot: "s", recipients: [], ok: true as const };
  const summary = { current: { reviewUid: "uid", number: 2 }, number: 7, snapshot: "s" };
  const revision = {
    message: { reviewUid: "uid", messageId: "root" }, body: "Original", threadId: "thread",
    round: 1, version: 1, anchor: null,
  };
  const drafts = { ...scope, result: { kind: "drafts" as const, before: null, items: [] } };
  const catalog = { ...scope, result: { kind: "reviews" as const, before: null, items: [summary] } };
  const page = { kind: "review" as const, review: summary, assignment: null, next: null };
  const author = { kind: "user" as const };
  const threads = { ...scope, result: {
    ...page, items: { kind: "threads" as const, rows: [{
      root: { author, revision }, status: "open" as const, version: 0,
      canMarkReady: false, canDecide: false, canResolve: false, canReopen: false,
    }] },
  } };
  const receipts = { ...scope, result: {
    kind: "deliveries" as const, items: [{ recipient: author, status: "delivered" as const }],
  } };
  review.mockResolvedValueOnce(drafts).mockResolvedValueOnce(catalog).mockResolvedValueOnce(threads)
    .mockResolvedValueOnce({ ...scope, result: { ...page, items: { kind: "replies", rows: [{
      author, publicationId: "receipt-id", revision: {
        ...revision, message: { reviewUid: "uid", messageId: "reply-id" }, body: "Retry after a timeout",
      },
    }] } } })
    .mockResolvedValueOnce({ ...scope, result: { ...page, items: { kind: "decisions", rows: [] } } })
    .mockResolvedValueOnce(receipts)
    .mockResolvedValueOnce(drafts).mockResolvedValueOnce(catalog).mockResolvedValueOnce(threads)
    .mockResolvedValueOnce(receipts);
  await click("Unstaged, Modified, notes");
  await click("Code review");
  await choose(host, "Review", "Review #7 ");
  await click("Open thread · Open");
  await click("Check delivery");
  expect(host.querySelector(".kdg-post [role=status]")?.textContent).toContain("Delivered");
  const refresh = present([...host.querySelectorAll<HTMLButtonElement>(".kdg-review-bar button")]
    .find(button => button.textContent === "Refresh"), "refresh review");
  await act(async () => refresh.click());
  const report = host.querySelector(".kdg-review-body > [role=status]")?.textContent;
  expect(report).toContain("Reply · Round 1 · Retry after a timeout");
  expect(report).toContain("Delivered");
  expect(report).not.toContain("-id");
  expect(review.mock.calls[review.mock.calls.length - 1]?.[2]).toEqual({ kind: "deliveries", publicationId: "receipt-id" });
});

it("revokes a public assignment from an older catalog page with no changes or diff", async () => {
  const { host, click, button, git, pairs, update, refresh } = await mount();
  update("clean", []);
  await refresh();
  const access = vi.mocked(git.reviewAccess);
  const scope = { ok: true as const, recipients: [{ pane: "active", assignmentUuid: "other" }] };
  const current = { reviewUid: "older", number: 2 };
  const older = { current, number: 7, snapshot: "s" };
  const recent = { ...older, current: { ...current, reviewUid: "recent" }, number: 11 };
  access.mockResolvedValueOnce({ ...scope, result: { kind: "reviews", items: [recent], before: 11 } })
    .mockResolvedValueOnce({ ...scope, result: { kind: "reviews", items: [recent, older], before: null } })
    .mockResolvedValueOnce({ ...scope, result: {
      kind: "review", review: older, assignment: { assignmentUuid: "retired", epoch: "old" },
      items: { kind: "rounds", rows: [] }, next: null,
    } })
    .mockResolvedValueOnce({ ...scope, result: { kind: "assignment", assignment: { assignmentUuid: null, epoch: "new" } } });
  expect(access).not.toHaveBeenCalled();
  await click("Review access");
  await click("Earlier reviews");
  const options = await reviewOptions(host, "Public review");
  expect(options).toHaveLength(2);
  expect(document.activeElement).toBe(options[0]);
  await act(async () => {
    options[0].dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  });
  expect(document.activeElement).toBe(pickerNamed("Public review", host));
  await choose(host, "Public review", "Review #7 ");
  const panel = present(host.querySelector(".kdg-review-access"), "assignments");
  expect(panel.textContent).toContain("retired");
  expect(pickerNamed("Choose implementer", panel)).toBeNull();
  expect(panel.querySelector("textarea")).toBeNull();
  expect(panel.textContent).not.toContain("New review");
  await click("Revoke");
  expect(panel.textContent).toContain("Assignment revoked");
  expect(panel.textContent).not.toContain("Revoke");
  await click("Close review access");
  expect(panel.isConnected).toBe(false);
  expect(document.activeElement).toBe(button("Review access"));

  let resolve!: (value: Awaited<ReturnType<GitOperations["reviewAccess"]>>) => void;
  access.mockResolvedValueOnce({ ...scope, result: { kind: "reviews", items: [recent, older], before: null } })
    .mockImplementationOnce(() => new Promise(done => { resolve = done; }));
  await click("Review access");
  await choose(host, "Public review", "Review #7 ");
  const reopened = present(host.querySelector(".kdg-review-access"), "reopened assignments");
  expect(pickerNamed("Public review", host)?.disabled).toBe(true);
  expect(reopened.textContent).not.toContain("Assignment revoked");
  expect(reopened.textContent).not.toContain("No implementer assigned");
  await act(async () => resolve({ ...scope, result: {
    kind: "review", review: older, assignment: { assignmentUuid: null, epoch: "new" },
    items: { kind: "rounds", rows: [] }, next: null,
  } }));
  expect(reopened.querySelector('[role="status"]')?.textContent).toBe("No implementer assigned.");
  expect(reopened.textContent).not.toContain("Revoke");
  expect(access.mock.calls).toEqual([
    ["scope", { kind: "reviews" }],
    ["scope", { kind: "reviews", before: 11 }],
    ["scope", { kind: "review", reviewUid: "older", page: { kind: "rounds", after: 0 } }],
    ["scope", { kind: "assign", current, expectedEpoch: "old", assignmentUuid: null }],
    ["scope", { kind: "reviews" }],
    ["scope", { kind: "review", reviewUid: "older", page: { kind: "rounds", after: 0 } }],
  ]);
  expect(git.review).not.toHaveBeenCalled();
  expect(pairs).toEqual([]);
});

it("retires the public catalog on workspace replacement even when the scope key is reused", async () => {
  const { host, click, git, switchWorkspace } = await mount();
  let resolve!: (value: Awaited<ReturnType<GitOperations["reviewAccess"]>>) => void;
  const access = vi.mocked(git.reviewAccess)
    .mockImplementationOnce(() => new Promise(done => { resolve = done; }))
    .mockResolvedValueOnce({ ok: true, recipients: [], result: { kind: "reviews", items: [], before: null } });
  await click("Review access");
  await switchWorkspace();
  expect(host.querySelector(".kdg-review-access")).toBeNull();
  await click("Review access");
  await act(async () => resolve({ ok: true, recipients: [], result: {
    kind: "reviews", items: [{ current: { reviewUid: "old", number: 1 }, number: 55, snapshot: "s" }], before: null,
  } }));
  expect(host.textContent).toContain("No public reviews");
  expect(pickerNamed("Public review", host)?.disabled).toBe(true);
  expect(host.textContent).not.toContain("Review #55");
  expect(access).toHaveBeenCalledTimes(2);
});

it("keeps revocation available when the assigned agent is no longer in the checkout", async () => {
  const { host, click, button, git, pairs } = await mount();
  const review = vi.mocked(git.review);
  const scope = { snapshot: "s", recipients: [], ok: true as const };
  const current = { reviewUid: "uid", number: 2 };
  const summary = { current, number: 7, snapshot: "s" };
  review.mockResolvedValueOnce({ ...scope, result: { kind: "drafts", before: null, items: [] } })
    .mockResolvedValueOnce({ ...scope, result: { kind: "reviews", items: [summary], before: null } })
    .mockResolvedValueOnce({ ...scope, result: {
      kind: "review", review: summary, assignment: { assignmentUuid: "previous", epoch: "old" },
      items: { kind: "threads", rows: [] }, next: null,
    } })
    .mockResolvedValueOnce({ ...scope, result: { kind: "assignment", assignment: { assignmentUuid: null, epoch: "new" } } });
  await click("Unstaged, Modified, notes");
  await click("Code review");
  await choose(host, "Review", "Review #7 ");
  const revoke = button("Revoke");
  expect(pickerNamed("Choose implementer", host)).toBeNull();
  await click("Revoke");
  expect(review).toHaveBeenLastCalledWith(pairs[0], "s", {
    kind: "assign", current, assignmentUuid: null, expectedEpoch: "old",
  });
  expect(revoke.isConnected).toBe(false);
});

it("shares the assignment epoch between review access and an open comparison", async () => {
  const { host, click, git } = await mount([{ id: "p", name: "Code", agentType: "codex" }]);
  const current = { reviewUid: "uid", number: 2 };
  const summary = { current, snapshot: "s", number: 3 };
  const scope = { ok: true as const, snapshot: "s", recipients: [{ pane: "p", assignmentUuid: "seat" }] };
  const catalog = { ...scope, result: { kind: "reviews" as const, items: [summary], before: null } };
  const row = { kind: "review" as const, review: summary, assignment: null, next: null };
  const review = vi.mocked(git.review)
    .mockResolvedValueOnce({ ...scope, result: { kind: "drafts", before: null, items: [] } })
    .mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce({ ...scope, result: { ...row, items: { kind: "threads", rows: [] } } });
  for (const epoch of ["first", "last"]) {
    review.mockResolvedValueOnce({ ...scope, result: { kind: "assignment", assignment: { assignmentUuid: "seat", epoch } } });
  }
  const access = vi.mocked(git.reviewAccess).mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce({ ...scope, result: { ...row, items: { kind: "rounds", rows: [] } } })
    .mockResolvedValueOnce({ ...scope, result: { kind: "assignment", assignment: { assignmentUuid: null, epoch: "second" } } });
  await click("Unstaged, Modified, notes");
  await click("Code review");
  await choose(host, "Review", "Review #3 ");
  await click("Review access");
  await choose(host, "Public review", "Review #3 ");
  await choose(host, "Choose implementer", "Code · p");
  await click("Assign");
  const accessPanel = present(host.querySelector(".kdg-review-access"), "access panel");
  const revoke = present([...accessPanel.querySelectorAll("button")].find(b => b.textContent === "Revoke"), "catalog revoke");
  await act(async () => revoke.click());
  expect(access.mock.calls[access.mock.calls.length - 1]?.[1]).toEqual({ kind: "assign", current, assignmentUuid: null, expectedEpoch: "first" });
  await click("Close review access");
  expect(host.querySelector(".kdg-review-row strong + span")).toBeNull();
  await choose(host, "Choose implementer", "Code · p");
  await click("Assign");
  expect(review.mock.calls[review.mock.calls.length - 1]?.[2]).toEqual({ kind: "assign", current, assignmentUuid: "seat", expectedEpoch: "second" });
});

it("distinguishes equally named implementers across assignment, title change, reassignment and revocation", async () => {
  const panes = ["pane-1", "pane-2"].map(id => ({ id, agentType: "codex", name: "Codex" }));
  const { host, click, button, git, rename } = await mount(panes);
  const review = vi.mocked(git.review);
  const current = { reviewUid: "uid", number: 1 };
  const summary = { current, snapshot: "s", number: 3 };
  const scope = { ok: true as const, snapshot: "s",
    recipients: panes.map(({ id }, index) => ({ pane: id, assignmentUuid: "agent-" + index })) };
  review.mockResolvedValueOnce({ ...scope, result: { kind: "drafts", before: null, items: [] } })
    .mockResolvedValueOnce({ ...scope, result: { kind: "reviews", items: [summary], before: null } })
    .mockResolvedValueOnce({ ...scope, result: {
      kind: "review", review: summary, assignment: null, items: { kind: "threads", rows: [] }, next: null,
    } });
  for (const [index, assignmentUuid] of ["agent-1", "agent-0", null].entries()) {
    review.mockResolvedValueOnce({ ...scope, result: { kind: "assignment", assignment: { assignmentUuid, epoch: String(index) } } });
  }
  await click("Unstaged, Modified, notes");
  await click("Code review");
  await choose(host, "Review", "Review #3 ");
  await choose(host, "Choose implementer", "Codex · pane-2");
  await choose(host, "Choose implementer", "Choose agent");
  expect(button("Assign").disabled).toBe(true);
  await choose(host, "Choose implementer", "Codex · pane-2");
  await click("Assign");
  const assigned = () => host.querySelector(".kdg-review-row strong + span")?.textContent;
  expect(assigned()).toBe("Codex · pane-2");
  await rename([panes[0], { ...panes[1], name: "Reviewer" }]);
  expect(assigned()).toBe("Reviewer · pane-2");
  await choose(host, "Choose implementer", "Codex · pane-1");
  await click("Reassign");
  expect(assigned()).toBe("Codex · pane-1");
  await click("Revoke");
  expect((await reviewOptions(host, "Choose implementer")).slice(1).map(item => item.textContent))
    .toEqual(["Codex · pane-1", "Reviewer · pane-2"]);
  expect(review.mock.calls.slice(-3).map(([, , action]) => action)).toEqual([
    { kind: "assign", current, assignmentUuid: "agent-1", expectedEpoch: null },
    { kind: "assign", current, assignmentUuid: "agent-0", expectedEpoch: "0" },
    { kind: "assign", current, assignmentUuid: null, expectedEpoch: "1" },
  ]);
});

it("keeps only the unsent text when the diff refreshes, moves to staged or hides", async () => {
  const { host, click, button, git, update, refresh, reopen, writeText, switchWorkspace } = await mount();
  const review = vi.mocked(git.review);
  review.mockImplementation(async (file, _, action) => ({
    ok: true as const, snapshot: file.version, recipients: [],
    result: action.kind === "list" ? { kind: "drafts" as const, before: null, items: [] }
      : { kind: "reviews" as const, items: [], before: null },
  }));
  await click("Unstaged, Modified, notes");
  await click("Split");
  await click("Comment on before line 1");
  const input = "Consider `trim()`\nfor both cases";
  await act(async () => {
    const field = present(host.querySelector("textarea[aria-label=Comment]"), "editor");
    const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
    set.call(field, input);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  update("next", [row, { ...row, path: "other" }]);
  await refresh();
  await click("Code review");
  const recovered = () => host.querySelector(".kdg-review .kdg-quote pre")?.textContent;
  expect(recovered()).toBe(input);
  expect(host.querySelector("textarea[aria-label=Comment]")).toBeNull();
  expect(button("Comment on before line 1").getAttribute("aria-pressed")).toBe("false");
  await click("Staged, Modified, notes");
  await click("Code review");
  expect(recovered()).toBe(input);
  await reopen();
  await click("Unstaged, Modified, notes");
  await click("Code review");
  await click("Copy text");
  expect(writeText).toHaveBeenCalledExactlyOnceWith(input);
  expect(recovered()).toBe(input);
  expect(review.mock.calls.every(([, , a]) => a.kind === "list" || a.kind === "reviews")).toBe(true);
  await switchWorkspace();
  await click("Unstaged, Modified, notes");
  await click("Code review");
  expect(recovered()).toBeUndefined();
});

it("comments on either split side without staging lines or moving the diff", async () => {
  const { host, click, button, git, pairs, changeIndex } = await mount();
  const review = vi.mocked(git.review);
  const scope = { snapshot: "s", recipients: [], ok: true } as const;
  review.mockResolvedValueOnce({ ...scope, recipients: [], result: { kind: "drafts", before: null, items: [] } })
    .mockResolvedValueOnce({ ...scope, recipients: [], result: { kind: "reviews", items: [], before: null } })
    .mockResolvedValueOnce({ ...scope, recipients: [], result: { kind: "draft", draft: {
      message: { reviewUid: "uid", messageId: "draft" }, body: "Check this", threadId: "thread",
      round: 1, version: 1, anchor: null,
    } } });
  await click("Unstaged, Modified, notes");
  await click("Split");
  expect(review).not.toHaveBeenCalled();
  const scroll = present(host.querySelector(".kdg-comparison-scroll"), "scroll");
  scroll.scrollTop = 20;
  await click("Comment on before line 1");
  expect(button("Comment on before line 1").getAttribute("aria-pressed")).toBe("true");
  await click("Comment on after line 1");
  await act(async () => {
    button("Comment on after line 3").dispatchEvent(new KeyboardEvent("keydown", {
      key: "Enter", shiftKey: true, bubbles: true, cancelable: true,
    }));
  });
  expect(button("Comment on before line 1").getAttribute("aria-pressed")).toBe("false");
  expect(button("Comment on after line 2").getAttribute("aria-pressed")).toBe("true");
  const field = present(host.querySelector("textarea[aria-label=Comment]"), "editor");
  await act(async () => {
    const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
    set.call(field, "Check this");
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await click("Preview");
  expect(host.querySelector(".kd-md-rendered")?.textContent).toContain("Check this");
  await click("Save draft");
  expect(review).toHaveBeenLastCalledWith(pairs[0], "s", expect.objectContaining({
    kind: "create", side: "after", first: 0, end: 3, body: "Check this",
  }));
  expect(button("Publish selected (1)").disabled).toBe(false);
  await click("Close review");
  expect(host.querySelector(".kdg-review")).toBeNull();
  expect(host.querySelector(".kdg-comparison-scroll")).toBe(scroll);
  expect(scroll.scrollTop).toBe(20);
  expect(document.activeElement).toBe(button("Code review"));
  expect(changeIndex).not.toHaveBeenCalled();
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
  await act(async () => {
    present([...host.querySelectorAll<HTMLButtonElement>(".kdg-line-tools button")]
      .find(button => button.textContent === "Review"), "Review previous selection").click();
  });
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
  await act(async () => {
    present([...host.querySelectorAll<HTMLButtonElement>(".kdg-line-tools button")]
      .find(button => button.textContent === "Review"), "Review previous selection").click();
  });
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
  await click("Unstaged, Modified, other");
  expect(button("File").getAttribute("aria-checked")).toBe("true");
});

it("blocks old coordinates when only the mode changes and drops them on a switch of side", async () => {
  const { host, click, update, refresh, changeIndex } = await mount();
  await click("Unstaged, Modified, notes");
  await click("Added line 1");
  update("mode", [{ ...row, detail: { ...tracked, worktreeMode: 0o100755 } }]);
  await refresh();
  await act(async () => {
    present([...host.querySelectorAll<HTMLButtonElement>(".kdg-line-tools button")]
      .find(button => button.textContent === "Review"), "Review previous selection").click();
  });
  expect(host.querySelector(".kdg-line-pick, .kdg-line-apply")).toBeNull();
  await click("Staged, Modified, notes");
  expect(host.querySelector(".kdg-line-tools")).toBeNull();
  expect(changeIndex).not.toHaveBeenCalled();
});

function option(host: HTMLElement, label: string) {
  const field = [...host.querySelectorAll<HTMLInputElement>('.kdg-choice input')]
    .find(input => input.parentElement?.textContent?.trim() === label);
  return act(async () => present(field, label).click());
}

const publicLine = "ssh-ed25519 " + "A".repeat(68);
const plan = {
  scope: "scope", version: "first", token: "approval", tree: "b".repeat(40),
  fingerprint: "SHA256:approved", amend: null,
};

async function pasteKey(host: HTMLElement, text: string) {
  const field = present(host.querySelector<HTMLInputElement>('.kdg-approval input[type="text"]'), "public key");
  const event = new Event("paste", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", { value: { getData: () => text } });
  await act(async () => { field.dispatchEvent(event); });
  expect(event.defaultPrevented).toBe(true);
  expect(field.value).toBe("");
}

it("allows a message-only amendment and rechecks consent for the exact published merge", async () => {
  const { host, click, typeDraft, git, update, refresh, button, commitRequirements } = await mount();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: false } });
  update("empty", []);
  await refresh();
  await typeDraft("New message");
  expect(commitRequirements).not.toHaveBeenCalled();
  await option(host, "Amend last commit");
  const amend = { replaced: head.oid, parents: ["e".repeat(40), "f".repeat(40)], published: true };
  vi.mocked(git.planCommit).mockResolvedValue({ ok: true, value: { ...plan, version: "empty", amend, fingerprint: null } });
  await click("Review amendment");
  expect(git.planCommit).toHaveBeenCalledWith("scope", "empty", "New message", true, null);
  for (const id of [head.oid, ...amend.parents, plan.tree]) expect(host.textContent).toContain(id);
  expect(host.textContent).toContain("published history");
  expect(button("Amend commit").disabled).toBe(true);
  await option(host, "Replace this commit");
  await typeDraft("Revised");
  expect(host.querySelector("[data-git-plan]")).toBeNull();
  await click("Review amendment");
  expect(button("Amend commit").disabled).toBe(true);
  await option(host, "Replace this commit");
  vi.mocked(git.publishCommit).mockResolvedValue({ ok: true, value: { kind: "committed", oid: "a".repeat(40) } });
  const clickEvent = await click("Amend commit");
  expect(git.publishCommit).toHaveBeenCalledExactlyOnceWith("scope", "approval", clickEvent);
  expect(host.querySelector("textarea")?.value).toBe("");
  expect(git.commit).not.toHaveBeenCalled();
});

it("signs only after explicit paste and fingerprint approval, with no unsigned retry", async () => {
  const { host, typeDraft, git, click, button, commitRequirements } = await mount();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: true } });
  await typeDraft("Signed changes");
  expect(button("Commit").disabled).toBe(true);
  await option(host, "Sign with SSH");
  await pasteKey(host, "-----BEGIN OPENSSH PRIVATE KEY-----");
  await pasteKey(host, publicLine + "\nsecond line");
  expect(git.planCommit).not.toHaveBeenCalled();
  vi.mocked(git.planCommit).mockResolvedValueOnce({ ok: false, error: "commitSigning" })
    .mockResolvedValue({ ok: true, value: plan });
  await pasteKey(host, publicLine + " comment\n");
  expect(git.planCommit).toHaveBeenCalledExactlyOnceWith("scope", "first", "Signed changes", false, publicLine);
  expect(host.textContent).toContain("SSH agent");
  expect(host.querySelector("textarea")?.value).toBe("Signed changes");
  await pasteKey(host, publicLine);
  expect(host.textContent).toContain(plan.fingerprint);
  expect(host.textContent).not.toContain(publicLine);
  expect(button("Sign and commit").disabled).toBe(true);
  await option(host, "Sign with this key");
  vi.mocked(git.publishCommit).mockResolvedValue({ ok: true, value: { kind: "committed", oid: head.oid } });
  const clickEvent = await click("Sign and commit");
  expect(git.publishCommit).toHaveBeenCalledExactlyOnceWith("scope", "approval", clickEvent);
  expect(git.commit).not.toHaveBeenCalled();
  expect(host.querySelector("textarea")?.value).toBe("");
});

it("requests cancellation once and keeps the signed amendment draft until publication answers", async () => {
  const { host, typeDraft, git, click, button, commitRequirements } = await mount();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: false } });
  await typeDraft("Hold onto this");
  await option(host, "Sign with SSH");
  await option(host, "Amend last commit");
  vi.mocked(git.planCommit).mockResolvedValue({ ok: true, value: {
    ...plan, amend: { replaced: head.oid, parents: [], published: false },
  } });
  await pasteKey(host, publicLine);
  expect(host.textContent).toContain("Root commit");
  await option(host, "Replace this commit");
  expect(button("Sign and amend").disabled).toBe(true);
  await option(host, "Sign with this key");
  let finish!: (value: Awaited<ReturnType<GitOperations["publishCommit"]>>) => void;
  vi.mocked(git.publishCommit).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  await click("Sign and amend");
  await click("Cancel commit");
  expect(git.cancelCommit).toHaveBeenCalledExactlyOnceWith("scope", plan.token);
  expect(button("Cancelling…").disabled).toBe(true);
  await act(async () => finish({ ok: false, error: "commitCancelled" }));
  expect(host.textContent).toContain("Commit cancelled");
  expect(host.querySelector("textarea")?.value).toBe("Hold onto this");
  expect(host.querySelector("[data-git-commit]")).toBeNull();
  expect(git.commit).not.toHaveBeenCalled();
});

it("rejects a mismatched HEAD or missing signature without offering an unsigned fallback", async () => {
  const { host, typeDraft, git, commitRequirements } = await mount();
  commitRequirements.mockResolvedValue({ ok: true, value: { hooks: false, signing: false } });
  await typeDraft("Approved only for this HEAD");
  await option(host, "Amend last commit");
  await option(host, "Sign with SSH");
  vi.mocked(git.planCommit).mockResolvedValueOnce({ ok: true, value: {
    ...plan, amend: { replaced: "e".repeat(40), parents: [], published: false },
  } }).mockResolvedValueOnce({ ok: true, value: {
    ...plan, fingerprint: null, amend: { replaced: head.oid, parents: [], published: false },
  } });
  for (let i = 0; i < 2; i++) {
    await pasteKey(host, publicLine);
    expect(host.querySelector("[data-git-plan], [data-git-commit]")).toBeNull();
    expect(host.querySelector('[role="alert"]')?.textContent).toContain("out of date");
  }
  expect(git.publishCommit).not.toHaveBeenCalled();
  expect(git.commit).not.toHaveBeenCalled();
});
