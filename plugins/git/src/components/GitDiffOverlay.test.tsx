// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  GitChangedFile,
  GitStatus,
  WorkspaceRef,
  ViewInstance,
  WorkspaceSnapshot,
} from "@keepdeck/plugin-api";
import {
  installResizeObserver,
  pinListViewport,
} from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { setRuntime, type GitPorts } from "../runtime";
import { inertPorts } from "../gitPorts.test-support";
import { requestPeek, takePeekRequest } from "../peekRequests";
import { GitDiffOverlay } from "./GitDiffOverlay";
import { createGitView } from "./GitTab";
import type { ChangeRow } from "../domain/status";
import { elementOf, present } from "@keepdeck/plugin-api/testing";

const workspace: WorkspaceSnapshot = {
  id: "ws-1",
  instance: "instance-1",
  name: "app",
  cwd: "/repo",
  panes: [],
  teams: [],
};

const status = (paths: string[]): GitStatus => ({
  branch: "main",
  detached: false,
  oid: "abc1234def",
  upstream: null,
  ahead: null,
  behind: null,
  entries: paths.map((path) => ({
    path,
    origPath: null,
    staged: ".",
    unstaged: "M",
    untracked: false,
    conflicted: false,
  })),
});

const row = (path: string): ChangeRow => ({
  path,
  origPath: null,
  code: "M",
  kind: "unstaged",
});

/** Deck events the resident overlay listens to, with a handle to fire them
 * the way the host bridge does. */
const deckEvents = {
  paneSelected: new Set<(e: { workspace: WorkspaceRef; paneId: string | null }) => void>(),
  workspaceClosed: new Set<(e: { workspace: WorkspaceRef }) => void>(),
  reset() {
    this.paneSelected.clear();
    this.workspaceClosed.clear();
  },
  fireActive(workspace: WorkspaceRef) {
    for (const cb of [...this.paneSelected]) cb({ workspace, paneId: null });
  },
  fireClosed(workspace: WorkspaceRef) {
    for (const cb of [...this.workspaceClosed]) cb({ workspace });
  },
};

const WS: WorkspaceRef = { id: "ws-1", instance: "instance-1" };
const OTHER_WS: WorkspaceRef = { id: "ws-2", instance: "instance-2" };

function makeCtx(over: Partial<GitStatus> | null = null): GitPorts {
  return {
    ui: { ...inertPorts().ui, setOverlayCovers: vi.fn() },
    // The tab remembers its open sections here; an empty slot is the default.
    storage: {
      workspace: () => ({
        get: vi.fn(async () => undefined),
        set: vi.fn(async () => {}),
        delete: vi.fn(async () => {}),
      }),
    },
    events: {
      onPaneSelected: (cb: (e: { workspace: WorkspaceRef; paneId: string | null }) => void) => {
        deckEvents.paneSelected.add(cb);
        return { dispose: () => deckEvents.paneSelected.delete(cb) };
      },
      onWorkspaceClosed: (cb: (e: { workspace: WorkspaceRef }) => void) => {
        deckEvents.workspaceClosed.add(cb);
        return { dispose: () => deckEvents.workspaceClosed.delete(cb) };
      },
      onDeckChanged: () => ({ dispose: vi.fn() }),
    },
    services: {
      git: {
        // Overlay ownership is the subject here, so use a path with no
        // grammar; cold Shiki compilation belongs to code-kit's own tests.
        status: vi.fn(async () => ({ ...status(["src/app.unknown"]), ...over })),
        diffFile: vi.fn(async () => ({
          text: "@@ -1 +1 @@\n-hello\n+goodbye\n",
          truncated: false,
        })),
        fileAt: vi.fn(async () => null),
        history: vi.fn(async () => ({ forkSha: null, ahead: null, commits: [] })),
        branches: vi.fn(async () => ({ current: "main", branches: ["main"] })),
        changedFiles: vi.fn(async () => []),
        watch: vi.fn(() => ({ ready: Promise.resolve(), dispose: vi.fn() })),
      },
      fs: {
        readFile: vi.fn(async () => ({
          path: "x",
          text: "",
          isBinary: false,
          size: 0,
          truncated: false,
          readBytes: 0,
        })),
      },
    },
    log: { info: vi.fn(), warn: vi.fn(), error: vi.fn() },
  };
}

/** Two hosts, two roots — the shape the app mounts these in. The dock panel
 * and `PluginOverlays` are separate subtrees, so unmounting the tab (the dock
 * closing) cannot reach the overlay. Reproducing that here is the point: a
 * single tree would let React's reconciliation, not the architecture, decide
 * whether the diff survives. */
let tabHost: HTMLDivElement;
let overlayHost: HTMLDivElement;
let tabRoot: Root;
let view: ViewInstance | undefined;
let overlayRoot: Root;

let restoreViewport: () => void = () => {};

beforeEach(() => {
  // The tab's lists are windowed; a tall pinned viewport mounts every row
  // a test clicks (the window's own behaviour is the ui-kit list's suite).
  installResizeObserver();
  restoreViewport = pinListViewport("git__list", 100_000, 340, 24);
  tabHost = document.createElement("div");
  overlayHost = document.createElement("div");
  document.body.append(tabHost, overlayHost);
  tabRoot = createRoot(tabHost);
  overlayRoot = createRoot(overlayHost);
});

afterEach(async () => {
  await act(async () => {
    tabRoot.unmount();
    overlayRoot.unmount();
  });
  view?.dispose();
  view = undefined;
  tabHost.remove();
  overlayHost.remove();
  restoreViewport();
  setRuntime(null);
  takePeekRequest();
  deckEvents.reset();
});

async function mountOverlay() {
  await act(async () => {
    overlayRoot.render(createElement(GitDiffOverlay));
  });
}

async function mountTab() {
  await act(async () => {
    view = createGitView({ place: "panel", interactive: true, workspace, selectedPaneId: null });
    tabRoot.render(createElement(view.Component));
  });
}

describe("GitDiffOverlay", () => {
  it("renders nothing until a diff is opened", async () => {
    setRuntime(makeCtx());

    await mountOverlay();

    expect(overlayHost.querySelector(".peek")).toBeNull();
    expect(overlayHost.textContent).toBe("");
  });

  it("opens a diff with no dock tab in the tree at all", async () => {
    setRuntime(makeCtx());
    await mountOverlay();

    // No GitTab is mounted: this is the dock closed, or another tab showing.
    await act(async () => {
      requestPeek({
        repo: "/repo",
        workspace: WS,
        kind: "worktree",
        row: row("src/app.unknown"),
      });
    });

    expect(overlayHost.querySelector(".peek")).toBeTruthy();
    expect(overlayHost.textContent).toContain("goodbye");
  });

  it("tells the host when the peek covers the window, and when it stops", async () => {
    // The host cannot see a full-window peek by itself: this overlay is
    // "visible" while it renders nothing. The word is what pauses the deck's
    // hotkeys behind the diff and keeps a covered pane off-screen for
    // notifications — and it is taken back when the peek goes.
    const ctx = makeCtx();
    setRuntime(ctx);
    await mountOverlay();
    const covers = ctx.ui.setOverlayCovers;
    expect(covers).toHaveBeenLastCalledWith("diff", false);

    await act(async () => {
      requestPeek({ repo: "/repo", workspace: WS, kind: "worktree", row: row("src/app.unknown") });
    });
    expect(covers).toHaveBeenLastCalledWith("diff", true);

    // Leaving the workspace closes the peek — and takes the word back.
    await act(async () => {
      deckEvents.fireActive(OTHER_WS);
    });
    expect(overlayHost.querySelector(".peek")).toBeNull();
    expect(covers).toHaveBeenLastCalledWith("diff", false);
  });

  it("keeps an open diff when the dock closes and the tab unmounts", async () => {
    setRuntime(makeCtx());
    await mountOverlay();
    await mountTab();

    const changeRow = present(
      [...tabHost.querySelectorAll<HTMLButtonElement>("button.git__row")].find(
        (el) => el.textContent?.includes("app.unknown"),
      ),
      "the app.unknown row",
    );
    await act(async () => changeRow.click());
    expect(overlayHost.querySelector(".peek")).toBeTruthy();

    // The dock closes: the host unmounts the panel, and with it the tab.
    await act(async () => {
      view?.update({ place: "hidden" });
      tabRoot.unmount();
    });

    // The diff is still on screen, still showing its file. This is the whole
    // reason it is a resident overlay rather than part of the tab.
    expect(overlayHost.querySelector(".peek")).toBeTruthy();
    expect(overlayHost.textContent).toContain("goodbye");
    expect(overlayHost.querySelector(".peek__aside")?.textContent).toContain(
      "app.unknown",
    );
  });

  it("a history scope opens before any file is picked, showing the scope", async () => {
    setRuntime(makeCtx());
    await mountOverlay();

    await act(async () => {
      requestPeek({
        repo: "/repo",
        workspace: WS,
        kind: "history",
        scope: { kind: "commit", sha: "abc1234def", subject: "Add a thing" },
      });
    });

    const peek = overlayHost.querySelector(".peek");
    expect(peek).toBeTruthy();
    // Waiting on its first file: the header carries the scope, the body has
    // no diff yet.
    expect(peek?.textContent).toContain("abc1234");
    expect(peek?.textContent).not.toContain("goodbye");
  });

  it("closes the diff when the user moves to another workspace", async () => {
    setRuntime(makeCtx());
    await mountOverlay();
    await act(async () => {
      requestPeek({
        repo: "/repo",
        workspace: WS,
        kind: "worktree",
        row: row("src/app.unknown"),
      });
    });
    expect(overlayHost.querySelector(".peek")).toBeTruthy();

    // ⌘N / ⇧⌘W / a workspace command: the dock panel is remounted by its
    // key, but this overlay is resident and would otherwise keep covering
    // the new workspace with the old one's diff.
    await act(async () => deckEvents.fireActive(OTHER_WS));

    expect(overlayHost.querySelector(".peek")).toBeNull();
  });

  it("keeps the diff when the highlight moves WITHIN its own workspace", async () => {
    setRuntime(makeCtx());
    await mountOverlay();
    await act(async () => {
      requestPeek({
        repo: "/repo",
        workspace: WS,
        kind: "worktree",
        row: row("src/app.unknown"),
      });
    });

    // The same event carries an ordinary pane selection — clicking a pane
    // must not shut a diff the user is reading.
    await act(async () => deckEvents.fireActive(WS));

    expect(overlayHost.querySelector(".peek")).toBeTruthy();
    expect(overlayHost.textContent).toContain("goodbye");
  });

  it("closes the diff when its own workspace is closed", async () => {
    setRuntime(makeCtx());
    await mountOverlay();
    await act(async () => {
      requestPeek({
        repo: "/repo",
        workspace: WS,
        kind: "worktree",
        row: row("src/app.unknown"),
      });
    });
    expect(overlayHost.querySelector(".peek")).toBeTruthy();

    // Closing another workspace is none of this diff's business.
    await act(async () => deckEvents.fireClosed(OTHER_WS));
    expect(overlayHost.querySelector(".peek")).toBeTruthy();

    await act(async () => deckEvents.fireClosed(WS));
    expect(overlayHost.querySelector(".peek")).toBeNull();
  });

  it("a second history scope never seeds from the first scope's files", async () => {
    // Two scopes of the SAME repo, so nothing remounts between them: the
    // rail's list is the only thing that must not carry over.
    let releaseSecond: (files: GitChangedFile[]) => void = () => {};
    const calls: string[][] = [];
    const changedFiles = vi.fn(
      (_repo: string, from: string, to?: string): Promise<GitChangedFile[]> => {
        calls.push([from, to ?? ""]);
        if (calls.length === 1) {
          return Promise.resolve([{ path: "first.unknown", origPath: null, code: "M" }]);
        }
        return new Promise((resolve) => {
          releaseSecond = resolve;
        });
      },
    );
    const ctx = makeCtx();
    ctx.services.git.changedFiles = changedFiles;
    setRuntime(ctx);
    await mountOverlay();

    await act(async () => {
      requestPeek({
        repo: "/repo",
        workspace: WS,
        kind: "history",
        scope: { kind: "commit", sha: "aaa1111", subject: "First" },
      });
    });
    expect(overlayHost.querySelector(".git__row--on")?.textContent).toContain(
      "first.unknown",
    );

    // Switch scopes while the peek stays open; the new list is still in
    // flight.
    await act(async () => {
      requestPeek({
        repo: "/repo",
        workspace: WS,
        kind: "history",
        scope: { kind: "commit", sha: "bbb2222", subject: "Second" },
      });
    });

    // The old list was still in state at this point. Seeding from it opened
    // a file that is not in this scope at all, under this scope's header.
    expect(overlayHost.querySelector(".git__row--on")).toBeNull();
    expect(overlayHost.textContent).not.toContain("first.unknown");

    await act(async () => {
      releaseSecond([{ path: "second.unknown", origPath: null, code: "M" }]);
    });
    expect(overlayHost.querySelector(".git__row--on")?.textContent).toContain(
      "second.unknown",
    );
  });

  it("closing the diff clears it, leaving nothing behind", async () => {
    setRuntime(makeCtx());
    await mountOverlay();
    await act(async () => {
      requestPeek({
        repo: "/repo",
        workspace: WS,
        kind: "worktree",
        row: row("src/app.unknown"),
      });
    });
    expect(overlayHost.querySelector(".peek")).toBeTruthy();

    await act(async () => {
      elementOf(overlayHost, ".peek", HTMLElement).click();
    });

    expect(overlayHost.querySelector(".peek")).toBeNull();
    expect(overlayHost.textContent).toBe("");
  });
});
