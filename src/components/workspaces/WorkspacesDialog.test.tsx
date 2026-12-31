// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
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
    pickFolder: vi.fn<(title: string) => Promise<string | null>>(() => Promise.resolve("/picked")),
    listWorktrees: vi.fn<(repo: string) => Promise<RepoCheckout[]>>(() => Promise.resolve([])),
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
        createElement(WorkspacesDialog, { lockedRoots: [], workspaces: DECK, activeId: "ws-1", focus: null, canClose: true, ...acts, ...over }),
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
    // A row in use says nothing beside its name; every row names itself in
    // full on hover.
    expect(rows()[0].querySelector(".workspaces__row-meta")).toBeNull();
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
    expect(Array.from(foot.querySelectorAll("button")).map((b) => b.textContent)).toEqual(["Restore", "Close workspace"]);
    act(() => button("Restore").click());
    expect(acts.onRestore).toHaveBeenCalledWith("ws-2");
  });

  it("hands Archive and Close back to the flows that own them", async () => {
    await render();
    // The acts sit beneath the scrolling content, not inside it.
    expect(document.querySelector(".workspaces__pane .workspaces__foot")).toBeNull();
    const foot = present(document.querySelector(".workspaces__page > .workspaces__foot"), "the page's foot");
    expect(Array.from(foot.querySelectorAll("button")).map((b) => b.textContent)).toEqual(["Archive", "Close workspace"]);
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

  it("moves an empty workspace's folder through the picker, and sets or clears its worktree folder", async () => {
    await render();
    await act(async () => button("Choose…").click());
    expect(acts.pickFolder).toHaveBeenCalledWith("Choose the workspace's working directory");
    expect(acts.onUpdate).toHaveBeenCalledWith(DECK[0], { cwd: "/picked" });

    await render({ workspaces: [{ ...DECK[0], worktreeBaseDir: "/wt" }, DECK[1]] });
    await act(async () => button("Clear").click());
    expect(acts.onUpdate).toHaveBeenCalledWith({ ...DECK[0], worktreeBaseDir: "/wt" }, { worktreeBaseDir: "" });
  });

  it("keeps the folder of a workspace that has teams, and says why", async () => {
    await render({ lockedRoots: ["ws-1"], workspaces: [ws("ws-1", "Web", { teams: [{ id: "t1", name: "api", location: { kind: "attached", cwd: "/wt/api" } }] }), DECK[1]] });
    expect(document.querySelector("[aria-label=\"Choose the workspace's working directory\"]")).toBeNull();
    expect(document.body.textContent).toContain("Can be changed only while the workspace has no teams and no agents.");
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
    act(() => present(document.querySelector<HTMLButtonElement>("[aria-label='Close workspaces']"), "the close button").click());
    expect(acts.onClose).toHaveBeenCalledOnce();
  });
});
