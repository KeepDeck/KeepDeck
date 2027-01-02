// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement, Fragment } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { startDeck, type Deck } from "../testing/host/deck";
import { useHost } from "../testing/host/host";
import { renderInPage } from "../testing/host/page";
import { flushed } from "../testing/host/stage";
import type { AgentDialogOpening } from "./useAgentDialog";

const text = () => document.body.textContent ?? "";
const buttonOf = (label: string) => [...document.querySelectorAll<HTMLButtonElement>("button")].find((row) => row.textContent === label);
const input = (label: string) => document.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`);
const ready = (label: string) => () => buttonOf(label)?.disabled === false;
const press = (label: string) => act(async () => {
  const button = buttonOf(label);
  if (!button) throw new Error(`no button ${label}`);
  button.click();
});
const type = (label: string, value: string) => act(async () => {
  const field = input(label);
  if (!field) throw new Error(`no field ${label}`);
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(field, value);
  field.dispatchEvent(new Event("input", { bubbles: true }));
});
/** The row of the directory at `path`. */
const rowOf = (path: string) => [...document.querySelectorAll<HTMLButtonElement>(".team-place__row--choice")]
  .find((row) => row.querySelector(".team-place__where-path")?.textContent === path);
/** The check's word said for the row at `path`. The row itself also holds every
 * word it could say, hidden, to keep its height. */
const saidOf = (path: string) =>
  rowOf(path)?.closest(".team-place__group")?.querySelector('[role="status"]')?.textContent;
const pick = (path: string) => act(async () => {
  const row = rowOf(path);
  if (!row) throw new Error(`no row ${path}`);
  row.click();
});
/** What the system's folder dialog answers. */
let chosen: string | null = null;

describe("the new team form, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;
  let unmount: (() => void) | null = null;
  afterEach(() => {
    unmount?.();
    unmount = null;
    chosen = null;
    deck?.dispose();
    deck = null;
  });

  const git = (cwd: string, ...args: string[]) => execFileSync("git", args, {
    cwd, stdio: "pipe", env: { PATH: process.env.PATH, HOME: host().home, GIT_CONFIG_NOSYSTEM: "1" },
  }).toString();
  const init = (cwd: string, branch: string) => {
    mkdirSync(cwd);
    git(cwd, "init", "-q", "-b", branch);
    git(cwd, "-c", "user.name=kd", "-c", "user.email=kd@localhost", "commit", "-q", "--allow-empty", "-m", "init");
  };

  /** The dialog and its question as the app shows them, over the deck's own
   * controller hook. Gives the way to open it. */
  async function formOn(d: Deck): Promise<(opening?: AgentDialogOpening) => Promise<void>> {
    const { dialogPlace, dialogTarget, useAgentDialog } = await import("./useAgentDialog");
    const { useDeck } = await import("./useDeck");
    const { useAgentsFrom } = await import("./useAgents");
    const { useRoleChoice } = await import("./useRosterAnswers");
    const { AgentDialog } = await import("../components/project/AgentDialog");
    const { ConfirmDialog } = await import("../ui/ConfirmDialog");
    const { sharedDirectoryAsk } = await import("../presentation/sharedDirectoryMessage");
    const fail = (message: string) => { throw new Error(message); };
    const notices = { onResumeFailed: fail, onForkFailed: fail, onCreateFailed: fail, onTeamFailed: fail, onPlaceFailed: fail };
    let open = async (_opening?: AgentDialogOpening) => {};
    unmount = await renderInPage(d, function Page() {
      const shown = useDeck(d.runtime.deckStore);
      const { agents } = useAgentsFrom(d.runtime.plugins);
      const roles = useRoleChoice([]);
      const flow = useAgentDialog(shown, agents, notices, {}, d.runtime.agentDoors, d.runtime.sessionIndex.storeId, () => false, d.runtime.modelCatalogs);
      open = (opening) => flow.openFor(d.project(), opening);
      const { dialog, sharedAsk } = flow;
      return createElement(Fragment, null,
        dialog && createElement(AgentDialog, {
          ...dialog, target: dialogTarget(dialog, shown.projects), teamPlace: dialogPlace(dialog, shown.projects, new Map()), journal: {}, roles, placeReads: flow.placeReads, pickFolder: async () => chosen,
          searchSessions: flow.searchSessions, sessionClaim: flow.sessionClaim, liveOutside: async (): Promise<{ ok: false }> => ({ ok: false }),
          models: { lastModels: {}, askModels: flow.askModels },
          onConfirm: flow.confirm, onCancel: flow.cancel, onYoloChange: flow.yoloToggled,
        }),
        sharedAsk && createElement(ConfirmDialog, { ...sharedDirectoryAsk(sharedAsk), onConfirm: sharedAsk.confirm, onCancel: sharedAsk.cancel }));
    });
    return (opening) => act(async () => open(opening));
  }

  it("makes the team in the folder picked last, once its users are agreed to", async () => {
    const h = host();
    const kernel = join(h.work, "kernel");
    const k0 = join(h.work, "k0");
    init(kernel, "mainline");
    init(k0, "main");
    git(kernel, "worktree", "add", "-q", "-b", "uart", join(h.trees, "uart"));
    const kernelTrees = git(kernel, "worktree", "list", "--porcelain");
    const deckFile = join(h.home, "deck.json");
    const main = { kind: "main", folderId: "k0" };
    writeFileSync(deckFile, JSON.stringify({
      version: 19, minVersion: 19, activeId: "ws-1",
      workspaces: [{
        id: "ws-1", name: "Mi Pad", cwd: kernel, worktreeBaseDir: null,
        folders: [{ id: "kernel", path: kernel }, { id: "k0", path: k0 }],
        teams: [{ id: "team-1", name: "bootloader", cwd: k0, target: main }], panes: [],
      }],
    }));
    const d = deck = await startDeck(h);
    await h.until("the project is published", () => d.decided());
    const openForm = await formOn(d);
    const teams = () => (d.project().teams ?? []).map(({ name }) => name);

    const trees = h.hold({ request: "worktree_list", carrying: kernel });
    await openForm();
    expect(ready("Create team")()).toBe(false);
    await type("Team name", "handoff");
    await act(async () => { await trees.caught; });
    await pick(k0);
    await h.until("k0 is read", ready("Create team"));
    // The kernel's late list adds its row and takes nothing from k0.
    const uart = join(h.trees, "uart");
    await act(async () => trees.release());
    await h.until("the kernel's worktree is listed", () => rowOf(uart) !== undefined);
    expect(rowOf(uart)?.textContent).toContain("worktree of kernel");
    expect(rowOf(uart)?.getAttribute("aria-pressed")).toBe("false");
    expect(rowOf(k0)?.getAttribute("aria-pressed")).toBe("true");

    // Back keeps the form, and makes nothing.
    await press("Create team");
    await h.until("the users are shown", () => text().includes("Share this directory?"));
    expect(text()).toContain(k0);
    expect(text()).toContain("bootloader");
    await press("Back");
    expect(input("Team name")?.value).toBe("handoff");
    expect(teams()).toEqual(["bootloader"]);

    // Another team comes to k0 while the question stands.
    await press("Create team");
    await h.until("the users are shown again", () => text().includes("Share this directory?"));
    const shown = await d.runtime.previewTeamTarget(d.project(), "k0", { kind: "main" });
    if (shown.kind !== "ready") throw new Error(JSON.stringify(shown));
    const late = await d.runtime.orchestrator.createTeam({
      project: d.project(), name: "late", site: { kind: "checked", checked: shown.checked, users: shown.users, share: true },
    });
    expect(late.kind).toBe("accepted");
    await h.until("it stands", () => teams().includes("late") && d.decided());
    await press("Share directory");
    await h.until("the old consent is refused in the form", () => document.querySelector('form [role="alert"]') !== null);
    expect(teams()).toEqual(["bootloader", "late"]);
    expect(input("Team name")?.value).toBe("handoff");

    await h.until("the folder is read again", ready("Create team"));
    await press("Create team");
    await h.until("the new users are shown", () => text().includes("Share this directory?") && text().includes("late"));
    await press("Share directory");
    await h.until("the form closes on the team", () => document.querySelector("form") === null);
    expect(teams()).toEqual(["bootloader", "late", "handoff"]);
    expect(d.project().panes).toEqual([]);

    // A worktree of k0, at the lifecycle's own place.
    await openForm();
    await type("Team name", "review");
    await pick(k0);
    await h.until("k0 is read", ready("Create team"));
    await press("Create worktree…");
    await h.until("the place is suggested", ready("Create worktree & team"));
    expect(input("New branch")?.value).toBe("kd/k0/1");
    const made = join(h.work, "kd-k0-1");
    expect(input("Worktree path")?.value).toBe(made);
    await press("Create worktree & team");
    await h.until("the team is in its worktree", () =>
      d.project().teams?.find(({ name }) => name === "review")?.location.kind === "attached" && h.journalEmpty());

    // That worktree, picked for one more team.
    await openForm();
    await type("Team name", "pair");
    await h.until("its worktree is listed", () => rowOf(made) !== undefined);
    await pick(made);
    await press("Create team");
    await h.until("the worktree's users are shown", () => text().includes("Share this directory?"));
    await press("Back");
    expect(rowOf(made)?.getAttribute("aria-pressed")).toBe("true");
    expect(teams()).not.toContain("pair");
    await press("Create team");
    await h.until("the worktree's users are shown again", () => text().includes("Share this directory?"));
    await press("Share directory");
    await h.until("the form closes on the second team", () => document.querySelector("form") === null);
    await d.deckSaved();
    const linked = { cwd: made, branch: "kd/k0/1", source: { folderId: "k0", registration: expect.any(Object) } };
    const plain = { cwd: k0, source: { folderId: "k0" } };
    expect(JSON.parse(readFileSync(deckFile, "utf8")).projects[0]).toMatchObject({
      teams: [
        { name: "bootloader" }, { name: "late", ...plain }, { name: "handoff", ...plain },
        { name: "review", ...linked }, { name: "pair", ...linked },
      ],
      panes: [],
    });
    expect(git(k0, "worktree", "list", "--porcelain").match(/^worktree .*/gm)).toEqual([`worktree ${k0}`, `worktree ${made}`]);
    expect(git(kernel, "worktree", "list", "--porcelain")).toBe(kernelTrees);
  });

  it("starts a project with no folder in one its first team brings, and adds none for a worktree of it", async () => {
    const h = host();
    const kernel = join(h.work, "kernel");
    const uart = join(h.trees, "uart");
    init(kernel, "mainline");
    git(kernel, "worktree", "add", "-q", "-b", "uart", uart);
    const d = deck = await startDeck(h);
    const made = await d.runtime.orchestrator.createProject({ name: "Mi Pad", folders: [], worktreeBaseDir: null });
    expect(made.kind).toBe("accepted");
    await h.until("the project is published", () => d.decided());
    // Its last folder gone is the same as none yet.
    expect(await d.runtime.orchestrator.addFolder(d.project(), kernel)).toMatchObject({ kind: "accepted" });
    expect(await d.runtime.orchestrator.detachFolder(d.project(), d.project().folders[0].id)).toMatchObject({ kind: "accepted" });
    await h.until("the project has no folder", () => d.project().folders.length === 0 && d.decided());
    const openForm = await formOn(d);
    const asked = d.intents().length;

    await openForm();
    expect(text()).toContain("This project has no folders yet.");
    expect(ready("Create team")()).toBe(false);
    // The project has no repository this worktree belongs to.
    chosen = uart;
    await press("Choose folder…");
    await h.until("the worktree is refused", () => saidOf(uart)?.includes("is a linked worktree") === true);
    expect(rowOf(uart)?.getAttribute("aria-pressed")).toBe("true");
    expect(ready("Create team")()).toBe(false);

    // Closed before the word on its folder came: the next form has no part in it.
    chosen = kernel;
    const slow = h.hold({ request: "lifecycle_preview_team_target", carrying: kernel });
    await press("Choose folder…");
    await act(async () => { await slow.caught; });
    await press("Cancel");
    await openForm();
    const before = h.tape.length;
    await act(async () => slow.release());
    await h.until("the closed form's folder is checked", () => h.tape.slice(before).some(({ line }) => line.includes('"requiresShare"')));
    await act(async () => {});
    expect(rowOf(kernel)).toBeUndefined();
    expect(ready("Create team")()).toBe(false);

    await type("Team name", "k0");
    await press("Choose folder…");
    await h.until("the folder is checked", ready("Create team"));
    expect(saidOf(kernel)).toContain("KeepDeck will add it when the team is created.");
    expect(d.project().folders).toEqual([]);
    expect(d.intents()).toHaveLength(asked);
    await press("Create team");
    await h.until("the form closes on the team", () => document.querySelector("form") === null);
    const [folder] = d.project().folders;
    expect(d.project().folders).toMatchObject([{ path: kernel }]);
    expect(d.project().teams).toMatchObject([{ name: "k0", location: { kind: "attached", cwd: kernel }, source: { folderId: folder.id } }]);

    await h.until("the team is published", () => d.decided());
    await openForm();
    await type("Team name", "uart");
    chosen = uart;
    await press("Choose folder…");
    await h.until("the worktree is listed as the one chosen", () => rowOf(uart)?.getAttribute("aria-pressed") === "true" && ready("Create team")());
    await press("Create team");
    await h.until("the form closes on the second team", () => document.querySelector("form") === null);
    expect(d.project().folders).toMatchObject([{ id: folder.id, path: kernel }]);
    expect(d.project().teams).toMatchObject([
      { name: "k0" },
      { name: "uart", location: { kind: "attached", cwd: uart }, source: { folderId: folder.id, registration: expect.any(Object) } },
    ]);
    expect(d.project().panes).toEqual([]);
  });

  it("sends a standing team's next member to a new worktree of k0, and leaves its lead in the kernel", async () => {
    const h = host();
    const kernel = join(h.work, "kernel");
    const k0 = join(h.work, "k0");
    init(kernel, "mainline");
    init(k0, "main");
    const deckFile = join(h.home, "deck.json");
    writeFileSync(deckFile, JSON.stringify({
      version: 19, minVersion: 19, activeId: "ws-1",
      workspaces: [{
        id: "ws-1", name: "Mi Pad", cwd: kernel, worktreeBaseDir: null,
        folders: [{ id: "kernel", path: kernel }, { id: "k0", path: k0 }],
        teams: [{ id: "team-1", name: "k0 team", cwd: kernel, target: { kind: "main", folderId: "kernel" } }], panes: [],
      }],
    }));
    const d = deck = await startDeck(h);
    await h.until("the project is published", () => d.decided());
    const startOf = (pane: string) => d.project().panes.find(({ id }) => id === pane)?.start;
    const lead = await d.memberUp("team-1", "lead");
    const openForm = await formOn(d);

    await openForm({ kind: "team-place", teamId: "team-1" });
    await h.until("the kernel is read", () => buttonOf("Create worktree…") !== undefined);
    expect(text()).toContain(`1 session · ${kernel}`);
    // It is there already.
    expect(ready("Save")()).toBe(false);
    await pick(k0);
    await h.until("k0 is read", ready("Save"));
    await press("Create worktree…");
    await h.until("the place is suggested", ready("Create worktree & save"));
    await type("New branch", "review");
    await h.until("the branch is free", ready("Create worktree & save"));
    await press("Create worktree & save");
    await h.until("the form closes on the saved change", () => document.querySelector("form") === null);
    const made = join(h.work, "kd-k0-1");
    await d.deckSaved();
    expect(JSON.parse(readFileSync(deckFile, "utf8")).projects[0].teams).toMatchObject([
      { id: "team-1", name: "k0 team", cwd: made, branch: "review", source: { folderId: "k0", registration: expect.any(Object) } },
    ]);
    await h.until("the team takes a member", () =>
      d.settled() && d.runtime.orchestrator.teamActs(d.project().id, "team-1")?.gates?.addMember === null);
    const next = await d.memberUp("team-1", "impl-1");
    expect(startOf(next)).toMatchObject({ cwd: made });
    expect(startOf(lead)).toMatchObject({ cwd: kernel });

    // A member's form that stands follows its team.
    await openForm({ kind: "member", teamId: "team-1" });
    const shown = () => document.querySelector(".form__start bdi")?.textContent;
    expect(shown()).toBe(made);
    await flushed(h, d);
    await d.deckSaved();
    await h.until("the team's place is published", () => d.decided());
    const back = await d.runtime.previewTeamTarget(d.project(), "k0", { kind: "main" }, "team-1");
    if (back.kind !== "ready") throw new Error(JSON.stringify(back));
    await act(async () => {
      const moved = await d.runtime.orchestrator.changeTeamTarget(d.project(), "team-1", { kind: "checked", checked: back.checked, users: back.users, share: false });
      expect(moved.kind).toBe("accepted");
    });
    expect(shown()).toBe(k0);
  });
});
