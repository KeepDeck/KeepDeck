// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vitest";
import { API_VERSION, MIN_COMPATIBLE_API_VERSION, type PluginContext, type PluginManifest, type ViewContribution } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { connectPluginGuest } from "../../packages/plugin-guest/src/connect";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { hydrateDeck, initialDeckState, type Team, type Workspace } from "../domain/deck";
import { createDeckStore } from "./deckStore";
import { createPluginDeckBridge } from "./pluginDeckBridge";
import { createFileAccess, createFileOpenManager } from "./fileOpenManager";
import { DEFAULT_SETTINGS } from "../domain/settings";
import * as previewIpc from "../ipc/filePreview";
import * as accessIpc from "../ipc/projectAccess";
import * as fsIpc from "../ipc/projectFs";
import * as gitIpc from "../ipc/projectGit";
import * as agents from "../ipc/agents";
import * as permissions from "../ipc/permissions";
import * as plugins from "../ipc/plugins";
import * as downloads from "../ipc/downloads";
import { log } from "../ipc/log";
import { NO_PERMISSIONS } from "../plugins/capabilities";
import { capabilityFingerprint } from "../plugins/external/consent";
import { domRealm } from "../plugins/external/realmPlugin";
import { commands } from "./commandRegistry";
import { DownloadManager, tauriDownloadBackend } from "./downloadManager";
import { createPluginManager } from "./pluginManager";
import { toWorkspaceSnapshot } from "./pluginSnapshots";
import * as settings from "./settingsManager";

vi.mock("../ipc/log", () => ({ log: { info: vi.fn(), warn: vi.fn(), error: vi.fn() } }));
vi.mock("./notificationCenter", () => ({ notify: vi.fn() }));
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});

it.each(["missing", "wrong source", "injected"])("reserves built-ins before grants (%s)", async (scenario) => {
  vi.stubEnv("DEV", false);
  const manifest: PluginManifest = {
    id: "keepdeck.git", name: "Example", version: "1.0.0", minApiVersion: API_VERSION,
    category: "deck", capabilities: [], contributes: {},
  };
  const fetchBundle = vi.fn(async (path: string) => {
    if (scenario === "missing") throw new Error("no index");
    if (path === "/plugins/index.json") return Response.json({ plugins: [
      { id: manifest.id, dir: "plugins/another" },
      { id: "keepdeck.files", dir: "plugins/keepdeck.files" },
    ] });
    return Response.json(manifest);
  });
  vi.stubGlobal("fetch", fetchBundle);
  vi.spyOn(settings, "initSettings").mockResolvedValue();
  vi.spyOn(settings, "getSettings").mockReturnValue(DEFAULT_SETTINGS);
  const write = vi.spyOn(settings, "updateSettings").mockImplementation(() => {});
  vi.spyOn(agents, "detectBins").mockResolvedValue([]);
  const grant = vi.spyOn(permissions, "resolvePluginPermissions").mockResolvedValue(NO_PERMISSIONS);
  const migrate = vi.spyOn(downloads, "adoptPluginDownloads").mockResolvedValue(undefined);
  const scan = vi.spyOn(plugins, "scanPlugins").mockResolvedValue([
    { source: "dev", generation: "first", dirName: "renamed", manifestJson: JSON.stringify(manifest) },
    { source: "archive", generation: "second", dirName: "git", manifestJson: JSON.stringify({ ...manifest, id: "keepdeck.files" }) },
  ]);
  const load = vi.fn(async () => ({ activate() {} }));
  vi.mocked(log.error).mockClear();
  const manager = createPluginManager(
    new DownloadManager(tauriDownloadBackend),
    { lease: vi.fn(), workspace: () => null, claimed: vi.fn() }, commands,
    scenario === "injected" ? async () => [{ source: "files", manifest: {
      ...manifest, capabilities: [{ kind: "legacyDownloads", migrations: [{ source: "old", target: "new", stripSingleRoots: true }] }],
    }, load }] : undefined,
  );
  await manager.bootstrapPlugins();
  await manager.rescanPlugins(manifest.id);
  if (scenario === "wrong source") {
    expect(fetchBundle.mock.calls).toEqual([["/plugins/index.json"], ["/plugins/keepdeck.files/manifest.json"]]);
  }
  const reserved = expect.arrayContaining([manifest.id, "keepdeck.files"]);
  expect(scan).toHaveBeenCalledWith(reserved, undefined);
  expect(scan).toHaveBeenCalledWith(reserved, manifest.id);
  expect(log.error).toHaveBeenCalledWith("web:plugins", expect.stringContaining("Missing required built-in plugin keepdeck.git"));
  expect(manager.pluginHost.getInstalled()).toEqual([]);
  expect(grant).not.toHaveBeenCalled();
  expect(migrate).not.toHaveBeenCalled();
  expect(write).not.toHaveBeenCalled();
  expect(load).not.toHaveBeenCalled();
});

it.each([undefined, false])("boots required Git with preference %s without rewriting the profile", async (stored) => {
  const id = "keepdeck.git";
  const prefs = structuredClone(DEFAULT_SETTINGS);
  if (stored !== undefined) prefs.plugins.enabled[id] = stored;
  const before = structuredClone(prefs);
  vi.spyOn(settings, "initSettings").mockResolvedValue();
  vi.spyOn(settings, "getSettings").mockReturnValue(prefs);
  const write = vi.spyOn(settings, "updateSettings").mockImplementation(() => {});
  vi.spyOn(agents, "detectBins").mockResolvedValue([]);
  vi.spyOn(plugins, "scanPlugins").mockResolvedValue([]);
  vi.spyOn(permissions, "resolvePluginPermissions").mockResolvedValue(NO_PERMISSIONS);
  const activate = vi.fn();
  const manager = createPluginManager(
    new DownloadManager(tauriDownloadBackend),
    { lease: vi.fn(), workspace: () => null, claimed: vi.fn() }, commands,
    async () => [{
      source: "git",
      manifest: { id, name: "Git", version: "1.0.0", minApiVersion: API_VERSION, category: "deck", capabilities: [], contributes: {} },
      load: async () => ({ activate }),
    }],
  );
  await manager.bootstrapPlugins();
  expect(manager.pluginHost.getInstalled()).toMatchObject([
    { manifest: { id }, required: true, source: "builtin", status: { kind: "active" } },
  ]);
  expect(activate).toHaveBeenCalledOnce();
  expect(write).not.toHaveBeenCalled();
  expect(prefs).toEqual(before);
});

it("keeps an optional built-in disabled and discards both candidates for a duplicate id", async () => {
  vi.spyOn(settings, "initSettings").mockResolvedValue();
  vi.spyOn(settings, "getSettings").mockReturnValue(DEFAULT_SETTINGS);
  vi.spyOn(agents, "detectBins").mockResolvedValue([]);
  vi.spyOn(plugins, "scanPlugins").mockResolvedValue([]);
  const grant = vi.spyOn(permissions, "resolvePluginPermissions").mockResolvedValue(NO_PERMISSIONS);
  const load = vi.fn(async () => ({ activate() {} }));
  const manifest: PluginManifest = {
    id: "keepdeck.files", name: "Files", version: "1.0.0", minApiVersion: API_VERSION,
    category: "deck", capabilities: [], contributes: {},
  };
  const duplicate = { source: "git", manifest: { ...manifest, id: "keepdeck.git" }, load };
  const manager = createPluginManager(
    new DownloadManager(tauriDownloadBackend),
    { lease: vi.fn(), workspace: () => null, claimed: vi.fn() }, commands,
    async () => [duplicate, { source: "files", manifest, load }, duplicate],
  );
  await manager.bootstrapPlugins();
  expect(manager.pluginHost.getInstalled()).toMatchObject([
    { manifest: { id: manifest.id }, required: false, source: "builtin", status: { kind: "disabled" } },
  ]);
  expect(grant).toHaveBeenCalledExactlyOnceWith(manifest.id, []);
  expect(load).not.toHaveBeenCalled();
});

it("quarantines an incompatible package and rechecks consent when a supported build returns", async () => {
  const id = "dev.sample";
  const manifest: PluginManifest = {
    id, name: "Sample", version: "1.0.0", minApiVersion: API_VERSION,
    category: "deck", capabilities: [], contributes: {},
  };
  const sibling = { ...manifest, id: "dev.other" };
  const prefs = {
    ...DEFAULT_SETTINGS,
    plugins: {
      enabled: { [id]: true, [sibling.id]: true }, values: { [id]: { draft: "kept" } },
      consented: {
        [id]: capabilityFingerprint(manifest, NO_PERMISSIONS),
        [sibling.id]: capabilityFingerprint(sibling, NO_PERMISSIONS),
      },
    },
    notifications: { ...DEFAULT_SETTINGS.notifications, mutedPlugins: [id] },
  };
  const before = structuredClone(prefs);
  vi.spyOn(settings, "initSettings").mockResolvedValue();
  vi.spyOn(settings, "getSettings").mockReturnValue(prefs);
  const write = vi.spyOn(settings, "updateSettings").mockImplementation(() => {});
  const detect = vi.spyOn(agents, "detectBins").mockResolvedValue([]);
  const grant = vi.spyOn(permissions, "resolvePluginPermissions").mockResolvedValue(NO_PERMISSIONS);
  const forget = vi.spyOn(permissions, "forgetPluginPermissions").mockResolvedValue();
  const migrate = vi.spyOn(downloads, "adoptPluginDownloads").mockResolvedValue(undefined);
  const scan = vi.spyOn(plugins, "scanPlugins");
  function next(generation: string, changes: Partial<PluginManifest> = {}) {
    scan.mockResolvedValueOnce([{
      dirName: "Sample", source: "dev", generation,
      manifestJson: JSON.stringify({ ...manifest, ...changes }),
    }]);
  }
  const close = vi.fn();
  const open = vi.spyOn(domRealm, "openRealm").mockImplementation(async () => ({
    post: (port) => connectPluginGuest(port, { activate() {} }), close,
  }));
  const manager = createPluginManager(
    new DownloadManager(tauriDownloadBackend),
    { lease: vi.fn(), workspace: () => null, claimed: vi.fn() }, commands,
    async () => [{
      manifest: {
        ...manifest, id: "dev.old", category: "cli", minApiVersion: MIN_COMPATIBLE_API_VERSION - 1,
        contributes: {
          agents: ["owner", "alias"].map((agent) => ({
            id: agent, label: agent, bin: "legacy",
            features: [{ id: "session.history", label: "History", parameters: { storeId: "owner" } }],
          })),
        },
        capabilities: [{ kind: "legacyDownloads", migrations: [{ source: "old", target: "new", stripSingleRoots: true }] }],
      },
      load: async () => { throw new Error("old package loaded"); },
    }],
  );
  const host = manager.pluginHost;
  const uninstall = vi.spyOn(host, "uninstall");
  const status = () => host.getInstalled().find((item) => item.manifest.id === id)?.status.kind;
  next("first");
  await manager.bootstrapPlugins();
  expect(status()).toBe("active");
  expect(migrate).not.toHaveBeenCalled();
  expect(detect).toHaveBeenCalledExactlyOnceWith([]);
  expect(manager.historyStores().storeId("alias")).toBe("alias");
  expect(grant).toHaveBeenCalledExactlyOnceWith(id, []);
  next("old", { minApiVersion: MIN_COMPATIBLE_API_VERSION - 1 });
  await manager.rescanPlugins();
  expect(status()).toBe("failed");
  expect(close).toHaveBeenCalledOnce();
  expect(forget).toHaveBeenCalledWith(id);
  expect(grant).toHaveBeenCalledOnce();
  await host.setEnabled(id, false);
  next("changed", { capabilities: [{ kind: "notifications" }] });
  await manager.rescanPlugins();
  expect(status()).toBe("disabled");
  expect(open).toHaveBeenCalledOnce();
  next("restored");
  await manager.rescanPlugins();
  expect(status()).toBe("active");
  expect(open).toHaveBeenLastCalledWith("kdplugin://dev.sample/restored/__main__.html");
  expect(uninstall).not.toHaveBeenCalled();
  expect(write).not.toHaveBeenCalled();
  expect(prefs).toEqual(before);
  const other = { dirName: "Other", generation: "live", source: "dev" as const, manifestJson: JSON.stringify(sibling) };
  const current = { ...other, dirName: "Sample", generation: "restored", manifestJson: JSON.stringify(manifest) };
  scan.mockResolvedValueOnce([current, other]);
  await manager.rescanPlugins();
  const running = manager.externalPluginInfo(sibling.id);
  expect(running?.generation).toBe("live");
  close.mockClear();
  scan.mockResolvedValueOnce([current, { ...other, generation: "new" }]);
  await manager.restartPlugin(id);
  expect(scan).toHaveBeenLastCalledWith(expect.arrayContaining(["dev.old", "keepdeck.git", "keepdeck.files"]), id);
  expect(close).toHaveBeenCalledOnce();
  expect(manager.externalPluginInfo(sibling.id)).toEqual(running);
  scan.mockRejectedValueOnce(new Error("root unavailable"));
  await manager.rescanPlugins();
  expect(close).toHaveBeenCalledOnce();
  expect(uninstall).not.toHaveBeenCalled();
  scan.mockResolvedValueOnce([]);
  await manager.rescanPlugins();
  expect(host.getInstalled().filter((entry) => entry.source === "external")).toEqual([]);
});

it("gives a plugin a project's only folder and its panes' present starts, and none of several folders", async () => {
  const session = { id: "uart", boundAt: "2026-12-30T10:00:00Z" };
  const restored = hydrateDeck(JSON.stringify({
    version: 19, minVersion: 19, activeId: "ws",
    workspaces: [{
      id: "ws", name: "Mi Pad", cwd: "/kernel", worktreeBaseDir: "/trees",
      folders: [
        { id: "kernel", path: "/kernel" }, { id: "k0", path: "/k0" }, { id: "notes", path: "/notes" },
      ],
      teams: [{ id: "team", name: "k0 team", cwd: "/k0", target: { kind: "main", folderId: "k0" } }],
      panes: [
        {
          id: "old", agentType: "claude", team: { teamId: "team", role: "lead" }, session,
          start: { kind: "fixed", cwd: "/trees/debug", branch: "debug/uart" },
        },
        {
          id: "unknown", agentType: "claude", team: { teamId: "team", role: "reviewer" },
          session: { id: "missing", boundAt: session.boundAt },
          start: { kind: "unresolved", original: { agent: "claude", sessionId: "missing", cwd: "/unverified" } },
        },
      ],
    }],
  }));
  if (restored.kind !== "ok") throw new Error(restored.kind);
  const idle: Team = { id: "idle", name: "Review", location: { kind: "attached", cwd: "/trees/review", branch: "review" } };
  const deck = createDeckStore({
    ...restored.deck.state,
    workspaces: restored.deck.state.workspaces.map((ws) => ({ ...ws, teams: [...ws.teams ?? [], idle] })),
  });
  deck.dispatch({ type: "setPaneSession", wsId: "ws", paneId: "old", session, at: session.boundAt });

  const prefs = structuredClone(DEFAULT_SETTINGS);
  prefs.plugins.enabled["dev.reader"] = true;
  prefs.plugins.enabled["keepdeck.files"] = true;
  vi.spyOn(settings, "getSettings").mockReturnValue(prefs);
  const manager = createPluginManager(
    new DownloadManager(tauriDownloadBackend),
    { lease: vi.fn(), workspace: () => null, claimed: vi.fn() }, commands,
  );
  const bridge = createPluginDeckBridge(deck, manager);
  const activate = vi.fn<(ctx: PluginContext) => void>();
  manager.pluginHost.install({
    manifest: {
      id: "dev.reader", name: "Reader", version: "1.0.0", minApiVersion: MIN_COMPATIBLE_API_VERSION,
      category: "deck", contributes: {}, capabilities: [{ kind: "fs", scope: "workspace" }],
    },
    load: async () => ({ activate }),
  }, "external");
  await manager.pluginHost.activate("dev.reader");
  const fs = activate.mock.calls[0][0].services.fs;
  const access = vi.spyOn(accessIpc, "projectAccess").mockRejectedValue("denied");
  async function expectRoots(path: string, expected: string[]) {
    await expect(fs.readDir(path)).rejects.toBe("denied");
    const [, projects] = access.mock.calls[0];
    const roots = projects.flatMap(({ folders, panes }) => [...folders, ...Object.values(panes).filter(Boolean)]);
    expect(new Set(roots)).toEqual(new Set(expected));
    access.mockClear();
  }

  // Asking for a free sibling worktree cannot grant it or the base directory.
  await expectRoots("/trees/review", ["/trees/debug"]);
  deck.dispatch({ type: "addAgentPane", id: "ws", pane: {
    id: "new", agentType: "claude", team: { teamId: "team", role: "impl", roleId: null },
    start: { kind: "fixed", cwd: "/k0" },
  } });
  await expectRoots("/k0", ["/trees/debug", "/k0"]);

  // Every folder is offered to a built-in that runs the shell, to start a
  // terminal in. An external plugin with the same capability learns of none.
  const shell = [{ kind: "exec" as const, commands: ["$SHELL"] }];
  // The app's file browser offers what it may read: not a team's worktree
  // that nobody works in.
  const reads = [{ kind: "fs" as const, scope: "workspace" as const }];
  const offered = ([
    ["keepdeck.run", "builtin", shell], ["keepdeck.tree", "builtin", reads], ["keepdeck.git", "builtin", []], ["keepdeck.notes", "builtin", []],
    ["dev.shell", "external", shell], ["dev.tree", "external", reads],
  ] as const)
    .map(([id, source, capabilities]) => {
      manager.pluginHost.install({
        manifest: { id, name: id, version: "1.0.0", minApiVersion: API_VERSION, category: "deck", contributes: {}, capabilities: [...capabilities] },
        load: async () => ({ activate() {} }),
      }, source);
      const create = vi.fn<ViewContribution["create"]>(() => ({ Component: () => null, update() {}, dispose() {} }));
      manager.pluginRegistries.views.add(id, { id: "main", label: id, create });
      manager.pluginViews.present({
        registration: present(manager.pluginRegistries.views.list().find(({ pluginId }) => pluginId === id), id),
        facts: { place: "panel", interactive: true, workspace: toWorkspaceSnapshot(deck.getSnapshot().workspaces[0]), selectedPaneId: null },
        onOpenPreview() {},
      });
      return create.mock.calls[0][0].places?.map(({ cwd }) => cwd);
    });
  const readable = ["/trees/debug", "/kernel", "/k0", "/notes"];
  expect(offered).toEqual([["/trees/review", ...readable], readable, ["/kernel", "/k0", "/notes"], undefined, undefined, undefined]);

  // The app's own file browser asks for each folder, in either tier's turn.
  const browser = vi.fn<(ctx: PluginContext) => void>();
  manager.pluginHost.install({
    manifest: {
      id: "keepdeck.files", name: "Files", version: "1.0.0", minApiVersion: API_VERSION,
      category: "deck", contributes: {}, capabilities: [{ kind: "fs", scope: "workspace" }],
    },
    load: async () => ({ activate: browser }),
  }, "builtin");
  await manager.pluginHost.activate("keepdeck.files");
  await expect(browser.mock.calls[0][0].services.fs.readDir("/notes")).rejects.toBe("denied");
  expect(access.mock.calls[0][1].map(({ folders }) => folders)).toEqual([["/kernel", "/k0", "/notes"]]);
  access.mockClear();
  await expectRoots("/notes", ["/trees/debug", "/k0"]);

  const closed = deck.dispatch({ type: "closeAgent", wsId: "ws", paneId: "old", at: "2026-12-31T10:00:00Z" });
  expect(closed.journal.records.ws).toMatchObject([{ state: "closed", cwd: "/trees/debug" }]);
  await expectRoots("/trees/debug", ["/k0"]);

  const now = deck.getSnapshot();
  const only = now.workspaces.map((ws) => ({ ...ws, folders: ws.folders.slice(0, 1) }));
  deck.dispatch({ type: "hydrate", state: { ...now, workspaces: only } });
  await expectRoots("/kernel", ["/kernel", "/k0"]);
  bridge.dispose();
});

it.each(["fs", "git"] as const)("rechecks live %s grants when the deck changes", async (service) => {
  const prefs = structuredClone(DEFAULT_SETTINGS);
  prefs.plugins.enabled["keepdeck.files"] = true;
  vi.spyOn(settings, "initSettings").mockResolvedValue();
  vi.spyOn(settings, "getSettings").mockReturnValue(prefs);
  vi.spyOn(agents, "detectBins").mockResolvedValue([]);
  vi.spyOn(plugins, "scanPlugins").mockResolvedValue([]);
  vi.spyOn(permissions, "resolvePluginPermissions").mockResolvedValue(NO_PERMISSIONS);

  let emit: (path: string) => void = () => { throw new Error("no listener"); };
  const subscribe = async (handler: (path: string) => void) => {
    emit = handler;
    return () => {};
  };
  const start = vi.fn(async (path: string, roots: string[], everywhere: boolean, join: boolean) => {
    if (join && !everywhere && !roots.includes(path)) throw new Error("watch_unavailable");
  });
  const stop = vi.fn(async () => {});
  if (service === "fs") {
    vi.spyOn(fsIpc, "onProjectFsChange").mockImplementation(subscribe);
    vi.spyOn(fsIpc, "projectFsWatch").mockImplementation(start);
    vi.spyOn(fsIpc, "projectFsUnwatch").mockImplementation(stop);
  } else {
    vi.spyOn(gitIpc, "onProjectGitChange").mockImplementation(subscribe);
    vi.spyOn(gitIpc, "projectGitWatch").mockImplementation(start);
    vi.spyOn(gitIpc, "projectGitUnwatch").mockImplementation(stop);
  }

  const wide = vi.fn<(ctx: PluginContext) => void>();
  const narrow = vi.fn<(ctx: PluginContext) => void>();
  const workspace: Workspace = {
    id: "ws", instance: createWorkspaceInstance(), folders: [{ id: "root", path: "/repo" }], name: "ws", worktreeBaseDir: null,
    teams: [{ id: "team", name: "work", location: { kind: "attached", cwd: "/repo/nested" } }],
    panes: [{ id: "pane", agentType: "claude", team: { teamId: "team", role: "lead", roleId: null } }],
  };
  const deck = createDeckStore({ ...initialDeckState, activeId: workspace.id, workspaces: [workspace] });
  const files = createFileAccess(deck);
  let decline!: (accepted: boolean) => void;
  const late = { pluginId: "other", entry: {
    id: "other", label: "Other", open: () => new Promise<boolean>(resolve => { decline = resolve; }),
  } };
  const peek = vi.fn(async () => false);
  const system = vi.fn(async () => {});
  const handlers = [late, { pluginId: "files", entry: { id: "peek", label: "Peek", open: peek } }];
  const chain = createFileOpenManager(() => handlers, system, vi.fn(), files);
  const manager = createPluginManager(
    new DownloadManager(tauriDownloadBackend),
    { lease: vi.fn(), workspace: () => null, claimed: vi.fn() }, commands,
    async () => (["git", "files"] as const).map((source) => ({
      source,
      manifest: {
        id: "keepdeck." + source, name: source, version: "1.0.0", minApiVersion: API_VERSION,
        category: "deck", contributes: {},
        capabilities: [{ kind: service, scope: source === "git" ? "everywhere" : "workspace" }],
      },
      load: async () => ({ activate: source === "git" ? wide : narrow }),
    })),
    undefined,
    { capture: files.capture, selected: chain.supersede },
  );
  let open = true;
  const access = { workspaces: () => open ? [workspace] : [], roots: () => new Map(), setPluginSlot: vi.fn() };
  // Emulate the native owner at the IPC boundary. The intermediate
  // withdrawal never reaches the deck and the path stays the same.
  let generation = 1;
  vi.spyOn(accessIpc, "projectAccess").mockImplementation(async (path, projects, _, original) => {
    if (!projects.length || (original && original.grants["/repo"] !== generation)) throw "denied";
    return { path, grants: { "/repo": generation } };
  });
  manager.wireDeckAccess(access);
  await manager.bootstrapPlugins();
  const always = vi.fn();
  const scoped = vi.fn();
  if (service === "fs") {
    const preview = narrow.mock.calls[0][0].services.fs.preview;
    if (!preview) throw new Error("Missing built-in preview");
    const path = "/repo/nested/image";
    const read = vi.spyOn(previewIpc, "projectPreviewOpen").mockResolvedValue({
      kind: "image", version: "original",
      file: { path, text: null, truncated: false, size: 12, isBinary: true, readBytes: 12 },
    });
    const render = vi.spyOn(previewIpc, "projectPreviewRender").mockImplementation(async () => {
      const before = deck.getSnapshot();
      deck.dispatch({ type: "hydrate", state: { ...before, workspaces: [{ ...workspace, panes: [] }] } });
      await expect(preview(path)).rejects.toBe("denied");
      deck.dispatch({ type: "hydrate", state: before });
      return { kind: "image", width: 3, height: 1, src: "late" };
    });
    await expect(preview("/repo-neighbor/image")).rejects.toBe("denied");
    expect(read).not.toHaveBeenCalled();
    const capture = narrow.mock.calls[0][0].services.fs.previewScope;
    expect(capture?.(path, { ...workspace, instance: "stale" })).toBeNull();
    const pending = chain.open({ path: "/repo/older" });
    const scope = capture?.(path, workspace);
    expect(scope?.current()).toBe(true);
    decline(false);
    expect(await pending).toMatchObject({ via: "superseded" });
    expect(peek).not.toHaveBeenCalled();
    expect(system).not.toHaveBeenCalled();
    const document = await preview(path);
    const target = { workspace: workspace.id, instance: workspace.instance, team: "team", assignedAt: 0 };
    expect(read).toHaveBeenCalledWith(path, expect.any(AbortSignal), target);
    document.file.path = "/repo/other";
    await expect(document.render("image")).rejects.toBe("denied");
    expect(scope?.current()).toBe(false);
    expect(capture?.(path, workspace)?.current()).toBe(true);
    expect(deck.workspaceRoots().get(workspace.id)?.teams.team.assignedAt).toBe(0);
    expect(render).toHaveBeenCalledExactlyOnceWith(path, "original", "image", expect.any(AbortSignal), target);
    await expect(document.render("image")).rejects.toBe("denied");
    expect(render).toHaveBeenCalledOnce();
    open = true;
  }
  files.dispose();
  const services = narrow.mock.calls[0][0].services;
  const limited = services[service];
  const owner = wide.mock.calls[0][0].services[service].watch("/repo", always);
  await owner.ready;
  const peer = limited.watch("/repo", scoped);
  await peer.ready;
  expect(start.mock.calls).toEqual([["/repo", [], true, false], ["/repo", ["/repo"], false, true]]);
  emit("/repo");
  await vi.waitFor(() => expect(scoped).toHaveBeenCalledOnce());

  const read = service === "fs"
    ? () => services.fs.readFile("/repo/file")
    : () => services.git.status("/repo");
  const file = { path: "/repo/file", text: "file", isBinary: false, size: 4, truncated: false, readBytes: 4 };
  const status = { branch: "main", detached: false, oid: null, upstream: null, ahead: null, behind: null, entries: [] };
  vi.spyOn(fsIpc, "projectFsReadFile").mockResolvedValue(file)
    .mockImplementationOnce(async () => { generation++; return file; });
  vi.spyOn(gitIpc, "projectGitStatus").mockResolvedValue(status)
    .mockImplementationOnce(async () => { generation++; return status; });
  await expect(read()).rejects.toBe("denied");
  await expect(read()).resolves.toEqual(service === "fs" ? file : status);
  emit("/repo");
  const fresh = vi.fn();
  await limited.watch("/repo", fresh).ready;
  emit("/repo");
  await vi.waitFor(() => expect(fresh).toHaveBeenCalledOnce());
  expect(scoped).toHaveBeenCalledOnce();
  expect(always).toHaveBeenCalledTimes(3);
  expect(stop).not.toHaveBeenCalled();
  peer.dispose();

  open = false;
  manager.pluginDeckEvents.emitDeckChanged();
  await expect(limited.watch("/repo", scoped).ready).rejects.toBe("denied");
  emit("/repo");
  expect(always).toHaveBeenCalledTimes(4);
  expect(fresh).toHaveBeenCalledOnce();
  owner.dispose();
  await vi.waitFor(() => expect(stop).toHaveBeenCalledExactlyOnceWith("/repo"));
});

it("validates the workspace lifetime and view registration before submitting a reveal", () => {
  const manager = createPluginManager(
    new DownloadManager(tauriDownloadBackend),
    { lease: vi.fn(), workspace: () => null, claimed: vi.fn() }, commands, async () => [],
  );
  const ref = { id: "ws", instance: createWorkspaceInstance() };
  manager.wireDeckAccess({
    workspaces: () => [{ ...ref, folders: [], name: "ws", worktreeBaseDir: null, panes: [] }],
    roots: () => new Map(),
    setPluginSlot: vi.fn(),
  });
  const reveal = vi.fn();
  const unwire = manager.wireDeckUi({ reveal });
  const { views } = manager.pluginRegistries;
  const handle = views.add("p", {
    id: "one", label: "One",
    create: () => { throw new Error("a command must not create a renderer"); },
  });
  expect(manager.revealPluginView({ ...ref, instance: createWorkspaceInstance() }, "p", "one")).toBe(false);
  expect(manager.revealPluginView(ref, "q", "one")).toBe(false);
  expect(manager.revealPluginView(ref, "p", "gone")).toBe(false);
  expect(reveal).not.toHaveBeenCalled();
  expect(manager.revealPluginView(ref, "p", "one")).toBe(true);
  expect(reveal).toHaveBeenCalledExactlyOnceWith(ref, views.list()[0]);
  manager.pluginViews.present({
    registration: views.list()[0],
    facts: {
      place: "panel", interactive: true, selectedPaneId: null,
      workspace: { ...ref, cwd: "/", name: "ws", panes: [], teams: [] },
    },
    onOpenPreview: vi.fn(),
  });
  expect(manager.revealPluginView(ref, "p", "one")).toBe(false);
  expect(reveal).toHaveBeenCalledOnce();
  handle.dispose();
  expect(manager.revealPluginView(ref, "p", "one")).toBe(false);
  expect(reveal).toHaveBeenCalledOnce();
  unwire();
});
