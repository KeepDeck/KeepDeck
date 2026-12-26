// @vitest-environment happy-dom
import { act } from "react";
import { describe, expect, it } from "vitest";
import { setRuntime } from "../runtime";
import { cleanStatus, makeCtx, makeGit, mountGitHarness } from "./gitHarness.test-support";
import { present } from "@keepdeck/plugin-api/testing";

/**
 * The History SECTION's listing: the log, the fork divider and its
 * since-fork summary, lazy paging, and what opening and closing the section
 * costs. What opening one of these rows shows lives in `GitPeek.test.tsx`.
 */
const rig = mountGitHarness();

function findButton(root: ParentNode, selector: string, text: string): HTMLButtonElement {
  const found = [...root.querySelectorAll<HTMLButtonElement>(selector)].find((el) =>
    el.textContent?.includes(text),
  );
  return present(found, `the button containing ${text}`);
}



/** The History section's header — a toggle. */
function historyHeader() {
  return findButton(rig.host, "button.git__sechdr", "History");
}

async function openHistory() {
  await act(async () => historyHeader().click());
}

describe("History listing", () => {
  it("lists commits since the fork, split from base history by the divider", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    const fork = "f0".repeat(20);
    git.histories.set("/repo", {
      forkSha: fork,
      ahead: 2,
      commits: [
        { sha: "a1".repeat(20), author: "Agent", timestamp: 1_760_000_000, subject: "add feature" },
        { sha: "b2".repeat(20), author: "Agent", timestamp: 1_750_000_000, subject: "fix tests" },
        // The FULL log continues past the fork commit into base history.
        { sha: fork, author: "Me", timestamp: 1_740_000_000, subject: "base work" },
        { sha: "e5".repeat(20), author: "Me", timestamp: 1_730_000_000, subject: "older base work" },
      ],
    });
    setRuntime(makeCtx(git));

    await rig.render();
    await openHistory();

    // Commits newest-first plus the pinned since-fork summary; the count is
    // the branch's own side of the fork, not the listing length.
    expect(rig.host.textContent).toContain("Since fork");
    expect(rig.host.textContent).toContain("2 commits");
    expect(rig.host.textContent).toContain("add feature");
    expect(rig.host.textContent).toContain("fix tests");
    expect(rig.host.textContent).toContain("a1a1a1a");
    // The full history is visible too, split by the fork-point divider:
    // branch work above, base history below.
    expect(rig.host.textContent).toContain("base work");
    expect(rig.host.textContent).toContain("older base work");
    expect(rig.host.querySelector(".git__forkline")).toBeTruthy();
    // The list is a single pane now — no slide track, no drill back button.
    expect(rig.host.querySelector(".git__track")).toBeNull();
    expect(rig.host.querySelector(".git__drillback")).toBeNull();
  });

  it("without a fork point History is a plain log with no since-fork row", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    git.histories.set("/repo", {
      forkSha: null,
      ahead: null,
      commits: [
        { sha: "d4".repeat(20), author: "Me", timestamp: 1_760_000_000, subject: "init" },
      ],
    });
    setRuntime(makeCtx(git));

    await rig.render();
    await openHistory();

    expect(rig.host.textContent).toContain("init");
    expect(rig.host.textContent).not.toContain("Since fork");
    expect(rig.host.querySelector(".git__forkline")).toBeNull();
  });

  it("loads lazily in chunks of 50 and stops when the log runs dry", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    git.histories.set("/repo", {
      forkSha: null,
      ahead: null,
      commits: Array.from({ length: 60 }, (_, i) => ({
        sha: String(i).padStart(2, "0").repeat(20),
        author: "Me",
        timestamp: 1_760_000_000 - i,
        subject: `commit ${i}`,
      })),
    });
    setRuntime(makeCtx(git));

    await rig.render();
    await openHistory();

    // The first chunk is asked for as 50. The rig's viewport is tall, so
    // the tail of that chunk is in view at once — which is the reader at
    // the end of what was read — and the window widens by itself to 100;
    // a 60-commit repo underfills that, so the tail retires: the list is
    // complete, and no third read is asked for.
    expect(git.history).toHaveBeenCalledWith("/repo", { limit: 50 });
    expect(git.history).toHaveBeenLastCalledWith("/repo", { limit: 100 });
    expect(git.history).toHaveBeenCalledTimes(2);
    expect(rig.host.querySelectorAll("button.git__row").length).toBe(60);
    expect(rig.host.querySelector("button.git__more")).toBeNull();
  });

  it("restores the widened history, selected SHA and scroll position across two hidden visits", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    const commits = Array.from({ length: 75 }, (_, i) => ({
      sha: String(i).padStart(2, "0").repeat(20),
      author: "Me", timestamp: 1_760_000_000 - i, subject: `commit ${i}`,
    }));
    git.histories.set("/repo", { forkSha: null, ahead: null, commits });
    setRuntime(makeCtx(git));
    rig.viewport(240);
    const list = () => present(rig.host.querySelector<HTMLElement>("#git-sec-history .git__list"), "history");
    await rig.renderTabOnly();
    await openHistory();
    await act(async () => {
      list().scrollTop = 41 * 24;
      list().dispatchEvent(new Event("scroll"));
    });
    expect(git.history).toHaveBeenLastCalledWith("/repo", { limit: 100 });
    const top = 43 * 24 + 6;
    await act(async () => {
      list().scrollTop = top;
      list().dispatchEvent(new Event("scroll"));
    });
    await act(async () => findButton(rig.host, "button.git__row", "commit 45").click());
    for (const detach of [false, true]) {
      await rig.hide(detach);
      expect(git.watcherCount("/repo")).toBe(0);
      expect(rig.host.querySelector(".git__list")).toBeNull();
      git.histories.set("/repo", {
        forkSha: null, ahead: null, commits: [{ ...commits[0], sha: "ab".repeat(20), subject: "new" }, ...commits],
      });
      const reads = git.history.mock.calls.length;
      await rig.renderTabOnly();
      expect(git.history.mock.calls.slice(reads)).toEqual([["/repo", { limit: 100 }]]);
      expect(list().scrollTop).toBe(top + 24);
      expect(list().querySelector('[aria-current="true"]')?.textContent).toContain("commit 45");
    }
    await rig.hide();
    git.histories.set("/repo", { forkSha: null, ahead: null, commits: commits.slice(0, 10) });
    await rig.renderTabOnly();
    expect(list().querySelector('[aria-current="true"]')).toBeNull();
  });

  it("keeps a selected SHA beyond a full first page until earlier history is loaded", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    const commits = Array.from({ length: 60 }, (_, i) => ({
      sha: String(i).padStart(2, "0").repeat(20),
      author: "Me", timestamp: 1_760_000_000 - i, subject: `commit ${i}`,
    }));
    git.histories.set("/repo", { forkSha: null, ahead: null, commits: commits.slice(50) });
    setRuntime(makeCtx(git));
    rig.viewport(240);
    await rig.renderTabOnly();
    await openHistory();
    await act(async () => findButton(rig.host, "button.git__row", "commit 52").click());
    await rig.hide(true);
    git.histories.set("/repo", { forkSha: null, ahead: null, commits });
    await rig.renderTabOnly();
    expect(git.history).toHaveBeenLastCalledWith("/repo", { limit: 50 });
    const list = present(rig.host.querySelector<HTMLElement>("#git-sec-history .git__list"), "history");
    await act(async () => {
      list.scrollTop = 41 * 24;
      list.dispatchEvent(new Event("scroll"));
    });
    expect(git.history).toHaveBeenLastCalledWith("/repo", { limit: 100 });
    await act(async () => {
      list.scrollTop = 50 * 24;
      list.dispatchEvent(new Event("scroll"));
    });
    expect(list.querySelector('[aria-current="true"]')?.textContent).toContain("commit 52");
  });

  it("reads the log only while its section is open, and keeps its window across a collapse", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    git.histories.set("/repo", {
      forkSha: "f0".repeat(20),
      ahead: 3,
      commits: Array.from({ length: 60 }, (_, i) => ({
        sha: String(i).padStart(2, "0").repeat(20),
        author: "Me",
        timestamp: 1_760_000_000 - i,
        subject: `commit ${i}`,
      })),
    });
    setRuntime(makeCtx(git));

    await rig.render();
    // Closed by default: the header is there, the log is not asked for.
    expect(historyHeader().getAttribute("aria-expanded")).toBe("false");
    expect(git.history).not.toHaveBeenCalled();

    await openHistory();
    expect(git.history).toHaveBeenCalledWith("/repo", { limit: 50 });
    // The header carries the branch's own commit count.
    expect(historyHeader().textContent).toContain("3");
    // The tall rig has the tail in view, so the window widened by itself:
    // sixty commit rows besides the pinned since-fork sweep.
    expect(git.history).toHaveBeenLastCalledWith("/repo", { limit: 100 });
    expect(rig.host.querySelectorAll("button.git__row:not(.git__row--pin)").length).toBe(60);

    // Collapse: the list goes, the window stays. Reopen: it comes back at
    // the widened window, not the first page — the toggle used to unmount
    // the view and lose it.
    await act(async () => historyHeader().click());
    expect(rig.host.querySelector("button.git__more")).toBeNull();
    expect(rig.host.textContent).not.toContain("commit 59");
    const reads = git.history.mock.calls.length;
    await act(async () => historyHeader().click());
    expect(rig.host.textContent).toContain("commit 59");
    expect(git.history).toHaveBeenLastCalledWith("/repo", { limit: 100 });
    expect(git.history.mock.calls.length).toBe(reads + 1);
  });

  it("an effect that fires after the plugin is torn down reads nothing, and throws nothing", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus());
    git.histories.set("/repo", {
      forkSha: null,
      ahead: null,
      commits: Array.from({ length: 60 }, (_, i) => ({
        sha: String(i).padStart(2, "0").repeat(20),
        author: "Me",
        timestamp: 1_760_000_000 - i,
        subject: `commit ${i}`,
      })),
    });
    setRuntime(makeCtx(git));

    await rig.render();
    await openHistory();
    const reads = git.history.mock.calls.length;

    // `deactivate` clears the runtime BEFORE the host unmounts the surfaces.
    // Anything that re-runs the log's effect in that window — here, the
    // section closed and opened again — used to throw out of
    // `getRuntime()` inside React.
    setRuntime(null);
    await act(async () => historyHeader().click());
    await act(async () => historyHeader().click());

    expect(git.history.mock.calls.length).toBe(reads);
    // What was read stays on screen until the unmount takes it.
    expect(rig.host.textContent).toContain("commit 0");
  });

  it("both sections open share the tab — the change list and the log at once", async () => {
    const git = makeGit();
    git.statuses.set("/repo", cleanStatus({
      entries: [
        { path: "src/app.ts", origPath: null, staged: ".", unstaged: "M", untracked: false, conflicted: false },
      ],
    }));
    git.histories.set("/repo", {
      forkSha: null,
      ahead: null,
      commits: [{ sha: "d4".repeat(20), author: "Me", timestamp: 1_760_000_000, subject: "init" }],
    });
    setRuntime(makeCtx(git));

    await rig.render();
    await openHistory();

    const open = [...rig.host.querySelectorAll("section.git__sec--open")];
    expect(open.length).toBe(2);
    expect(rig.host.textContent).toContain("app.ts");
    expect(rig.host.textContent).toContain("init");
  });
});
