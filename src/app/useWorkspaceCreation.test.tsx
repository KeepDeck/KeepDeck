// @vitest-environment happy-dom
import { act, createElement, useState, useSyncExternalStore } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { installResizeObserver } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { useWelcomeFlow } from "./useWelcomeFlow";
import { WelcomeStage } from "../components/welcome/WelcomeStage";
import { present } from "@keepdeck/plugin-api/testing";
import { createDeckStore } from "./deckStore";
import { createDeckPersistence } from "./deckPersistence";
import { createSavedDeckReporter } from "./lifecycle/savedDeck";
import { createLifecycleDoors } from "./agentOrchestrator/doors";
import { createDeckCommands } from "./lifecycle/deckCommands";
import { createLifecycleSnapshot, type CommandOwner } from "./lifecycleSnapshot";
import { deckQueue } from "./deckWrites.test-support";
import { rosterDoors } from "./lifecycle/rosterDoors.test-support";
import type { CommandId } from "../ipc/generated/lifecycle/CommandId";
import type { Due } from "../ipc/generated/lifecycle/Due";
import type { Intent } from "../ipc/generated/lifecycle/Intent";
import type { Outcome } from "../ipc/generated/lifecycle/Outcome";
import type { Reply } from "../ipc/generated/lifecycle/Reply";
import { versioned } from "../ipc/generated/lifecycle/examples";
import { hydrateDeck, type Workspace } from "../domain/deck";
import { deckPresence } from "../presentation/deckPresence";
import { WorkspaceForm } from "../components/workspace/WorkspaceForm";

const ipc = vi.hoisted(() => ({ save: vi.fn<typeof import("../ipc/state").saveDeckState>() }));
vi.mock("../ipc/state", async (original) => ({
  ...(await original<typeof import("../ipc/state")>()),
  loadDeckState: async () => null,
  saveDeckState: ipc.save,
}));
vi.mock("../ipc/settings", async (original) => ({
  ...(await original<typeof import("../ipc/settings")>()),
  loadSettings: async () => null,
}));

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

/** Drive the native replies while the page applies and saves its own deck. */
function projectCreation() {
  const page = 1;
  const deck = createDeckStore();
  const queue = deckQueue(deck);
  const saved = createSavedDeckReporter({ report: async () => {}, warn: vi.fn() });
  const persistence = createDeckPersistence(deck, page, undefined, saved.saved);
  const answer = vi.fn<(id: CommandId, outcome: Outcome) => Promise<void>>(async () => {});
  const request = vi.fn((intent: Intent) => {
    if (intent.kind !== "createWorkspace") throw new Error(`Unexpected intent: ${intent.kind}`);
    const reply = deferred<Reply>();
    pending.push({ intent, reply, op: pending.length + 1 });
    return reply.promise;
  });
  const pending: {
    intent: Extract<Intent, { kind: "createWorkspace" }>;
    reply: ReturnType<typeof deferred<Reply>>;
    op: number;
  }[] = [];

  const owner = createDeckCommands(deck, queue.writes, rosterDoors(), {
    confirmTeam: vi.fn(),
    confirmDetach: vi.fn(),
    assignments: { observe: () => undefined, assign: async () => "refused" },
    plannedRoleId: () => null,
    suspendedToTray: () => false,
    facts: { names: () => false, seq: () => 0, clearing: () => {} },
    due: (id) => lifecycle.due(id),
  });
  const unexpected: CommandOwner = { carry: () => { throw new Error("Unexpected lifecycle command"); } };
  const lifecycle = createLifecycleSnapshot({
    owners: { deck: owner, mail: unexpected, runState: unexpected, notices: unexpected, forkStep: unexpected, plugins: unexpected },
    answer,
    hookEnded: async () => {},
    warn: vi.fn(),
    backoff: { firstMs: 100, maxMs: 400 },
  });
  const { createWorkspace } = createLifecycleDoors({
    deck,
    send: request,
    watchWorkspaceCreation: lifecycle.watchWorkspaceCreation,
    restartTarget: () => null,
    startRun: () => null,
    startPane: () => undefined,
    probe: async () => ({ exists: true }),
    supportsResume: () => true,
    busyOutside: async () => false,
    published: async () => page,
    continuations: { expect: vi.fn() },
    transcripts: { locateTranscript: async () => null },
    teamActs: () => null,
    suspendBlock: () => null,
    askedBack: vi.fn(),
    startRefused: vi.fn(),
  });
  const attempt = (index: number) => present(pending[index], "create intent");
  let version = 0;
  const commands = (commands: Due[]) => lifecycle.receive({
    version: ++version,
    snapshot: { ...versioned.snapshot, page, open: true, commands },
  });

  lifecycle.startDelivery();
  persistence.connected();
  return {
    deck, createWorkspace, request, answer, attempt, persistence,
    save: { ...persistence, savedRevision: saved.revision, subscribeSaved: saved.subscribe },
    edit(workspace: Workspace) {
      return queue.writes.write((draft) => draft.applyWorkspaceEdit(workspace));
    },
    apply(index: number) {
      const { intent, op } = attempt(index);
      const paths = present(intent.folders, "project folders");
      commands([{
        id: { op, index: 0 },
        owner: "deck",
        cmd: {
          kind: "addWorkspace",
          workspace: intent.workspace,
          draft: {
            name: intent.name,
            cwd: paths[0],
            worktreeBaseDir: intent.worktreeBase || null,
            folders: paths.map((path, i) => ({ id: `folder-${i}`, path })),
          },
        },
      }]);
    },
    accept(index: number) {
      const { intent, op, reply } = attempt(index);
      commands([]);
      reply.resolve({ kind: "answered", answer: { kind: "accepted", op, minted: { workspace: intent.workspace, team: null, panes: [] } } });
    },
    dispose() {
      lifecycle.dispose();
      owner.dispose();
      queue.dispose();
      persistence.dispose();
      saved.dispose();
    },
  };
}

const sessionIndex = vi.hoisted(() => ({
  snapshot: () => snapshot,
  subscribe: () => () => {},
  ensureFresh: () => {},
}));
const snapshot = { scanning: false, revision: 0, invalidated: new Set<string>() };
vi.mock("./runtimeContext", async () =>
  (await import("./runtimeContext.test-support")).runtimePartsModule({ sessionIndex }));
vi.mock("../ipc/history", async (original) => ({
  ...(await original<typeof import("../ipc/history")>()),
  recentProjects: async () => ({ home: "/Users/me", projects: [] }),
}));

describe("project creation", () => {
  let host: HTMLDivElement;
  let root: Root;
  let project: ReturnType<typeof projectCreation>;
  let picked: string | null;
  let foldersToPick: string[];
  beforeEach(() => {
    installResizeObserver();
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    ipc.save.mockReset().mockResolvedValue(undefined);
    project = projectCreation();
    picked = "/Users/me/fresh";
    foldersToPick = [];
  });
  afterEach(() => {
    act(() => root.unmount());
    project.dispose();
    vi.useRealTimers();
    document.body.innerHTML = "";
  });

  function Harness() {
    const flow = useWelcomeFlow(() => Promise.resolve(picked));
    const [creating, setCreating] = useState(false);
    const deck = useSyncExternalStore(project.deck.subscribe, project.deck.getSnapshot);
    const presence = deckPresence(deck.workspaces, creating, flow.state.step.kind === "confirm");
    const formProps = {
      onCreate: project.createWorkspace,
      save: project.save,
      pickFolder: async () => foldersToPick.shift() ?? null,
      inspectDir,
    };
    if (presence.welcome) return createElement(WelcomeStage, { flow, agents: [], ...formProps });
    if (presence.formOpen) return createElement(WorkspaceForm, {
      ...formProps,
      onCreated: () => setCreating(false),
      onCancel: () => setCreating(false),
    });
    return createElement("button", { onClick: () => setCreating(true) }, "+");
  }
  const inspectDir = async () => ({ isRepo: false, branch: null });
  const mount = () => act(async () => root.render(createElement(Harness)));
  const nameInput = () => present(host.querySelector<HTMLInputElement>("fieldset > input"), "project name");
  const button = (text: string) => present([...host.querySelectorAll("button")].find((b) => b.textContent?.trim() === text), text);
  const click = (text: string) => act(async () => button(text).click());
  const open = () => act(async () => present(host.querySelector<HTMLButtonElement>(".welcome__open"), "Open Folder").click());
  const alert = () => host.querySelector('[role="alert"]');
  const status = () => host.querySelector('[role="status"]')?.textContent;
  const typeName = (text: string) => act(() => {
    const setter = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input value setter");
    setter.call(nameInput(), text);
    nameInput().dispatchEvent(new Event("input", { bubbles: true }));
  });

  it("keeps the edited Welcome draft through refusal and saves every selected folder under one ID", async () => {
    const paths = ["/repo/kernel", "/repo/k0", "/notes"];
    await mount();
    await open();
    expect(nameInput().value).toBe("fresh");
    await click("Back");
    expect(host.querySelector(".welcome")).not.toBeNull();
    await open();
    typeName("Mi Pad");
    await act(async () => present(host.querySelector<HTMLButtonElement>('button[aria-label="Remove /Users/me/fresh"]'), "Remove initial folder").click());
    foldersToPick.push(...paths);
    while (foldersToPick.length) await click("Add folder…");
    await click("Create project");
    await act(async () => project.attempt(0).reply.resolve({
      kind: "answered", answer: { kind: "refused", refusal: { kind: "folderUnavailable", path: paths[2] } },
    }));
    expect(alert()?.textContent).toContain(paths[2]);
    expect(nameInput().value).toBe("Mi Pad");
    expect(project.deck.getSnapshot().workspaces).toHaveLength(0);

    await click("Create project");
    const { intent } = project.attempt(1);
    expect(intent).toMatchObject({ name: "Mi Pad", folders: paths });
    ipc.save.mockRejectedValueOnce(new Error("disk full"));
    await act(async () => project.apply(1));
    expect(alert()).not.toBeNull();
    expect(host.querySelector("form")).not.toBeNull();
    await click("Retry save");
    expect(status()).toBe("Waiting for confirmation…");
    expect(project.request).toHaveBeenCalledTimes(2);
    const [json] = present(ipc.save.mock.lastCall, "saved deck");
    const saved = hydrateDeck(json);
    if (saved.kind !== "ok") throw new Error(`Could not read the saved project: ${saved.kind}`);
    expect(saved.deck.state.activeId).toBe(intent.workspace);
    expect(saved.deck.state.workspaces).toMatchObject([{
      id: intent.workspace, name: "Mi Pad", folders: paths.map((path) => ({ path })), panes: [],
    }]);
    expect(saved.deck.state.workspaces).toHaveLength(1);
    expect(saved.deck.state.workspaces[0].teams ?? []).toHaveLength(0);
    await act(async () => project.accept(1));
    expect(host.querySelector("form")).toBeNull();
  });

  it("uses each same-name attempt's own receipt despite a lost acknowledgement and a late answer", async () => {
    vi.useFakeTimers();
    picked = "/repo/kernel";
    await mount();
    await open();
    typeName("Mi Pad");
    const firstWrite = deferred<void>();
    ipc.save.mockReturnValueOnce(firstWrite.promise);
    project.answer.mockRejectedValueOnce(new Error("lost acknowledgement"));
    await click("Create project");
    await act(async () => project.apply(0));
    const firstRevision = project.deck.revision();
    const firstId = project.attempt(0).intent.workspace;
    expect(project.answer).toHaveBeenLastCalledWith({ op: 1, index: 0 }, { kind: "applied", revision: firstRevision });
    await act(async () => vi.advanceTimersByTimeAsync(100));
    expect(project.answer).toHaveBeenCalledTimes(2);
    expect(project.deck.getSnapshot().workspaces.map((ws) => ws.id)).toEqual([firstId]);

    await click("Back");
    await click("+");
    typeName("Mi Pad");
    foldersToPick.push("/repo/k0");
    await click("Add folder…");
    await click("Create project");
    const secondId = project.attempt(1).intent.workspace;
    expect(secondId).not.toBe(firstId);
    await act(async () => firstWrite.reject(new Error("disk full")));
    expect(project.persistence.getSnapshot().failedRevision).toBe(firstRevision);
    expect(alert()).toBeNull();
    expect(status()).toBe("Creating project…");

    const secondWrite = deferred<void>();
    ipc.save.mockReturnValueOnce(secondWrite.promise);
    await act(async () => project.apply(1));
    const secondRevision = project.deck.revision();
    expect(secondRevision).toBeGreaterThan(firstRevision);
    expect(alert()).toBeNull();
    expect(status()).toBe("Waiting for the project to save…");

    // Another edit goes into the next snapshot, which still contains both projects.
    const first = present(project.deck.getSnapshot().workspaces.find((ws) => ws.id === firstId), "first project");
    await act(async () => {
      await project.edit({ ...first, mark: "M" });
      secondWrite.reject(new Error("disk full"));
    });
    expect(project.persistence.getSnapshot().failedRevision).toBe(secondRevision);
    ipc.save.mockRejectedValueOnce(new Error("disk full"));
    await click("Retry save");
    const coveringRevision = project.deck.revision();
    expect(coveringRevision).toBeGreaterThan(secondRevision);
    expect(project.persistence.getSnapshot().failedRevision).toBe(coveringRevision);
    await click("Retry save");
    expect(project.save.savedRevision()).toBe(coveringRevision);
    expect(alert()).toBeNull();
    expect(status()).toBe("Waiting for confirmation…");

    await act(async () => { await project.edit({ ...first, mark: "N" }); });
    const laterRevision = project.deck.revision();
    ipc.save.mockRejectedValueOnce(new Error("disk full"));
    await act(async () => vi.advanceTimersByTimeAsync(500));
    expect(laterRevision).toBeGreaterThan(coveringRevision);
    expect(project.persistence.getSnapshot().failedRevision).toBe(laterRevision);
    expect(alert()).toBeNull();
    expect(status()).toBe("Waiting for confirmation…");

    await act(async () => project.accept(0));
    expect(nameInput().value).toBe("Mi Pad");
    expect(host.querySelector("fieldset")?.disabled).toBe(true);
    expect(project.request).toHaveBeenCalledTimes(2);
    expect(project.deck.getSnapshot().workspaces.map((ws) => ws.id).sort()).toEqual([firstId, secondId].sort());
    await act(async () => project.accept(1));
    expect(host.querySelector("form")).toBeNull();
  });
});
