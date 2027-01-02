// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RepoCheckout, UnheldRemovalRequest, Workspace } from "../../domain/deck";
import type { Claim, IntentOutcome } from "../../domain/lifecycle";
import { createWorkspaceInstance, type WorkspaceRef } from "../../domain/workspaceInstance";
import type { FolderChange } from "../../ipc/generated/lifecycle/FolderChange";
import type { FolderChangePlan } from "../../ipc/generated/lifecycle/FolderChangePlan";
import type { FolderUsage } from "../../ipc/generated/lifecycle/FolderUsage";
import { WorkspacesDialog, type WorkspacesDialogProps } from "./WorkspacesDialog";
import { present } from "@keepdeck/plugin-api/testing";

const ws = (id: string, name: string, over: Partial<Workspace> = {}): Workspace => ({
  id,
  instance: createWorkspaceInstance(),
  name,
  folders: [{ id: "root", path: `/Users/me/${name.toLowerCase()}` }],
  worktreeBaseDir: null,
  panes: [],
  ...over,
});
const DECK = [
  ws("ws-1", "Web"),
  ws("ws-2", "Blog", { archived: { at: new Date(Date.now() - 3 * 86_400_000).toISOString(), phase: "archived" } }),
];
const kernel = { id: "kernel", path: "/projects/kernel" };
const k0 = { id: "k0", path: "/projects/k0" };
const project = ws("ws-b", "Devices", {
  folders: [kernel, k0],
  teams: [{ id: "review", name: "Review", location: { kind: "attached", cwd: k0.path }, source: { folderId: k0.id } }],
});
const inspected = { workspaces: [DECK[0], project], focus: project.id };
const checkout: RepoCheckout = {
  path: "/worktrees/kernel-review", branch: "review", head: "abcd",
  detached: false, locked: false, prunable: false, changed: 0,
  registration: { checkout: "1:3", admin: "1:4" },
};

function deferred<T>() {
  let resolve: ((value: T) => void) | undefined;
  const promise = new Promise<T>((settle) => { resolve = settle; });
  return { promise, resolve: present(resolve, "promise resolver") };
}

describe("WorkspacesDialog", () => {
  let root: Root;
  const acts = {
    onFocus: vi.fn(),
    onRestore: vi.fn(),
    onArchive: vi.fn(),
    onCloseWorkspace: vi.fn(),
    onClose: vi.fn(),
    onUpdate: vi.fn<WorkspacesDialogProps["onUpdate"]>(async () => ({
      kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] },
    })),
    onAddFolder: vi.fn<WorkspacesDialogProps["onAddFolder"]>(async () => ({
      kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] },
    })),
    folderUsage: vi.fn<WorkspacesDialogProps["folderUsage"]>(),
    onDetachFolder: vi.fn<WorkspacesDialogProps["onDetachFolder"]>(),
    previewFolderChange: vi.fn<WorkspacesDialogProps["previewFolderChange"]>(),
    onChangeFolder: vi.fn<WorkspacesDialogProps["onChangeFolder"]>(),
    pickFolder: vi.fn<(title: string) => Promise<string | null>>(() => Promise.resolve("/picked")),
    listWorktrees: vi.fn<(repo: string) => Promise<RepoCheckout[]>>(() => Promise.resolve([])),
    inspectRepo: vi.fn<WorkspacesDialogProps["inspectRepo"]>(async () => ({
      isRepo: false, branch: null, head: null,
    })),
    claimsOn: vi.fn(async (): Promise<Claim[]> => []),
    onRemoveWorktree: vi.fn<(workspace: WorkspaceRef, request: UnheldRemovalRequest) => Promise<IntentOutcome>>(async () => ({
      kind: "accepted",
      op: 1,
      minted: { workspace: null, team: null, panes: [] },
    })),
    onNewTeam: vi.fn<WorkspacesDialogProps["onNewTeam"]>(),
    onChangeTeamDirectory: vi.fn<WorkspacesDialogProps["onChangeTeamDirectory"]>(() => null),
    onOpenTeam: vi.fn(),
    onNewProject: vi.fn(),
  };
  const render = (over: Partial<WorkspacesDialogProps> = {}) =>
    act(async () =>
      root.render(
        createElement(WorkspacesDialog, { workspaces: DECK, activeId: "ws-1", focus: null, canClose: true, creationOpen: false, teamFormOpen: false, ...acts, ...over }),
      ),
    );
  const rows = () => Array.from(document.querySelectorAll<HTMLButtonElement>(".workspaces__row"));
  const removeButtons = () => Array.from(document.querySelectorAll<HTMLButtonElement>("button"))
    .filter((button) => button.textContent === "Remove folder…");
  const removeKernel = () => present(removeButtons().find((button) => button.getAttribute("aria-label")?.includes(kernel.path)), "the kernel folder action");
  const changeKernel = () => present(
    document.querySelector<HTMLButtonElement>(`[aria-label="Change folder… (${kernel.path})"]`),
    "the kernel change folder action",
  );
  const folderDialog = () => document.querySelector<HTMLElement>("[role='dialog'][aria-labelledby]");
  const savedSessions = (path: string) => present(
    Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find((button) =>
      button.getAttribute("aria-label") === `Saved sessions (${path})`),
    `the Saved sessions action for ${path}`,
  );
  const button = (text: string, scope: ParentNode = document) =>
    present(
      Array.from(scope.querySelectorAll<HTMLButtonElement>("button")).find((b) => b.textContent === text),
      `the "${text}" button`,
    );

  beforeEach(() => {
    for (const fn of Object.values(acts)) fn.mockClear();
    acts.folderUsage.mockReset();
    acts.onDetachFolder.mockReset();
    acts.previewFolderChange.mockReset();
    acts.onChangeFolder.mockReset();
    document.body.innerHTML = "";
    root = createRoot(document.body.appendChild(document.createElement("div")));
  });
  afterEach(() => act(() => root.unmount()));

  it("lists every workspace, archived ones under their own heading, and opens a row's page", async () => {
    await render();
    const groups = Array.from(document.querySelectorAll(".workspaces__group")).map((g) =>
      Array.from(g.children).map((part) => part.textContent),
    );
    expect(groups).toEqual([
      ["Active", "1"],
      ["Archived", "1"],
    ]);
    expect(rows().map((row) => row.querySelector(".workspaces__row-name")?.textContent)).toEqual(["Web", "Blog"]);
    expect(document.querySelector(".workspaces__title h3")?.textContent).toBe("Web");
    expect(rows().map((row) => row.title)).toEqual(["Web", "Blog"]);
    act(() => rows()[1].click());
    expect(acts.onFocus).toHaveBeenCalledWith("ws-2");
  });

  it("narrows the list as the search is typed", async () => {
    await render();
    const search = present(document.querySelector<HTMLInputElement>(".workspaces__search"), "the search field");
    act(() => {
      present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "value").set?.call(search, "blo");
      search.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(rows().map((row) => row.querySelector(".workspaces__row-name")?.textContent)).toEqual(["Blog"]);
  });

  it("offers Restore on an archive's page where Archive stands on a page in use, and says nobody is woken", async () => {
    await render({ focus: "ws-2" });
    const banner = present(document.querySelector(".workspaces__banner"), "the archive's banner");
    expect(banner.textContent).toContain("nobody is woken");
    // The archive banner is informational.
    expect(banner.querySelector("button")).toBeNull();
    act(() => button("Restore project").click());
    expect(acts.onRestore).toHaveBeenCalledWith("ws-2");
  });

  it("hands Archive and Close back to the flows that own them", async () => {
    await render();
    // The acts sit beneath the scrolling content, not inside it.
    expect(document.querySelector(".workspaces__pane .workspaces__foot")).toBeNull();
    act(() => button("Archive project").click());
    expect(acts.onArchive).toHaveBeenCalledWith("ws-1");
    act(() => button("Close project…").click());
    expect(acts.onCloseWorkspace).toHaveBeenCalledWith("ws-1");
  });

  it("renames the workspace when its name field is left", async () => {
    await render();
    const field = present(document.querySelector<HTMLInputElement>("input[aria-label='Name']"), "the name field");
    act(() => {
      present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "value").set?.call(field, "Web app");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => {
      field.focus();
      field.blur();
    });
    expect(acts.onUpdate).toHaveBeenCalledWith(DECK[0], { name: "Web app" });
  });

  it("sets and clears the worktree directory without editing folders", async () => {
    acts.pickFolder.mockResolvedValueOnce("/team-worktrees");
    await render();
    await act(async () => button("Choose…").click());
    expect(acts.onUpdate).toHaveBeenCalledExactlyOnceWith(DECK[0], { worktreeBaseDir: "/team-worktrees" });

    const configured = { ...DECK[0], worktreeBaseDir: "/wt" };
    await render({ workspaces: [configured, DECK[1]] });
    await act(async () => button("Clear").click());
    expect(acts.onUpdate).toHaveBeenCalledTimes(2);
    expect(acts.onUpdate).toHaveBeenLastCalledWith(configured, { worktreeBaseDir: "" });
  });

  it("says why an edit was refused", async () => {
    acts.onUpdate.mockResolvedValueOnce({ kind: "refused", refusal: { kind: "notFound" } });
    await render({ workspaces: [{ ...DECK[0], worktreeBaseDir: "/wt" }, DECK[1]] });
    await act(async () => button("Clear").click());
    expect(document.querySelector("[role='alert']")?.textContent).toBe("It is no longer there.");
  });

  it("shows an archive's fields as they are, and offers no edit", async () => {
    await render({ focus: "ws-2" });
    expect(present(document.querySelector<HTMLInputElement>("input[aria-label='Name']"), "the name field").readOnly).toBe(true);
    expect(Array.from(document.querySelectorAll("button")).some((b) => b.textContent === "Choose…")).toBe(false);
    expect(document.body.textContent).toContain("restore it to change it");
  });

  it("sets the mark's letters when that field is left, showing the name's letters until then", async () => {
    await render();
    const field = present(document.querySelector<HTMLInputElement>("input[aria-label='Mark letters']"), "the letters field");
    expect(field.placeholder).toBe("We");
    act(() => {
      present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "value").set?.call(field, "W");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => {
      field.focus();
      field.blur();
    });
    expect(acts.onUpdate).toHaveBeenCalledWith(DECK[0], { mark: "W" });
  });

  it("closes on its ✕", async () => {
    await render();
    act(() => present(document.querySelector<HTMLButtonElement>("[aria-label='Close Projects window']"), "the close window button").click());
    expect(acts.onClose).toHaveBeenCalledOnce();
  });

  it("opens a new team's form on the inspected project's worktree, and comes back to its row", async () => {
    const shown = { ...inspected, listWorktrees: vi.fn(async (path: string) => path === k0.path ? [checkout] : []) };
    await render(shown);
    const opener = () => present(document.querySelector<HTMLButtonElement>(`[aria-label="+ Team (${checkout.path})"]`), "+ Team of the worktree");
    act(() => opener().click());
    expect(acts.onNewTeam).toHaveBeenCalledExactlyOnceWith(
      { id: project.id, instance: project.instance },
      { folderId: k0.id, tree: { path: checkout.path, registration: checkout.registration } },
    );

    await render({ ...shown, teamFormOpen: true });
    await render(shown);
    expect(document.activeElement).toBe(opener());
  });

  it("comes back to a team's row after its directory was changed, wherever the row is by then", async () => {
    const at = (folder: typeof kernel): WorkspacesDialogProps["workspaces"] => [DECK[0], {
      ...project,
      teams: [{ id: "review", name: "Review", location: { kind: "attached", cwd: folder.path }, source: { folderId: folder.id } }],
    }];
    const change = () => present(
      document.querySelector<HTMLButtonElement>('[aria-label="Change working directory for Review"]'), "the team's directory action",
    );
    const folderOf = (node: Element) => node.closest(".workspaces__folder-group")?.querySelector(".workspaces__path")?.textContent;
    await render(inspected);
    const heading = present(
      [...document.querySelectorAll<HTMLButtonElement>(".workspaces__folder-heading")].find((row) => folderOf(row) === kernel.path), "the kernel's heading",
    );
    act(() => heading.click());

    act(() => change().click());
    expect(acts.onChangeTeamDirectory).toHaveBeenCalledExactlyOnceWith(
      { id: project.id, instance: project.instance }, "review", expect.any(Function),
    );
    // Moved into a folder whose teams are folded away.
    await render({ ...inspected, teamFormOpen: true });
    await render({ ...inspected, workspaces: at(kernel), teamFormOpen: true });
    await render({ ...inspected, workspaces: at(kernel) });
    expect(folderOf(change())).toBe(kernel.path);
    expect(document.activeElement).toBe(change());

    // Closed with the request on its way: the row moves under the keyboard.
    act(() => change().click());
    await render({ ...inspected, workspaces: at(kernel), teamFormOpen: true });
    await render({ ...inspected, workspaces: at(kernel) });
    await render({ ...inspected, workspaces: at(k0) });
    expect(folderOf(change())).toBe(k0.path);
    expect(document.activeElement).toBe(change());
  });

  it("returns focus after cancellation and lets the user retry a refused addition", async () => {
    acts.pickFolder.mockResolvedValueOnce(null);
    acts.onAddFolder.mockResolvedValueOnce({ kind: "refused", refusal: { kind: "busy" } });
    await render();
    const add = button("Add folder…");
    await act(async () => {
      add.focus();
      add.click();
      add.blur();
    });
    expect(document.activeElement).toBe(add);
    expect(acts.onAddFolder).not.toHaveBeenCalled();
    await act(async () => add.click());
    expect(document.querySelector("[role='alert']")?.textContent).toBeTruthy();
    await act(async () => add.click());
    expect(acts.onAddFolder).toHaveBeenCalledTimes(2);
    expect(document.querySelector("[role='alert']")).toBeNull();
  });

  it.each(["another project", "a new instance of the same project"])("discards a late choice after opening %s", async (destination) => {
    const late = deferred<string | null>();
    acts.pickFolder.mockReturnValueOnce(late.promise);
    const inspected = ws("inspected", "Inspected");
    const workspaces = [DECK[0], inspected];
    await render({ workspaces });
    act(() => button("Add folder…").click());

    if (destination === "another project") {
      await render({ workspaces, focus: inspected.id });
      await render({ workspaces });
    } else {
      await render({ workspaces: [{ ...DECK[0], instance: createWorkspaceInstance() }, inspected] });
    }
    await act(async () => late.resolve("/picked"));
    expect(acts.onAddFolder).not.toHaveBeenCalled();
    expect(button("Add folder…").getAttribute("aria-disabled")).toBe("false");
    expect(document.querySelector("[role='alert']")).toBeNull();
  });

  it("adds only to the inspected project and discards a refusal once that page closes", async () => {
    const late = deferred<IntentOutcome>();
    const inspected = ws("inspected", "Inspected");
    const workspaces = [DECK[0], inspected];
    acts.onAddFolder.mockReturnValueOnce(late.promise);
    await render({ workspaces, focus: inspected.id });
    await act(async () => button("Add folder…").click());
    expect(acts.onAddFolder).toHaveBeenCalledExactlyOnceWith({ id: inspected.id, instance: inspected.instance }, "/picked");
    await render({ workspaces });
    await act(async () => late.resolve({ kind: "refused", refusal: { kind: "busy" } }));
    expect(acts.onUpdate).not.toHaveBeenCalled();
    expect(document.querySelector("[role='alert']")).toBeNull();
    expect(button("Add folder…").getAttribute("aria-disabled")).toBe("false");
  });

  it("blocks removing the only folder when a current or closed session uses it", async () => {
    acts.folderUsage.mockResolvedValueOnce({
      kind: "inUse",
      users: [
        { kind: "pane", pane: "pane-1", team: "review", conversation: null, path: checkout.path },
        { kind: "session", conversation: { agent: "claude-code", session: "Review" }, path: checkout.path },
      ],
    });
    await render({
      ...inspected,
      workspaces: [DECK[0], {
        ...project,
        folders: [kernel],
        teams: [{ id: "review", name: "Review", location: { kind: "attached", cwd: checkout.path }, source: { folderId: kernel.id } }],
      }],
    });
    expect(acts.folderUsage).not.toHaveBeenCalled();
    await act(async () => removeKernel().click());
    expect(acts.folderUsage).toHaveBeenCalledExactlyOnceWith({ id: project.id, instance: project.instance }, kernel.id);
    const dialog = present(folderDialog(), "the folder in use dialog");
    const users = [...dialog.querySelectorAll("li")].map((row) => [row.querySelector("strong")?.textContent, row.textContent?.endsWith(checkout.path)]);
    expect(users).toEqual([["Review · Session start", true], ["Saved session", true]]);
    expect(dialog.textContent).toContain(kernel.path);
    expect([...dialog.querySelectorAll("button")].map((button) => button.textContent)).toEqual(["Back to folders"]);
    await act(async () => button("Back to folders").click());
    expect(document.activeElement).toBe(removeKernel());
    expect(acts.onDetachFolder).not.toHaveBeenCalled();
  });

  it("keeps a team's old start under its original folder after the team moves", async () => {
    const recorded = {
      kind: "inUse",
      users: [{ kind: "pane", pane: "pane-1", team: "review", conversation: null, path: kernel.path }],
    } satisfies FolderUsage;
    acts.folderUsage.mockResolvedValue(recorded);
    await render(inspected);
    const opener = savedSessions(kernel.path);
    const kernelGroup = present(opener.closest(".workspaces__folder-group"), "the kernel group");
    const k0Group = present(savedSessions(k0.path).closest(".workspaces__folder-group"), "the k0 group");
    expect(kernelGroup.querySelector("[aria-label='Open team Review']")).toBeNull();
    expect(k0Group.querySelector("[aria-label='Open team Review']")).not.toBeNull();
    expect(acts.folderUsage).not.toHaveBeenCalled();
    await act(async () => opener.click());
    expect(acts.folderUsage).toHaveBeenCalledExactlyOnceWith({ id: project.id, instance: project.instance }, kernel.id);
    expect(folderDialog()?.querySelector("li")?.textContent).toContain("Previous session start");
    expect(folderDialog()?.querySelector("li")?.textContent).toContain(kernel.path);
    act(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true })));
    expect(folderDialog()).toBeNull();
    expect(document.activeElement).toBe(opener);
    expect(document.querySelector(".workspaces__row[aria-current='true']")?.getAttribute("title")).toBe(project.name);
    expect(acts.onFocus).not.toHaveBeenCalled();
    expect(acts.onUpdate).not.toHaveBeenCalled();
    expect(acts.onDetachFolder).not.toHaveBeenCalled();
    expect(acts.onOpenTeam).not.toHaveBeenCalled();

    await act(async () => opener.click());
    const link = present(folderDialog()?.querySelector<HTMLButtonElement>("[aria-label='Open team Review']"), "the recorded team link");
    act(() => link.click());
    expect(acts.onOpenTeam).toHaveBeenCalledExactlyOnceWith(project.id, "review");
  });

  it("shows an old checkout and a path with no proven team in the project's only folder", async () => {
    const debugPath = "/worktrees/kernel-debug";
    const single: Workspace = {
      ...project,
      folders: [kernel],
      teams: [{ id: "review", name: "Review", location: { kind: "attached", cwd: checkout.path } }],
    };
    acts.listWorktrees.mockResolvedValueOnce([checkout, { ...checkout, path: debugPath, branch: "debug" }]);
    acts.folderUsage.mockResolvedValueOnce({
      kind: "unknown",
      users: [
        { kind: "team", team: "review", path: checkout.path },
        { kind: "pane", pane: "pane-1", team: "review", conversation: null, path: debugPath },
        { kind: "session", conversation: { agent: "claude-code", session: "Review" }, path: "/worktrees/closed" },
      ],
    });
    await render({ workspaces: [single], activeId: single.id });
    await act(async () => savedSessions(kernel.path).click());
    const dialog = present(folderDialog(), "the saved sessions dialog");
    expect(dialog.querySelector("[role='alert']")?.textContent).toContain("could not verify");
    const rows = [...dialog.querySelectorAll("li")];
    expect(rows[0].textContent).toContain(checkout.path);
    expect(rows[0].querySelector("button")).toBeNull();
    expect(rows[1].textContent).toContain(debugPath);
    expect(rows[2].textContent).toContain("/worktrees/closed");
    expect(rows[2].textContent).not.toContain("Review");
    expect(rows[2].querySelector("button")).toBeNull();
  });

  it("ignores a delayed Saved sessions result once another project is inspected", async () => {
    const late = deferred<FolderUsage>();
    const web = DECK[0].folders[0].path;
    const currentProject: Workspace = {
      ...DECK[0],
      teams: [{ id: "current", name: "Current", location: { kind: "attached", cwd: web } }],
    };
    const workspaces = [currentProject, project];
    acts.folderUsage.mockReturnValueOnce(late.promise).mockResolvedValueOnce({
      kind: "inUse",
      users: [{ kind: "team", team: "current", path: web }],
    });
    await render({ workspaces, focus: project.id });
    act(() => savedSessions(kernel.path).click());
    await render({ workspaces, focus: currentProject.id });
    await act(async () => savedSessions(web).click());
    await act(async () => late.resolve({
      kind: "inUse",
      users: [{ kind: "session", conversation: { agent: "claude-code", session: "a" }, path: checkout.path }],
    }));
    expect(folderDialog()?.textContent).toContain("Current · Working directory");
    expect(folderDialog()?.textContent).toContain("No previous session starts found.");
    expect(folderDialog()?.textContent).not.toContain(checkout.path);
  });

  it("requires a fresh check when usage is incomplete or the check fails, and Escape returns to the folder", async () => {
    acts.folderUsage
      .mockResolvedValueOnce({ kind: "unknown", users: [{ kind: "team", team: "review", path: checkout.path }] })
      .mockRejectedValueOnce(new Error("IPC unavailable"))
      .mockResolvedValueOnce({ kind: "free" });
    await render(inspected);
    const opener = removeKernel();
    await act(async () => opener.click());
    expect(folderDialog()?.querySelector("[role='alert']")?.textContent).toContain("could not verify");
    expect(folderDialog()?.textContent).toContain(checkout.path);
    await act(async () => button("Check again").click());
    expect(folderDialog()?.querySelector("[role='alert']")?.textContent).toContain("Could not check");
    await act(async () => button("Check again").click());
    expect(document.activeElement).toBe(button("Cancel"));
    act(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true })));
    expect(folderDialog()).toBeNull();
    expect(document.activeElement).toBe(opener);
    expect(acts.onClose).not.toHaveBeenCalled();
    expect(acts.onDetachFolder).not.toHaveBeenCalled();
  });

  it.each(["another project", "a new instance of the same project"])("discards a delayed Free after switching to %s", async (destination) => {
    const late = deferred<FolderUsage>();
    acts.folderUsage.mockReturnValueOnce(late.promise);
    await render(inspected);
    act(() => removeKernel().click());
    if (destination === "another project") {
      await render({ ...inspected, focus: DECK[0].id });
      await render(inspected);
    } else {
      await render({ ...inspected, workspaces: [DECK[0], { ...project, instance: createWorkspaceInstance() }] });
    }
    await act(async () => late.resolve({ kind: "free" }));
    expect(folderDialog()).toBeNull();
    expect(removeButtons()).toHaveLength(2);
    expect(acts.onDetachFolder).not.toHaveBeenCalled();
  });

  it("reports a hold found at confirmation and keeps both folders", async () => {
    acts.folderUsage.mockResolvedValueOnce({ kind: "free" });
    acts.onDetachFolder.mockResolvedValueOnce({ kind: "refused", refusal: { kind: "locationHeld" } });
    await render(inspected);
    await act(async () => removeKernel().click());
    await act(async () => button("Remove folder").click());
    expect(acts.onDetachFolder).toHaveBeenCalledExactlyOnceWith({ id: project.id, instance: project.instance }, kernel.id);
    expect(folderDialog()?.querySelector("[role='alert']")?.textContent).toContain("That place is taken");
    expect(folderDialog()?.querySelector("h2")?.textContent).toBe("Folder in use");
    await act(async () => button("Back to folders").click());
    expect(removeButtons()).toHaveLength(2);
    expect(document.activeElement).toBe(removeKernel());
  });

  it("removes the last free folder once, waits for the save, and keeps focus in the empty project", async () => {
    const saved = deferred<IntentOutcome>();
    const single: Workspace = { ...project, folders: [kernel], teams: [] };
    acts.folderUsage.mockResolvedValueOnce({ kind: "free" });
    acts.onDetachFolder.mockReturnValueOnce(saved.promise);
    acts.listWorktrees.mockImplementationOnce(async () => [checkout]);
    await render({ ...inspected, workspaces: [DECK[0], single] });
    await act(async () => removeKernel().click());
    expect(folderDialog()?.querySelector("li")?.textContent).toBe(checkout.path);
    expect(folderDialog()?.textContent).toContain("Devices will have 0 folders.");
    expect(folderDialog()?.textContent).toContain("All files and worktrees stay on disk. Tasks and history stay in the project.");
    act(() => {
      const confirm = button("Remove folder");
      confirm.click();
      confirm.click();
    });
    expect(acts.onDetachFolder).toHaveBeenCalledExactlyOnceWith({ id: project.id, instance: project.instance }, kernel.id);
    // The page drops the folder before the save is answered: the question keeps
    // what it showed, and neither act can be pressed again.
    await render({ ...inspected, workspaces: [DECK[0], { ...single, folders: [] }] });
    expect(folderDialog()?.querySelector(".kd-sr[role='status']")?.textContent).toContain("Waiting");
    expect(folderDialog()?.textContent).toContain("Devices will have 0 folders.");
    expect(folderDialog()?.querySelector("li")?.textContent).toBe(checkout.path);
    act(() => button("Cancel").click());
    act(() => button("Removing…").click());
    expect(acts.onDetachFolder).toHaveBeenCalledOnce();
    expect([button("Cancel"), button("Removing…")].map((act) => act.getAttribute("aria-disabled"))).toEqual(["true", "true"]);
    expect(document.querySelector(".workspaces__folder-toolbar [role='status']")).toBeNull();
    await act(async () => saved.resolve({ kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } }));
    expect(folderDialog()).toBeNull();
    expect(removeButtons()).toHaveLength(0);
    expect(document.querySelector(".workspaces__facts")?.textContent).toBe("0 folders · 0 teams");
    expect(button("Add folder…").disabled).toBe(false);
    expect(document.activeElement).toBe(document.querySelector(".workspaces__folder-toolbar h4"));
    expect(acts.onClose).not.toHaveBeenCalled();
  });

  it("applies only the latest reviewed selection and refreshes the replaced folder after saving", async () => {
    const from = { ...kernel, identity: "original" };
    const single: Workspace = { ...project, folders: [from], teams: [] };
    const old = deferred<FolderChange>();
    const saving = deferred<IntentOutcome>();
    const selected = { id: "replacement", path: "/projects/replacement" };
    const plan: FolderChangePlan = {
      page: 1, seq: 1, workspace: single.id, instance: single.instance, from,
      selected, resolved: selected.path, selectedKey: "replacement", linkedKeys: {},
      action: "replace", users: [], previousLinked: [checkout.path], linked: [],
    };
    acts.pickFolder.mockResolvedValueOnce("/projects/stale").mockResolvedValueOnce(selected.path);
    acts.previewFolderChange.mockReturnValueOnce(old.promise).mockResolvedValueOnce({ kind: "plan", plan });
    acts.onChangeFolder.mockReturnValueOnce(saving.promise);
    await render({ workspaces: [single], activeId: single.id });
    await act(async () => changeKernel().click());
    await act(async () => button("Choose…", present(folderDialog(), "the folder change dialog")).click());
    await act(async () => old.resolve({
      kind: "plan",
      plan: { ...plan, selected: { id: "stale", path: "/projects/stale" }, resolved: "/projects/stale" },
    }));
    expect(acts.previewFolderChange).toHaveBeenLastCalledWith({ id: single.id, instance: single.instance }, from, selected.path);
    expect(acts.onChangeFolder).not.toHaveBeenCalled();
    act(() => {
      const confirm = button("Replace folder");
      confirm.click();
      confirm.click();
    });
    expect(acts.onChangeFolder).toHaveBeenCalledExactlyOnceWith(plan);
    await render({ workspaces: [{ ...single, folders: [selected] }], activeId: single.id });
    await act(async () => saving.resolve({ kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } }));
    expect(folderDialog()).toBeNull();
    expect(acts.listWorktrees).toHaveBeenLastCalledWith(selected.path);
    expect(savedSessions(selected.path).isConnected).toBe(true);
    expect(document.activeElement).toBe(document.querySelector(".workspaces__folder-toolbar h4"));
  });

  it.each(["another project", "a new folder ID at the same path"])(
    "discards a late folder-change plan after %s",
    async (destination) => {
      const pending = deferred<FolderChange>();
      acts.previewFolderChange.mockReturnValueOnce(pending.promise);
      await render(inspected);
      await act(async () => changeKernel().click());
      if (destination === "another project") {
        await render({ ...inspected, focus: DECK[0].id });
      } else {
        await render({ ...inspected, workspaces: [DECK[0], { ...project, folders: [{ ...kernel, id: "new-kernel" }, k0] }] });
      }
      const selected = { id: "replacement", path: "/projects/replacement" };
      await act(async () => pending.resolve({
        kind: "plan",
        plan: {
          page: 1, seq: 1, workspace: project.id, instance: project.instance, from: kernel,
          selected, resolved: selected.path, selectedKey: "replacement", linkedKeys: {},
          action: "replace", users: [], previousLinked: [], linked: [],
        },
      }));
      expect(folderDialog()).toBeNull();
      expect(acts.onChangeFolder).not.toHaveBeenCalled();
    },
  );
});
