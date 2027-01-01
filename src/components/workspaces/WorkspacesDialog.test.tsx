// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  ProjectFolder,
  RepoCheckout,
  UnheldRemovalRequest,
  Workspace,
} from "../../domain/deck";
import type { Claim, IntentOutcome } from "../../domain/lifecycle";
import { createWorkspaceInstance, type WorkspaceRef } from "../../domain/workspaceInstance";
import { WorkspacesDialog, type WorkspacesDialogProps } from "./WorkspacesDialog";
import { present } from "@keepdeck/plugin-api/testing";

const ws = (id: string, name: string, over: Partial<Workspace> = {}): Workspace => ({
  id,
  instance: createWorkspaceInstance(),
  name,
  cwd: `/Users/me/${name.toLowerCase()}`,
  worktreeBaseDir: null,
  panes: [],
  ...over,
});
const DECK = [
  ws("ws-1", "Web"),
  ws("ws-2", "Blog", { archived: { at: new Date(Date.now() - 3 * 86_400_000).toISOString(), phase: "archived" } }),
];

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
    onNewTeam: vi.fn(),
    onOpenTeam: vi.fn(),
  };
  const render = (over: Partial<WorkspacesDialogProps> = {}) =>
    act(async () =>
      root.render(
        createElement(WorkspacesDialog, { workspaces: DECK, activeId: "ws-1", focus: null, canClose: true, ...acts, ...over }),
      ),
    );
  const rows = () => Array.from(document.querySelectorAll<HTMLButtonElement>(".workspaces__row"));
  const button = (text: string) =>
    present(
      Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find((b) => b.textContent === text),
      `the "${text}" button`,
    );

  beforeEach(() => {
    for (const fn of Object.values(acts)) fn.mockClear();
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
    expect(rows()[0].querySelector(".workspaces__row-meta")?.textContent).toBe("0 teams");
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
    // The banner says; the foot acts — beside Close, as Archive does.
    expect(banner.querySelector("button")).toBeNull();
    const foot = present(document.querySelector(".workspaces__page > .workspaces__foot"), "the page's foot");
    expect(Array.from(foot.querySelectorAll("button")).map((b) => b.textContent)).toEqual(["Restore", "Close workspace", "Done"]);
    act(() => button("Restore").click());
    expect(acts.onRestore).toHaveBeenCalledWith("ws-2");
  });

  it("hands Archive and Close back to the flows that own them", async () => {
    await render();
    // The acts sit beneath the scrolling content, not inside it.
    expect(document.querySelector(".workspaces__pane .workspaces__foot")).toBeNull();
    const foot = present(document.querySelector(".workspaces__page > .workspaces__foot"), "the page's foot");
    expect(Array.from(foot.querySelectorAll("button")).map((b) => b.textContent)).toEqual(["Archive", "Close workspace", "Done"]);
    act(() => button("Archive").click());
    expect(acts.onArchive).toHaveBeenCalledWith("ws-1");
    act(() => button("Close workspace").click());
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

  it("keeps the project folder while setting or clearing the worktree directory", async () => {
    await render();
    await act(async () => button("Choose…").click());
    expect(acts.pickFolder).toHaveBeenCalledWith("Choose where new teams' worktrees go");
    expect(acts.onUpdate).toHaveBeenCalledExactlyOnceWith(DECK[0], { worktreeBaseDir: "/picked" });
    expect(document.querySelector(".workspaces__folder-groups")?.textContent).toContain(DECK[0].cwd);

    await render({ workspaces: [{ ...DECK[0], worktreeBaseDir: "/wt" }, DECK[1]] });
    await act(async () => button("Clear").click());
    expect(acts.onUpdate).toHaveBeenCalledWith({ ...DECK[0], worktreeBaseDir: "/wt" }, { worktreeBaseDir: "" });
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
    act(() => present(document.querySelector<HTMLButtonElement>("[aria-label='Close Projects']"), "the close button").click());
    expect(acts.onClose).toHaveBeenCalledOnce();
  });

  it("adds k0 and a plain folder to the inspected project and keeps all six teams under the kernel", async () => {
    const names = ["mainline research", "research team", "k0 team", "mesa", "mainline claude", "fun"];
    const cwd = "/projects/SmokeR24.1-kernel";
    const paths = ["/projects/k0", "/projects/MiPad-notes"];
    const smoke = ws("ws-smoke", "SmokeR24.1", {
      cwd,
      teams: names.map((name, i) => ({ id: `team-${i}`, name, location: { kind: "attached", cwd } })),
    });
    let updated = smoke;
    const inspectRepo: WorkspacesDialogProps["inspectRepo"] = async (path) => ({
      isRepo: path !== paths[1],
      branch: path === cwd ? "mainline" : path === paths[0] ? "main" : null,
      head: null,
    });
    const onAddFolder = vi.fn<WorkspacesDialogProps["onAddFolder"]>(async (ref, path) => {
      expect(ref).toEqual({ id: smoke.id, instance: smoke.instance });
      const folders: readonly ProjectFolder[] = updated.folders ?? [{ id: "root", path: cwd }];
      updated = { ...updated, folders: [...folders, { id: path, path }] };
      return { kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } };
    });
    const show = () => render({
      workspaces: [DECK[0], updated], focus: smoke.id, inspectRepo, onAddFolder,
    });
    const groups = () => Array.from(document.querySelectorAll(".workspaces__folder-group"));
    const teams = (group: Element) => Array.from(group.querySelectorAll(".workspaces__folder-team button")).map((row) => row.textContent);

    await show();
    for (const path of paths) {
      acts.pickFolder.mockResolvedValueOnce(path);
      await act(async () => button("Add folder…").click());
      await show();
    }

    expect(rows().find((row) => row.getAttribute("aria-current") === "true")?.title).toBe("SmokeR24.1");
    expect(document.querySelector(".workspaces__facts")?.textContent).toBe("3 folders · 6 teams");
    expect(groups().map((group) => group.querySelector(".workspaces__path")?.textContent)).toEqual([cwd, ...paths]);
    expect(groups().map(teams)).toEqual([names, [], []]);
    expect(groups().map((group) => group.querySelector(".worktrees__branch-name")?.textContent)).toEqual(["mainline", "main", undefined]);
    expect(groups()[1].textContent).toContain("No teams assigned");
    expect(groups()[2].textContent).toContain("No teams assigned");
    expect(acts.onUpdate).not.toHaveBeenCalled();
    await act(async () => button("k0 team").click());
    expect(acts.onOpenTeam).toHaveBeenCalledExactlyOnceWith(smoke.id, "team-2");
  });

  it("keeps the folder list on cancellation or refusal and allows retry", async () => {
    const paths = () => Array.from(document.querySelectorAll(".workspaces__folder-group .workspaces__path")).map((row) => row.textContent);
    acts.pickFolder.mockResolvedValueOnce(null).mockResolvedValueOnce("/picked");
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
    expect(paths()).toEqual([DECK[0].cwd]);
    await act(async () => add.click());
    expect(document.querySelector("[role='alert']")?.textContent).toBeTruthy();
    expect(paths()).toEqual([DECK[0].cwd]);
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

  it("keeps a late refusal on the initiating page when the inspected project changes", async () => {
    const late = deferred<IntentOutcome>();
    const inspected = ws("inspected", "Inspected");
    const workspaces = [DECK[0], inspected];
    acts.onAddFolder.mockReturnValueOnce(late.promise);
    await render({ workspaces, focus: inspected.id });
    await act(async () => button("Add folder…").click());
    expect(acts.onAddFolder).toHaveBeenCalledExactlyOnceWith({ id: inspected.id, instance: inspected.instance }, "/picked");

    await render({ workspaces });
    await act(async () => late.resolve({ kind: "refused", refusal: { kind: "busy" } }));
    expect(document.querySelector("[role='alert']")).toBeNull();
    expect(button("Add folder…").getAttribute("aria-disabled")).toBe("false");
  });
});
