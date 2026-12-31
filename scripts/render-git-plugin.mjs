import assert from "node:assert/strict";
import { isRecord } from "./lib/guards.mjs";

// What the DOM realm hands back is module namespaces from vm: nothing types
// them, so each one is checked for the members this step calls before use.
/** @typedef {import("happy-dom").Window} Window */
/** @typedef {{ activate(context: object): void | Promise<void>, deactivate?(): void | Promise<void> }} PluginEntry */
/** @typedef {import("@keepdeck/plugin-api").GitOperations} GitOperations */
/** @typedef {{ Component: unknown, update(facts: object): void, dispose(): void }} ViewInstance */
/** @typedef {{ id: string, create(facts: object): ViewInstance }} ViewContribution */
/** @typedef {{ createElement(type: unknown, props: object): unknown }} ReactBridge */
/** @typedef {{ flushSync(callback: () => void): void }} ReactDomBridge */
/** @typedef {{ render(node: unknown): void, unmount(): void }} Root */
/** @typedef {{ onUncaughtError(error: unknown): void, onRecoverableError(error: unknown): void }} RootOptions */
/** @typedef {{ createRoot(host: Element, options: RootOptions): Root }} ReactDomClientBridge */
/** @typedef {{ installResizeObserver(): void, pinListViewport(list: string, height: number, width?: number, rowHeight?: number): () => void }} Geometry */

/**
 * @param {unknown} value
 * @param {string[]} members
 * @returns {boolean}
 */
function hasFunctions(value, members) {
  return isRecord(value) && members.every((name) => typeof value[name] === "function");
}

/** @type {(value: unknown) => value is PluginEntry} */
const isPluginEntry = (value) => isRecord(value) && typeof value.activate === "function"
  && (value.deactivate === undefined || typeof value.deactivate === "function");
/** @type {(value: unknown) => value is ReactBridge} */
const isReactBridge = (value) => hasFunctions(value, ["createElement"]);
/** @type {(value: unknown) => value is ReactDomBridge} */
const isReactDomBridge = (value) => hasFunctions(value, ["flushSync"]);
/** @type {(value: unknown) => value is ReactDomClientBridge} */
const isReactDomClientBridge = (value) => hasFunctions(value, ["createRoot"]);
/** @type {(value: unknown) => value is Geometry} */
const isGeometry = (value) => hasFunctions(value, ["installResizeObserver", "pinListViewport"]);

/**
 * @template T
 * @param {string} name
 * @param {unknown} value
 * @param {(value: unknown) => value is T} guard
 * @returns {T}
 */
function expectPort(name, value, guard) {
  if (!guard(value)) throw new Error(`${name}: not the shape the render check calls`);
  return value;
}

// Each discovery owns its wait until a notice or close. Only the working
// tree changes on refresh, so the first history walk stays valid.
function gitHost() {
  const calls = { discover: 0, snapshot: 0, graph: 0, compare: 0, close: 0 };
  /** @type {import("@keepdeck/plugin-api").GitHead} */
  const head = { kind: "branch", branch: "main", oid: "a1".repeat(20) };
  const paths = ["src/browser-check.txt", "src/second.txt"];
  const stage = { mode: 0o100644, oid: "b2".repeat(20) };
  const graphVersion = "fixed-tips";
  const localBranch = "refs/heads/main";
  const trackingBranch = "refs/remotes/origin/main";
  const remote = { name: "origin", url: "https://example.invalid/repo.git", push: null };
  const tip = { oid: head.oid, commit: head.oid, symbolic: null, upstream: null };
  /** @type {string | undefined} */
  let active;
  /** @type {((changed: boolean) => void) | undefined} */
  let pending;
  let clean = false;
  /** @type {Pick<GitOperations, "discover" | "snapshot" | "graph" | "branchSummary" | "syncOptions" | "worktrees" | "remotes" | "waitForChange" | "compareLocal" | "close">} */
  const service = {
    async discover(workspace) {
      assert.equal(workspace.id, "ws-build");
      assert.equal(active, undefined);
      active = "scope-" + ++calls.discover;
      return { ok: true, value: { scope: active, extent: "checkout", head, linked: false } };
    },
    async snapshot(scope) {
      assert.equal(scope, active);
      return { ok: true, value: {
        scope, version: "status-" + ++calls.snapshot, head, submodulesUnchecked: false,
        repository: {
          graphVersion, upstream: "origin/main", ahead: 0, behind: 0, resolved: [], operation: { kind: "none" },
          refs: [
            { ...tip, name: localBranch, upstream: trackingBranch },
            { ...tip, name: trackingBranch },
            { ...tip, name: "refs/remotes/origin/HEAD", symbolic: trackingBranch },
          ],
        },
        changes: clean ? [] : paths.map(path => ({
          path, staged: ".", unstaged: "M",
          detail: { kind: "tracked", head: stage, index: stage, sub: "N...", worktreeMode: stage.mode, movement: null },
        })),
      } };
    },
    async worktrees(scope) {
      assert.equal(scope, active);
      return { ok: true, value: [] };
    },
    async remotes(scope) {
      assert.equal(scope, active);
      return { ok: true, value: [remote] };
    },
    async syncOptions(scope, version, preferences) {
      assert.equal(scope, active);
      assert.equal(version, "status-" + calls.snapshot);
      assert.equal(preferences.remote, null);
      assert.equal(preferences.pull, "ffOnly");
      assert.equal(preferences.access.length, 0);
      /** @type {Omit<import("@keepdeck/plugin-api").GitSyncOption, "intentId" | "reference">} */
      const option = { remote: remote.name, address: remote.url, access: "anonymous", primary: true, reason: null };
      return { ok: true, value: {
        scope, version,
        fetch: [{ ...option, intentId: scope + "/" + version + "/fetch", reference: null }],
        pull: [{ ...option, intentId: scope + "/" + version + "/pull", reference: localBranch }],
        push: [{ ...option, intentId: scope + "/" + version + "/push", reference: localBranch }],
        fetchAll: null,
      } };
    },
    async branchSummary(scope, version, target) {
      assert.equal(scope, active);
      assert.equal(version, graphVersion);
      assert.equal(target.head, head.oid);
      assert.equal(target.base.kind, "ref");
      assert.equal(target.base.name, trackingBranch);
      assert.equal(target.base.oid, head.oid);
      return { ok: true, value: {
        scope, version, target, headOnly: 0, baseOnly: 0, mergeBase: { kind: "unique", oid: head.oid }, shallow: false,
      } };
    },
    async graph(scope, version) {
      calls.graph++;
      assert.equal(scope, active);
      assert.equal(version, graphVersion);
      return { ok: true, value: {
        scope, version, next: null, rows: [{
          oid: head.oid, parents: [], author: "Author", timestamp: 1_760_000_000,
          subject: "Render a built plugin", authorTruncated: false, subjectTruncated: false,
        }],
      } };
    },
    async compareLocal(scope, version, index, view) {
      calls.compare++;
      assert.equal(scope, active);
      assert.equal(version, "status-" + calls.snapshot);
      const path = paths[index];
      assert.ok(path);
      assert.equal(view.kind, "working");
      return { ok: true, value: {
        scope, version,
        before: { path, ...stage, content: { kind: "text", text: "previous " + path + "\n" } },
        after: { path, mode: stage.mode, oid: null, content: { kind: "text", text: "updated " + path + "\n" } },
        edits: [{ before: 0, removed: 1, after: 0, added: 1 }],
      } };
    },
    waitForChange(scope) {
      assert.equal(scope, active);
      assert.equal(pending, undefined);
      return new Promise(resolve => {
        pending = changed => resolve(changed ? { ok: true, value: "changed" } : { ok: false, error: "revoked" });
      });
    },
    close(scope) {
      assert.equal(scope, active);
      calls.close++;
      active = undefined;
      pending?.(false);
      pending = undefined;
    },
  };
  return {
    service, calls, paths,
    watching: () => pending !== undefined,
    refresh() {
      clean = true;
      assert.ok(pending);
      pending(true);
      pending = undefined;
    },
  };
}

// The render step of scripts/check-plugin-bundles.mjs, the last step of
// `pnpm build`. The REAL bundled entry activates against fake host ports.
// React, its DOM renderer, the tab and the virtualizer all execute inside the
// browser realm.
/**
 * @param {object} realm
 * @param {Window} realm.window
 * @param {unknown} realm.plugin the plugin's default export
 * @param {unknown} realm.react the react bridge's namespace
 * @param {unknown} realm.reactDom the react-dom bridge's namespace
 * @param {unknown} realm.reactDomClient the react-dom/client bridge's namespace
 * @param {unknown} realm.geometry the UI kit's virtual-geometry test support namespace
 */
export async function checkGitRender(realm) {
  const { window } = realm;
  const plugin = expectPort("plugin", realm.plugin, isPluginEntry);
  const react = expectPort("react", realm.react, isReactBridge);
  const reactDom = expectPort("react-dom", realm.reactDom, isReactDomBridge);
  const reactDomClient = expectPort("react-dom/client", realm.reactDomClient, isReactDomClientBridge);
  const geometry = expectPort("geometry", realm.geometry, isGeometry);
  /** @type {unknown[]} */
  const errors = [];
  // Assigned from the fake ports below, once the plugin has run.
  /** @type {ViewContribution | undefined} */
  let tab;
  /** @type {ViewInstance | undefined} */
  let view;
  const git = gitHost();
  const workspace = {
    id: "ws-build", instance: "instance-build", name: "Build test",
    cwd: "/repo", teams: [], panes: [],
  };
  const context = {
    ui: {
      /** @param {ViewContribution} value */
      registerView(value) { tab = value; },
    },
    services: { gitOperations: git.service, clipboard: { async writeText() {} } },
    log: { warn: (/** @type {string} */ message) => errors.push(new Error(message)) },
  };
  geometry.installResizeObserver();
  const restoreWorking = geometry.pinListViewport("kdg-working", 300, 360, 28);
  const restoreGraph = geometry.pinListViewport("kdg-commits", 204, 640, 34);
  const restoreDiff = geometry.pinListViewport("kdg-comparison-scroll", 300, 640, 20);
  const host = window.document.createElement("div");
  window.document.body.appendChild(host);
  const root = reactDomClient.createRoot(host, {
    onUncaughtError: (error) => errors.push(error),
    onRecoverableError: (error) => errors.push(error),
  });
  const settle = async () => {
    await window.happyDOM.waitUntilComplete();
    if (errors.length) throw errors[0];
  };
  try {
    await plugin.activate(context);
    assert.ok(tab);
    assert.equal(tab.id, "git");
    assert.deepEqual(git.calls, { discover: 0, snapshot: 0, graph: 0, compare: 0, close: 0 });
    const facts = { place: "panel", interactive: true, workspace, selectedPaneId: null };
    view = tab.create(facts);
    const { Component } = view;
    reactDom.flushSync(() => root.render(react.createElement(Component, {})));
    await settle();
    const checkGraph = () => {
      const row = host.querySelector(".kdg-commits .kdg-commit");
      assert.equal(row?.querySelector(".kdg-subject")?.textContent, "Render a built plugin", host.textContent);
      assert.ok(row?.querySelector("svg circle"));
      assert.equal(host.querySelector(".kdg-branch-counter")?.getAttribute("aria-label"), "0 commits not on origin/main");
      assert.equal(host.querySelector('button[aria-label="Fetch"]')?.getAttribute("data-git-sync"),
        `scope-${git.calls.discover}/status-${git.calls.snapshot}/fetch`);
    };
    checkGraph();
    assert.equal(git.watching(), true);
    assert.deepEqual(git.calls, { discover: 1, snapshot: 1, graph: 1, compare: 0, close: 0 });

    /** @param {string} name */
    const button = (name) => {
      const element = host.querySelector(`button[aria-label="${name}"]`);
      assert.ok(element instanceof window.HTMLButtonElement, name);
      return element;
    };
    /** @param {number} index */
    const checkFile = (index) => {
      const current = host.querySelectorAll('.kdg-working .kdg-change[aria-current="true"]');
      assert.equal(current.length, 1, host.textContent);
      const path = git.paths[index];
      assert.equal(current[0].querySelector(".kdg-path")?.textContent, path);
      assert.ok(!current[0].closest('[inert], [hidden], [aria-hidden="true"]'), "The current file must stay accessible");
      const diff = host.querySelector(".kdg-comparison-scroll");
      assert.equal(diff?.querySelector('[data-side="before"]')?.textContent, "previous " + path, host.textContent);
      assert.equal(diff?.querySelector('[data-side="after"]')?.textContent, "updated " + path, host.textContent);
      assert.equal(button("Previous file").disabled, index === 0);
      assert.equal(button("Next file").disabled, index === git.paths.length - 1);
    };
    const change = host.querySelector(".kdg-working .kdg-change");
    assert.ok(change instanceof window.HTMLButtonElement, host.textContent);
    assert.equal(change.querySelector(".kdg-path")?.textContent, git.paths[0]);
    change.click();
    await settle();
    checkFile(0);
    button("Next file").click();
    await settle();
    checkFile(1);
    button("Previous file").click();
    await settle();
    checkFile(0);
    button("Close diff").click();
    await settle();
    assert.ok(!host.querySelector(".kdg-preview"), "Close diff must dismiss the comparison");
    assert.ok(window.document.activeElement === change, "Close diff must return focus to the file");

    git.refresh();
    await settle();
    assert.ok(!host.querySelector(".kdg-change"), "Refresh must remove the old change");
    assert.ok(host.textContent.includes("Working tree clean"), host.textContent);
    assert.equal(git.watching(), true);
    assert.deepEqual(git.calls, { discover: 1, snapshot: 2, graph: 1, compare: 3, close: 0 });
    checkGraph();

    view.update({ place: "hidden" });
    await settle();
    assert.equal(git.calls.close, 1);
    assert.equal(git.watching(), false);
    assert.equal(host.textContent, "");
    view.update(facts);
    await settle();
    assert.equal(git.watching(), true);
    assert.deepEqual(git.calls, { discover: 2, snapshot: 3, graph: 2, compare: 3, close: 1 });
    checkGraph();
  } finally {
    root.unmount();
    view?.dispose();
    await plugin.deactivate?.();
    restoreDiff();
    restoreGraph();
    restoreWorking();
    host.remove();
  }
  assert.equal(git.calls.close, 2);
  assert.equal(git.watching(), false);
}
