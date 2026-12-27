import { act, createElement, Fragment } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, vi } from "vitest";
import type {
  GitBlob,
  GitBranches,
  GitChangedFile,
  GitHistory,
  GitStatus,
  ViewInstance,
  WorkspaceSnapshot,
} from "@keepdeck/plugin-api";
import {
  installResizeObserver,
  pinListViewport,
} from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { setRuntime, type GitPorts } from "../runtime";
import { takePeekRequest } from "../peekRequests";
import { createGitView } from "./GitTab";
import { GitDiffOverlay } from "./GitDiffOverlay";
import { present } from "@keepdeck/plugin-api/testing";

/**
 * Shared rig for the Git plugin's component tests: a fake git service, a
 * plugin context around it, and a mounted tab + resident overlay.
 *
 * The tab and the overlay mount as SIBLINGS — the shape the host puts them in
 * (the dock panel and `PluginOverlays` are siblings in the composition root).
 * Anything asserting on a peek is therefore exercising the real path: the tab
 * publishes a request, the resident overlay renders the diff.
 */

export const workspace: WorkspaceSnapshot = {
  id: "ws-1",
  instance: "instance-1",
  name: "app",
  cwd: "/repo",
  teams: [{ id: "team-1", name: "api", cwd: "/wt/one", branch: "kd/app/1" }],
  panes: [
    {
      id: "p1",
      name: "agent 1",
      cwd: "/wt/one",
      branch: "kd/app/1",
      agentType: "claude",
      team: "team-1",
    },
  ],
};

export const cleanStatus = (over: Partial<GitStatus> = {}): GitStatus => ({
  branch: "main",
  detached: false,
  oid: "abc1234def",
  upstream: null,
  ahead: null,
  behind: null,
  entries: [],
  ...over,
});

/** A fake git service keyed by repo path — enough to drive the tab end to end. */
export function makeGit() {
  const statuses = new Map<string, GitStatus>();
  const histories = new Map<string, GitHistory>();
  const branchLists = new Map<string, GitBranches>();
  const changed = new Map<string, GitChangedFile[]>();
  const watchers = new Map<string, Set<() => void>>();
  return {
    statuses,
    histories,
    branchLists,
    changed, // keyed `${from}..${to ?? ""}`
    status: vi.fn(async (repo: string) => {
      const st = statuses.get(repo);
      if (!st) throw new Error(`not a git repository: ${repo}`);
      return st;
    }),
    history: vi.fn(async (repo: string, opts?: { limit?: number }) => {
      const h = histories.get(repo);
      if (!h) throw new Error(`no history for: ${repo}`);
      // The real backend windows the log by the asked limit.
      return { ...h, commits: h.commits.slice(0, opts?.limit ?? 50) };
    }),
    changedFiles: vi.fn(
      async (_repo: string, from: string, to?: string) =>
        changed.get(`${from}..${to ?? ""}`) ?? [],
    ),
    branches: vi.fn(
      async (repo: string) =>
        branchLists.get(repo) ?? { current: "main", branches: ["main"] },
    ),
    diffFile: vi.fn(async () => ({
      text: "@@ -1 +1 @@\n-hello\n+goodbye\n",
      truncated: false,
    })),
    // No stored side unless a test gives one: the peek highlights per hunk.
    fileAt: vi.fn(async (): Promise<GitBlob | null> => null),
    watch: vi.fn((repo: string, onChange: () => void) => {
      let set = watchers.get(repo);
      if (!set) {
        set = new Set();
        watchers.set(repo, set);
      }
      set.add(onChange);
      return { ready: Promise.resolve(), dispose: () => void present(set, "the set").delete(onChange) };
    }),
    /** Simulate the backend's repo-changed event. */
    fireChange: (repo: string) => watchers.get(repo)?.forEach((cb) => cb()),
    watcherCount: (repo: string) => watchers.get(repo)?.size ?? 0,
  };
}

export function makeCtx(git: ReturnType<typeof makeGit>): GitPorts {
  return {
    // The tab remembers its open sections per workspace; an empty slot here
    // means the defaults, and writes are accepted and forgotten.
    storage: {
      workspace: () => ({
        get: vi.fn(async () => undefined),
        set: vi.fn(async () => {}),
        delete: vi.fn(async () => {}),
      }),
    },
    // The resident diff overlay tells the host when its peek covers the
    // deck; the fake takes the word and does nothing with it.
    ui: {
      registerView: vi.fn(() => ({ dispose: vi.fn() })),
      registerOverlay: vi.fn(() => ({ dispose: vi.fn() })),
      setOverlayCovers: vi.fn(),
    },
    // The resident diff overlay subscribes to these to drop a diff whose
    // workspace the user has left; nothing here fires them.
    events: {
      onPaneSelected: () => ({ dispose: vi.fn() }),
      onWorkspaceClosed: () => ({ dispose: vi.fn() }),
      onDeckChanged: () => ({ dispose: vi.fn() }),
    },
    services: {
      git: {
        status: git.status,
        diffFile: git.diffFile,
        fileAt: git.fileAt,
        history: git.history,
        branches: git.branches,
        changedFiles: git.changedFiles,
        watch: git.watch,
      },
      fs: {
        readFile: vi.fn(async (path: string) => ({
          path,
          text: "brand new\n",
          isBinary: false,
          size: 10,
          truncated: false,
          readBytes: 10,
        })),
      },
    },
    log: { info: vi.fn(), warn: vi.fn(), error: vi.fn() },
  };
}

export interface GitHarness {
  /** The mount point of the CURRENT test — read it per use, not once. */
  readonly host: HTMLDivElement;
  /** Tab + resident overlay, the way the host mounts them. `ws` overrides
   * the shared workspace fixture for a test about another deck. */
  render(selectedPaneId?: string | null, ws?: WorkspaceSnapshot): Promise<void>;
  /** The tab alone, with no consumer for what it opens. */
  renderTabOnly(selectedPaneId?: string | null): Promise<void>;
  viewport(height: number): void;
  /** Hide the list and optionally detach its renderer while leaving the overlay mounted. */
  hide(detach?: boolean): Promise<void>;
  /** Flush the debounce timer AND the reads it schedules. */
  settle(ms: number): Promise<void>;
}

/** Register the mount/teardown hooks for a test file and hand back its rig.
 * Call once at the top level of the file. */
export function mountGitHarness(): GitHarness {
  let root: Root;
  let host: HTMLDivElement;
  let view: ViewInstance | undefined;
  let overlay = false;
  function show(workspace: WorkspaceSnapshot, selectedPaneId: string | null) {
    const facts = { place: "panel" as const, interactive: true, workspace, selectedPaneId };
    if (view) view.update(facts);
    else view = createGitView(facts);
    return createElement(view.Component);
  }
  let restoreViewport: () => void = () => {};

  beforeEach(() => {
    // The sections' lists are windowed, and happy-dom computes no layout:
    // pin the list's viewport TALL, so every row a test counts is mounted
    // and the end of a list is always in view — the window's own
    // behaviour is the ui-kit list's suite, not these.
    installResizeObserver();
    restoreViewport = pinListViewport("git__list", 100_000, 340, 24);
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    view?.dispose();
    view = undefined;
    await act(async () => root.unmount());
    host.remove();
    restoreViewport();
    setRuntime(null);
    // A test that opens a diff without a consumer leaves the request parked
    // in the module's slot; drain it so it can't open a peek in the next one.
    takePeekRequest();
    vi.useRealTimers();
  });

  return {
    get host() {
      return host;
    },
    viewport(height) {
      restoreViewport();
      restoreViewport = pinListViewport("git__list", height, 340, 24);
    },
    async render(selectedPaneId: string | null = null, ws: WorkspaceSnapshot = workspace) {
      overlay = true;
      await act(async () => {
        root.render(
          createElement(
            Fragment,
            null,
            show(ws, selectedPaneId),
            createElement(GitDiffOverlay),
          ),
        );
      });
    },
    async renderTabOnly(selectedPaneId: string | null = null) {
      overlay = false;
      await act(async () => {
        root.render(show(workspace, selectedPaneId));
      });
    },
    async hide(detach) {
      await act(async () => {
        view?.update({ place: "hidden" });
        if (detach) root.render(overlay ? createElement(Fragment, null, null, createElement(GitDiffOverlay)) : null);
      });
    },
    async settle(ms: number) {
      await act(async () => {
        await vi.advanceTimersByTimeAsync(ms);
      });
    },
  };
}
