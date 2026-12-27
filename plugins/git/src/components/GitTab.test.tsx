// @vitest-environment happy-dom
import { act } from "react";
import { describe, expect, it, vi } from "vitest";
import type { WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { setRuntime } from "../runtime";
import { takePeekRequest } from "../peekRequests";
import {
  cleanStatus,
  makeCtx,
  makeGit,
  mountGitHarness,
  workspace,
} from "./gitHarness.test-support";
import { elementOf, present } from "@keepdeck/plugin-api/testing";

/**
 * The Git TAB: its change list, the repo it roots on, and the live feed
 * behind both. What a row OPENS is the peek's business and lives in
 * `GitPeek.test.tsx`; the History listing lives in `GitHistory.test.tsx`.
 * The one test here that touches opening is the guard that the tab renders no
 * peek of its own.
 */
const rig = mountGitHarness();

function findButton(root: ParentNode, selector: string, text: string): HTMLButtonElement {
  const found = [...root.querySelectorAll<HTMLButtonElement>(selector)].find((el) =>
    el.textContent?.includes(text),
  );
  return present(found, `the button containing ${text}`);
}



describe("GitTab", () => {
  it("shows the branch line and grouped changes for the workspace repo", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus({
      branch: "main",
      upstream: "origin/main",
      ahead: 2,
      behind: 1,
      entries: [
        { path: "src/app.ts", origPath: null, staged: ".", unstaged: "M", untracked: false, conflicted: false },
        { path: "notes.md", origPath: null, staged: ".", unstaged: ".", untracked: true, conflicted: false },
      ],
    }));
    setRuntime(makeCtx(git));

    await rig.render();

    // The Changes header carries the count and, since the branch stands
    // somewhere against its upstream, the ahead/behind badge.
    const header = present(rig.host.querySelector("button.git__sechdr"), "the button.git__sechdr element");
    expect(header.textContent).toContain("Changes");
    expect(header.querySelector(".git__count")?.textContent).toBe("2");
    expect(header.textContent).toContain("↑2 ↓1");
    expect(rig.host.textContent).toContain("app.ts");
    expect(rig.host.textContent).toContain("Untracked");
    expect(rig.host.textContent).toContain("notes.md");
    // Groups with no rows don't render at all.
    expect(rig.host.textContent).not.toContain("Staged");
    expect(rig.host.textContent).not.toContain("Conflicts");
    // The old toggle and branch line are gone: sections are the structure.
    expect(rig.host.querySelector(".git__mode")).toBeNull();
    expect(rig.host.querySelector(".git__head")).toBeNull();
  });

  it("hides the ahead/behind badge while the branch is level with its upstream", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus({ upstream: "origin/main", ahead: 0, behind: 0 }));
    setRuntime(makeCtx(git));

    await rig.render();

    expect(rig.host.querySelector(".git__ab")).toBeNull();
    expect(rig.host.textContent).not.toContain("↑0");
  });

  it("names a team's tree by the team in the root picker", async () => {
    const git = makeGit();
    git.statuses.set("/wt/one", cleanStatus({ branch: "kd/app/1" }));
    setRuntime(makeCtx(git));

    await rig.render("p1");

    // The closed control names the team, branch beside it; the folder line
    // belongs to the open list, so it is in the DOM under the option.
    const picker = present(rig.host.querySelector(".git__root"), "the .git__root element");
    expect(picker.textContent).toContain("api");
    expect(picker.textContent).toContain("kd/app/1");
    expect(picker.querySelector(".git__rootteam")?.textContent).toBe("api");
    expect(picker.querySelector(".git__rootopt")?.getAttribute("title")).toBe(
      "/wt/one · 1 agent",
    );
  });

  it("names a detached tree by its commit — the host has no branch for it", async () => {
    const git = makeGit();
    git.statuses.set(
      "/wt/one",
      cleanStatus({ branch: null, detached: true, oid: "0123456789abcdef" }),
    );
    setRuntime(makeCtx(git));

    // The deck's word for a detached worktree is no branch at all.
    const detached: WorkspaceSnapshot = {
      ...workspace,
      teams: [{ id: "team-1", name: "api", cwd: "/wt/one" }],
      panes: [{ ...workspace.panes[0], branch: undefined }],
    };
    await rig.render("p1", detached);

    const picker = present(rig.host.querySelector(".git__root"), "the .git__root element");
    expect(picker.querySelector(".git__rootteam")?.textContent).toBe("api");
    expect(picker.querySelector(".git__rootbranch")?.textContent).toBe("0123456 (detached)");
  });

  it("defaults to the highlighted pane's worktree and says so when it is clean", async () => {
    const git = makeGit();
    git.statuses.set("/wt/one", cleanStatus({ branch: "kd/app/1" }));
    setRuntime(makeCtx(git));

    await rig.render("p1");

    expect(git.status).toHaveBeenCalledWith("/wt/one");
    expect(rig.host.textContent).toContain("kd/app/1");
    expect(rig.host.textContent).toContain("No changes");
  });

  it("watch events re-read the status after the debounce — no refresh button exists", async () => {
    vi.useFakeTimers();
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    setRuntime(makeCtx(git));

    await rig.render();
    await rig.settle(0);
    expect(rig.host.textContent).toContain("No changes");
    expect(rig.host.querySelector("button[title*='efresh']")).toBeNull();

    // The repo becomes dirty; a burst of watch events lands.
    git.statuses.set("/repo", cleanStatus({
      entries: [
        { path: "hot.ts", origPath: null, staged: ".", unstaged: "M", untracked: false, conflicted: false },
      ],
    }));
    const before = git.status.mock.calls.length;
    git.fireChange("/repo");
    git.fireChange("/repo");
    git.fireChange("/repo");

    await rig.settle(299);
    // Still within the debounce window — no read yet.
    expect(git.status.mock.calls.length).toBe(before);

    await rig.settle(2);
    expect(git.status.mock.calls.length).toBe(before + 1);
    expect(rig.host.textContent).toContain("hot.ts");
  });

  it("renders no peek of its own — it hands the diff to the resident overlay", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus({
      entries: [
        { path: "src/app.ts", origPath: null, staged: ".", unstaged: "M", untracked: false, conflicted: false },
      ],
    }));
    setRuntime(makeCtx(git));

    await rig.renderTabOnly();
    const row = findButton(rig.host, "button.git__row", "app.ts");
    await act(async () => row.click());

    // Nothing full-window inside the tab: a peek rendered here would be
    // hidden with the tab body and destroyed when the dock closes.
    expect(rig.host.querySelector(".peek")).toBeNull();
    expect(git.diffFile).not.toHaveBeenCalled();
    // The open gesture went out as a request instead, carrying the repo it
    // was opened on.
    expect(takePeekRequest()).toEqual({
      repo: "/repo",
      // The workspace rides along: the peek must not outlive it.
      workspace: { id: workspace.id, instance: workspace.instance },
      kind: "worktree",
      row: expect.objectContaining({ path: "src/app.ts" }),
    });
  });

  it("keeps the selected path across staging and drops it on confirmed removal", async () => {
    const git = makeGit();
    const entry = {
      path: "app.unknown", origPath: null, staged: ".", unstaged: "M", untracked: false, conflicted: false,
    };
    git.statuses.set("/repo", cleanStatus({ entries: [entry] }));
    setRuntime(makeCtx(git));
    await rig.renderTabOnly();
    await act(async () => findButton(rig.host, "button.git__row", entry.path).click());
    await rig.hide(true);
    git.statuses.set("/repo", cleanStatus({ entries: [{ ...entry, staged: "M", unstaged: "." }] }));
    await rig.renderTabOnly();
    expect(findButton(rig.host, "button.git__row", entry.path).getAttribute("aria-current")).toBe("true");
    await rig.hide();
    git.statuses.set("/repo", cleanStatus());
    await rig.renderTabOnly();
    await rig.hide();
    git.statuses.set("/repo", cleanStatus({ entries: [entry] }));
    await rig.renderTabOnly();
    expect(findButton(rig.host, "button.git__row", entry.path).hasAttribute("aria-current")).toBe(false);
  });

  it("ignores late watch, status and history callbacks after hiding and picks the latest pane first", async () => {
    const git = makeGit();
    const ctx = makeCtx(git);
    setRuntime(ctx);
    const repo = "/repo";
    git.statuses.set(repo, cleanStatus());
    git.statuses.set("/wt/one", cleanStatus());
    git.histories.set("/wt/one", { forkSha: null, ahead: null, commits: [] });
    let failHistory!: (error: Error) => void;
    git.history.mockImplementationOnce(() => new Promise((_, reject) => { failHistory = reject; }));
    await rig.render();
    await act(async () => findButton(rig.host, "button.git__sechdr", "History").click());
    const change = git.watch.mock.calls[0][1];
    vi.useFakeTimers();
    change();
    await rig.hide(true);
    change();
    await rig.settle(301);
    expect(git.status).toHaveBeenCalledTimes(1);
    expect(git.watcherCount(repo)).toBe(0);
    vi.useRealTimers();
    let failStatus!: (error: Error) => void;
    git.status.mockImplementationOnce(() => new Promise((_, reject) => { failStatus = reject; }));
    await rig.render();
    await rig.hide();
    await rig.render("p1");
    await act(async () => {
      failStatus(new Error("late status"));
      failHistory(new Error("late history"));
    });
    expect(git.status.mock.calls).toEqual([[repo], [repo], ["/wt/one"]]);
    expect(git.history.mock.calls).toEqual([[repo, { limit: 50 }], ["/wt/one", { limit: 50 }]]);
    expect(ctx.log.warn).not.toHaveBeenCalled();
    expect(git.watcherCount("/wt/one")).toBe(1);
  });

  it("tears down the repo watcher when the root switches", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    git.statuses.set("/wt/one", cleanStatus({ branch: "kd/app/1" }));
    setRuntime(makeCtx(git));

    await rig.render();
    expect(git.watcherCount("/repo")).toBe(1);

    // Highlighting the pane re-roots the tab onto its worktree.
    await rig.render("p1");
    expect(git.watcherCount("/repo")).toBe(0);
    expect(git.watcherCount("/wt/one")).toBe(1);
  });

  it("a toggle made before the remembered sections arrive is not undone by them", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    git.histories.set("/repo", { forkSha: null, ahead: null, commits: [] });
    const ctx = makeCtx(git);
    // The slot answers late — an IPC read — and with what it remembered
    // BEFORE the toggle below.
    let answer: (raw: unknown) => void = () => {};
    const slot = {
      get: <T,>(_key: string, accepts: (value: unknown) => value is T) =>
        new Promise<T | undefined>((resolve) => {
          answer = (raw) => resolve(accepts(raw) ? raw : undefined);
        }),
      set: vi.fn(async () => {}),
      delete: vi.fn(async () => {}),
    };
    ctx.storage.workspace = () => slot;
    setRuntime(ctx);

    await rig.render();
    const header = () => findButton(rig.host, "button.git__sechdr", "History");
    await act(async () => header().click());
    expect(header().getAttribute("aria-expanded")).toBe("true");
    expect(slot.set).toHaveBeenCalledWith("sections", { changes: true, history: true });

    // The late answer must not flip the section back: the toggle is newer,
    // and it is already saved.
    await act(async () => answer({ changes: true, history: false }));
    expect(header().getAttribute("aria-expanded")).toBe("true");
  });

  it("a slot that refuses to remember the sections is said in the log, not swallowed", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    git.histories.set("/repo", { forkSha: null, ahead: null, commits: [] });
    const ctx = makeCtx(git);
    const slot = {
      get: vi.fn(async () => undefined),
      set: vi.fn(async () => {
        throw new Error("slot is read-only");
      }),
      delete: vi.fn(async () => {}),
    };
    ctx.storage.workspace = () => slot;
    setRuntime(ctx);

    await rig.render();
    const header = findButton(rig.host, "button.git__sechdr", "History");
    await act(async () => header.click());

    // The toggle holds on screen; the failure to keep it leaves a trace.
    expect(header.getAttribute("aria-expanded")).toBe("true");
    expect(ctx.log.warn).toHaveBeenCalledWith(expect.stringContaining("slot is read-only"));
  });

  it("surfaces a status failure as the folder's state, git's own words on hover", async () => {
    const git = makeGit(); // no statuses registered → status() rejects
    setRuntime(makeCtx(git));

    await rig.render();

    const trouble = elementOf(rig.host, ".git__empty--bad", HTMLElement);
    expect(trouble.textContent).toBe("Not a git repository.");
    expect(trouble.title).toContain("not a git repository: /repo");
  });
});
