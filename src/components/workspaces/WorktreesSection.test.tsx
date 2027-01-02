// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RepoCheckout, UnheldRemovalRequest, Workspace } from "../../domain/deck";
import type { Claim, IntentOutcome } from "../../domain/lifecycle";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import { WorktreesSection, type WorktreesSectionProps } from "./WorktreesSection";
import { present } from "@keepdeck/plugin-api/testing";

const WEB: Workspace = {
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "Web",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  panes: [],
  teams: [{ id: "t1", name: "api", location: { kind: "attached", cwd: "/wt/api" } }],
};
const ROWS: RepoCheckout[] = [
  { path: "/wt/api", branch: "kd/api", head: "b2", detached: false, locked: false, prunable: false, changed: 0 },
  { path: "/wt/orphan", selection: "original", branch: "kd/orphan", head: "c3", detached: false, locked: false, prunable: false, changed: 2 },
];
const OTHER_ROWS: RepoCheckout[] = [
  { ...ROWS[1], path: "/other-wt/orphan", selection: "other", changed: 0 },
];
const MULTI: Workspace = {
  ...WEB,
  folders: [{ id: "first", path: WEB.folders[0].path }, { id: "second", path: "/other" }, { id: "notes", path: "/notes" }],
};
const ACCEPTED: IntentOutcome = { kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } };

function deferred<T>() {
  let resolve: ((value: T) => void) | undefined;
  let reject: ((reason: Error) => void) | undefined;
  const pending = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return {
    pending,
    resolve: present<(value: T) => void>(resolve, "promise resolver"),
    reject: present<(reason: Error) => void>(reject, "promise rejection"),
  };
}

describe("WorktreesSection", () => {
  let root: Root;
  const listWorktrees = vi.fn<(repo: string) => Promise<RepoCheckout[]>>();
  // The machine's word: team t1 works in /wt/api, nobody in the rest.
  const claimsOn = vi.fn(async (path: string): Promise<Claim[]> => (path === "/wt/api" ? [{ kind: "team", team: "t1" }] : []));
  const onRemove = vi.fn<(request: UnheldRemovalRequest) => Promise<IntentOutcome>>();
  const onOpenTeam = vi.fn();
  const render = async (over: Partial<WorktreesSectionProps> = {}) =>
    act(async () =>
      root.render(
        createElement(WorktreesSection, {
          workspace: WEB,
          workspaces: [over.workspace ?? WEB],
          listWorktrees,
          claimsOn,
          onRemove,
          onNewTeam: () => {},
          onOpenTeam,
          ...over,
        }),
      ),
    );
  const cells = () =>
    Array.from(document.querySelectorAll("tbody tr")).map((tr) => Array.from(tr.querySelectorAll("td")).map((td) => td.textContent));
  const button = (text: string, scope: ParentNode = document) =>
    present(
      Array.from(scope.querySelectorAll<HTMLButtonElement>("button")).find((b) => b.textContent === text),
      `the "${text}" button`,
    );
  const row = (path: string) => {
    const cell = Array.from(document.querySelectorAll<HTMLTableCellElement>(".worktrees__folder"))
      .find((cell) => cell.title === path || cell.title.endsWith(`\n${path}`));
    return present(cell?.closest("tr"), `row for ${path}`);
  };
  const dialog = () => document.querySelector("[role='dialog']");
  const remove = (path: string) => act(() => button("Remove", row(path)).click());
  const confirm = (label = "Remove") => act(async () => button(label, present(dialog(), "removal dialog")).click());

  beforeEach(() => {
    listWorktrees.mockReset().mockResolvedValue(ROWS);
    onRemove.mockReset().mockResolvedValue(ACCEPTED);
    document.body.innerHTML = "";
    root = createRoot(document.body.appendChild(document.createElement("div")));
  });
  afterEach(() => act(() => root.unmount()));

  it("lists and counts the linked checkouts with their available actions", async () => {
    await render();
    expect(listWorktrees).toHaveBeenCalledWith("/repo");
    expect(Array.from(document.querySelectorAll("th")).map((th) => th.textContent)).toEqual([
      "Folder",
      "Branch",
      "Held by",
      "State",
      "",
    ]);
    expect(cells()).toEqual([
      ["/wt/api", "kd/api", "api", "clean", "Open team"],
      ["/wt/orphan", "kd/orphan", "no team", "2 uncommitted", "Remove"],
    ]);
    // The full path where the column shortens it; the row nobody holds stands out.
    expect(document.querySelector(".worktrees__folder")?.getAttribute("title")).toBe("/wt/api");
    expect(document.querySelector(".workspaces__count")?.textContent).toBe("2");
    expect(document.querySelectorAll(".worktrees__row--free")).toHaveLength(1);
    expect(document.body.textContent).toContain("A worktree no team uses can be removed here. Its branch is kept.");
  });

  it("draws no acts column when no row has anything to do — the table keeps its width", async () => {
    listWorktrees.mockResolvedValue(ROWS.slice(0, 1));
    await render({ claimsOn: async () => [] });
    expect(document.querySelectorAll("th")).toHaveLength(4);
    expect(cells()).toEqual([["/wt/api", "kd/api", "no team", "clean"]]);
    // Nothing to remove: nothing said about removing.
    expect(document.body.textContent).not.toContain("can be removed");
  });

  it("opens the team a checkout belongs to", async () => {
    await render();
    act(() => button("Open team").click());
    expect(onOpenTeam).toHaveBeenCalledWith("ws-1", "t1");
  });

  it("keeps the result when removing the last linked checkout", async () => {
    listWorktrees.mockResolvedValue(ROWS.slice(1));
    await render();
    act(() => button("Remove").click());
    expect(document.body.textContent).toContain("Its 2 changed entries are lost with the folder");
    // A refresh while the question is open must not transfer consent to
    // a different checkout with the same path, branch and commit.
    listWorktrees.mockResolvedValueOnce(ROWS.slice(1).map((row) => ({ ...row, selection: "replacement" })));
    await render({ claimsOn: async (path) => claimsOn(path) });
    listWorktrees.mockResolvedValue([]);
    await act(async () => button("Remove and lose the changes").click());
    // The confirm named the changes: confirming it is the leave to lose them.
    expect(onRemove).toHaveBeenCalledWith({ folderId: "root", path: "/wt/orphan", selection: "original", discardDirty: true });
    expect(document.querySelector(".settings__hint[role='status']")?.textContent).toBe("Removing it.");
    expect(listWorktrees).toHaveBeenCalledTimes(3);
    expect(document.querySelector("table")).toBeNull();
    expect(document.querySelector(".workspaces__count")).toBeNull();
  });

  it("keeps the listed rows while reading again, and acts on none of them until it has", async () => {
    await render();
    const again = deferred<RepoCheckout[]>();
    listWorktrees.mockReturnValueOnce(again.pending).mockResolvedValue([]);
    const added = { ...WEB, folders: [...WEB.folders, { id: "added", path: "/added" }] };
    await render({ workspace: added });
    expect(cells()).toHaveLength(2);
    act(() => button("Remove", row("/wt/orphan")).click());
    expect(dialog()).toBeNull();

    await act(async () => again.resolve(ROWS));
    remove("/wt/orphan");
    expect(dialog()).not.toBeNull();
  });

  it("cancels without removing anything", async () => {
    await render();
    remove("/wt/orphan");
    act(() => document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    expect(dialog()).toBeNull();
    expect(onRemove).not.toHaveBeenCalled();
  });

  it("keeps ready rows visible when another source is unavailable and requires claims for Remove", async () => {
    const offline = deferred<RepoCheckout[]>();
    const healthy = [
      { ...OTHER_ROWS[0], branch: null, detached: true },
      { ...OTHER_ROWS[0], path: "/other-wt/ready" },
    ];
    listWorktrees.mockImplementation((path) => path === WEB.folders[0].path ? offline.pending : Promise.resolve(path === "/other" ? healthy : []));
    await render({
      workspace: MULTI,
      claimsOn: async (path) => {
        if (path === "/other-wt/orphan") throw new Error("claims unavailable");
        return [];
      },
    });
    expect(row("/other-wt/orphan").textContent).toContain("unknown");
    expect(row("/other-wt/orphan").querySelector(".worktrees__branch--detached")).not.toBeNull();
    expect(document.body.textContent).toContain("Reading worktrees…");
    await act(async () => offline.reject(new Error("worktree list unavailable")));
    expect(document.body.textContent).toContain("Worktree list unavailable for /repo.");
    expect(document.body.textContent).not.toContain("Worktree list unavailable for /notes.");
    expect(row("/other-wt/orphan").querySelector("button")).toBeNull();
    remove("/other-wt/ready");
    await confirm();
    expect(onRemove).toHaveBeenCalledWith({ folderId: "second", path: "/other-wt/ready", selection: "other", discardDirty: false });
  });

  it("removes from the row's source when both repositories have the same branch and retries with fresh evidence", async () => {
    let other = OTHER_ROWS;
    listWorktrees.mockImplementation(async (path) => path === WEB.folders[0].path ? ROWS : path === "/other" ? other : []);
    onRemove.mockResolvedValueOnce({ kind: "refused", refusal: { kind: "busy" } });
    await render({ workspace: MULTI });
    expect(listWorktrees.mock.calls).toEqual([["/repo"], ["/other"], ["/notes"]]);

    remove("/other-wt/orphan");
    expect(dialog()?.textContent).toContain("/other-wt/orphan from the repository at /other");
    other = [{ ...OTHER_ROWS[0], selection: "fresh" }];
    await confirm();
    expect(onRemove).toHaveBeenNthCalledWith(1, { folderId: "second", path: "/other-wt/orphan", selection: "other", discardDirty: false });
    expect(document.querySelector(".settings__hint[role='status']")?.textContent).toContain("Something holds it now");

    remove("/other-wt/orphan");
    await confirm();
    expect(onRemove).toHaveBeenNthCalledWith(2, { folderId: "second", path: "/other-wt/orphan", selection: "fresh", discardDirty: false });
    remove("/wt/orphan");
    await confirm("Remove and lose the changes");
    expect(onRemove).toHaveBeenNthCalledWith(3, { folderId: "first", path: "/wt/orphan", selection: "original", discardDirty: true });
  });

  it.each([
    { ...WEB, folders: [{ id: "replacement", path: WEB.folders[0].path }] },
    { ...WEB, folders: [{ id: "root", path: "/moved" }] },
    { ...WEB, id: "ws-2", instance: createWorkspaceInstance(), folders: [{ id: "root", path: WEB.folders[0].path }] },
  ])("closes confirmation when the project or binding changes ($id, $folders.0.path, $folders.0.id)", async (replacement) => {
    await render();
    remove("/wt/orphan");
    const oldButton = button("Remove and lose the changes", present(dialog(), "removal dialog"));
    await render({ workspace: replacement });
    expect(dialog()).toBeNull();
    act(() => oldButton.click());
    expect(onRemove).not.toHaveBeenCalled();

    await render();
    expect(dialog()).toBeNull();
    remove("/wt/orphan");
    await confirm("Remove and lose the changes");
    expect(onRemove).toHaveBeenCalledWith({ folderId: "root", path: "/wt/orphan", selection: "original", discardDirty: true });
  });

  it("keeps late listings and claims from an earlier binding out of the replacement", async () => {
    const oldList = deferred<RepoCheckout[]>();
    const oldClaims = deferred<Claim[]>();
    listWorktrees.mockResolvedValueOnce(ROWS).mockReturnValueOnce(oldList.pending).mockResolvedValueOnce([]);
    const claims = vi.fn(async (path: string): Promise<Claim[]> => path === "/wt/orphan" ? [{ kind: "session", session: 8 }] : []);
    claims.mockImplementationOnce(() => oldClaims.pending);
    await render({ workspace: MULTI, claimsOn: claims });
    expect(claims).toHaveBeenCalledWith("/wt/api");
    listWorktrees.mockResolvedValue([ROWS[1]]);
    const replacement = { ...WEB, folders: [{ id: "remaining", path: WEB.folders[0].path }] };
    await render({ workspace: replacement, claimsOn: claims });
    expect(cells()).toEqual([["/wt/orphan", "kd/orphan", "in use", "2 uncommitted"]]);
    await act(async () => {
      oldList.resolve(OTHER_ROWS);
      oldClaims.resolve([]);
    });
    expect(cells()).toEqual([["/wt/orphan", "kd/orphan", "in use", "2 uncommitted"]]);
  });

  it("ignores an earlier removal result after switching projects and coming back to the same path", async () => {
    const previous = deferred<IntentOutcome>();
    onRemove.mockReturnValueOnce(previous.pending);
    const only = { ...WEB, folders: [{ id: "remaining", path: WEB.folders[0].path }] };
    await render({ workspace: only });
    remove("/wt/orphan");
    await confirm("Remove and lose the changes");
    expect(onRemove).toHaveBeenCalledWith({ folderId: "remaining", path: "/wt/orphan", selection: "original", discardDirty: true });

    await render({ workspace: { ...WEB, id: "ws-2", instance: createWorkspaceInstance() } });
    listWorktrees.mockResolvedValue(ROWS.map((checkout) => ({ ...checkout, selection: "after return" })));
    await render({ workspace: only });
    remove("/wt/orphan");
    await act(async () => previous.resolve(ACCEPTED));
    expect(document.querySelector(".settings__hint[role='status']")).toBeNull();
    expect(listWorktrees).toHaveBeenCalledTimes(3);
    await confirm("Remove and lose the changes");
    expect(onRemove).toHaveBeenNthCalledWith(2, { folderId: "remaining", path: "/wt/orphan", selection: "after return", discardDirty: true });
  });
});
