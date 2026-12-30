import { describe, expect, it, vi } from "vitest";
import type {
  PluginManifest,
  PluginServices,
  PluginStorage,
} from "@keepdeck/plugin-api";
import { createContributionRegistries } from "../registries/contributions";
import { buildPluginContext } from "./context";
import type { PluginHostDeps } from "./deps";
import { speechTranscript, speechCapture } from "@keepdeck/plugin-api/testing";

const manifest = (
  id: string,
  overrides: Partial<PluginManifest> = {},
): PluginManifest => ({
  id,
  name: id,
  version: "1.0.0",
  minApiVersion: 1,
  category: "deck",
  capabilities: [],
  contributes: {},
  ...overrides,
});

/** A manifest declaring the contributions the happy-path tests register. */
const declaring = (id: string): PluginManifest =>
  manifest(id, {
    contributes: {
      views: [{ id: "t", label: "T" }],
      fileOpeners: [{ id: "peek", label: "Peek" }],
      overlays: [{ id: "viewer", label: "Viewer" }],
      commands: [{ id: "go", label: "Go" }],
      settings: true,
    },
  });

/** A disposable whose `dispose` is a spy — lets a test assert exactly how many
 * times an event subscription was torn down. */
const spyDisposable = () => ({ dispose: vi.fn() });

function fakeDeps() {
  const logger = { info: vi.fn(), warn: vi.fn(), error: vi.fn() };
  const storage: PluginStorage = {
    workspace: vi.fn(() => storage.global),
    global: { get: vi.fn(), set: vi.fn(), delete: vi.fn() },
  };
  const settingsView = {
    read: vi.fn(async () => ({})),
    write: vi.fn(async () => {}),
    onChange: vi.fn(spyDisposable),
  };
  const services: PluginServices = {
    downloads: {
      start: vi.fn(async function* () {}),
      cancel: vi.fn(async () => {}),
      exists: vi.fn(async () => false),
      remove: vi.fn(async () => {}),
    },
    speech: {
      engines: vi.fn(async () => ["whisper" as const]),
      devices: vi.fn(async () => []),
      startCapture: vi.fn(async () => speechCapture({
        stop: vi.fn(async () => speechTranscript({ text: "", seconds: 0, level: 0 })),
        cancel: vi.fn(async () => {}),
      })),
    },
    clipboard: {
      writeText: vi.fn(async () => {}),
      readText: vi.fn(async () => ""),
    },
    exec: {
      runOnce: vi.fn(async () => ({ ran: true, ok: true, said: "" })),
      read: vi.fn(async () => ({ ok: true, stdout: "" })),
    },
    rpc: { request: vi.fn() },
    http: { get: vi.fn() },
    env: { get: vi.fn() },
    sessions: { spawn: vi.fn(), spawnTerminal: vi.fn() },
    ports: { allocate: vi.fn() },
    opener: { openUrl: vi.fn(), openPath: vi.fn(), openPathWith: vi.fn() },
    fs: { readDir: vi.fn(), readFile: vi.fn(), watch: vi.fn(() => ({ ready: Promise.resolve(), dispose: vi.fn() })) },
    sessionStore: { read: vi.fn() },
    sqlite: {
      query: vi.fn(() => Promise.resolve({ rows: [], stopped: "exhausted" as const, payloadBytes: 0 })),
    },
    fsWrite: {
      mkdir: vi.fn(() => Promise.resolve()),
      copyFile: vi.fn(() => Promise.resolve()),
      remove: vi.fn(() => Promise.resolve()),
      writeFile: vi.fn(() => Promise.resolve()),
      appendLine: vi.fn(() => Promise.resolve()),
      move: vi.fn(() => Promise.resolve()),
      copyDir: vi.fn(() => Promise.resolve()),
    },
    git: {
      status: vi.fn(),
      diffFile: vi.fn(),
      fileAt: vi.fn(),
      history: vi.fn(),
      branches: vi.fn(),
      changedFiles: vi.fn(),
      watch: vi.fn(() => ({ ready: Promise.resolve(), dispose: vi.fn() })),
    },
  };
  const events = {
    onWorkspaceClosed: vi.fn(spyDisposable),
    onPaneSelected: vi.fn(spyDisposable),
    onDeckChanged: vi.fn(spyDisposable),
  };
  const ui = { setOverlayVisible: vi.fn(), setOverlayCovers: vi.fn() };
  const commandsPort = {
    register: vi.fn(spyDisposable),
    execute: vi.fn(async () => ({ ok: true, value: null }) as const),
    list: vi.fn(async () => []),
  };
  const deps: PluginHostDeps = {
    storage: vi.fn(() => storage),
    workspaces: vi.fn(() => ({ dir: vi.fn(async () => "/plugin-workspaces/p/ws") })),
    settings: vi.fn(() => settingsView),
    events,
    services: vi.fn(() => services),
    processes: { stop: vi.fn(async () => {}) },
    commands: vi.fn(() => commandsPort),
    resources: vi.fn(() => ({ path: vi.fn(async () => null) })),
    terminalView: vi.fn((pluginId: string) => {
      const View = () => null;
      View.displayName = `TerminalView of ${pluginId}`;
      return View;
    }),
    ui,
    notifications: vi.fn(() => vi.fn()),
    log: vi.fn(() => logger),
    hostFacts: { settings: vi.fn(async () => ({ terminalScrollback: 10_000 })) },
  };
  return { deps, logger, events, settingsView, storage, services, ui, commandsPort };
}

const createView = () => ({ Component: () => null, update() {}, dispose() {} });

describe("buildPluginContext — the host's terminals, by tier", () => {
  it("gives a built-in the terminal view made for it, once per activation, and the terminal door", async () => {
    const { deps, services } = fakeDeps();
    const { ctx } = buildPluginContext(manifest("p"), "builtin", createContributionRegistries(), deps);
    expect(deps.terminalView).toHaveBeenCalledTimes(1);
    expect(deps.terminalView).toHaveBeenCalledWith("p");
    const view = ctx.ui.TerminalView;
    expect(view?.displayName).toBe("TerminalView of p");
    // Read again, it is the same component: a new one would remount its hole.
    expect(ctx.ui.TerminalView).toBe(view);
    expect(deps.terminalView).toHaveBeenCalledTimes(1);
    const onExit = vi.fn();
    await ctx.services.sessions.spawnTerminal?.({ cols: 80, rows: 24 }, onExit);
    expect(services.sessions.spawnTerminal).toHaveBeenCalledWith({ cols: 80, rows: 24 }, onExit);
  });

  it("gives an external plugin neither: its processes' bytes stay its own", async () => {
    const { deps, services } = fakeDeps();
    const { ctx } = buildPluginContext(manifest("p"), "external", createContributionRegistries(), deps);
    expect(ctx.ui.TerminalView).toBeUndefined();
    expect("TerminalView" in ctx.ui).toBe(false);
    expect(ctx.services.sessions.spawnTerminal).toBeUndefined();
    expect(deps.terminalView).not.toHaveBeenCalled();
    const onEvent = vi.fn();
    await ctx.services.sessions.spawn({ cols: 80, rows: 24 }, onEvent);
    expect(services.sessions.spawn).toHaveBeenCalledWith({ cols: 80, rows: 24 }, onEvent);
  });
});

describe("buildPluginContext", () => {
  it("routes UI and settings registrations into the matching registries, tagged by plugin", () => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const { ctx } = buildPluginContext(declaring("p"), "builtin", registries, deps);

    const view = { id: "t", label: "T", create: createView };
    ctx.ui.registerView(view);
    ctx.settings.registerSection({ label: "S", fields: [] });

    expect(registries.views.list()).toEqual([{ pluginId: "p", entry: view }]);
    expect(registries.settingsSections.list()).toEqual([
      { pluginId: "p", entry: { label: "S", fields: [] } },
    ]);
  });

  it("routes a declared file-open handler into its registry and out on dispose", () => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const { ctx } = buildPluginContext(declaring("p"), "builtin", registries, deps);

    const handler = { id: "peek", label: "Peek", open: async () => true };
    const handle = ctx.openers.register(handler);
    expect(registries.fileOpeners.list()).toEqual([
      { pluginId: "p", entry: handler },
    ]);
    handle.dispose();
    expect(registries.fileOpeners.list()).toEqual([]);

    // Undeclared id → refused, fail-closed like every contribution.
    expect(() =>
      ctx.openers.register({ id: "ghost", label: "G", open: async () => true }),
    ).toThrow('contribution not declared in the manifest: fileOpeners "ghost"');
  });

  it("routes a declared overlay into its registry and refuses an undeclared one", () => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const { ctx } = buildPluginContext(declaring("p"), "builtin", registries, deps);

    const overlay = { id: "viewer", Component: () => null };
    const handle = ctx.ui.registerOverlay(overlay);
    expect(registries.overlays.list()).toEqual([
      { pluginId: "p", entry: overlay },
    ]);
    handle.dispose();
    expect(registries.overlays.list()).toEqual([]);

    expect(() =>
      ctx.ui.registerOverlay({ id: "ghost", Component: () => null }),
    ).toThrow('contribution not declared in the manifest: overlays "ghost"');
  });

  it("routes a declared command to the port and refuses an undeclared one", () => {
    const registries = createContributionRegistries();
    const { deps, commandsPort } = fakeDeps();
    const { ctx } = buildPluginContext(declaring("p"), "builtin", registries, deps);

    const spec = { id: "go", title: "Go", args: [], run: () => null };
    ctx.commands.register(spec);
    expect(commandsPort.register).toHaveBeenCalledWith(spec);

    expect(() =>
      ctx.commands.register({ id: "ghost", title: "G", args: [], run: () => null }),
    ).toThrow('contribution not declared in the manifest: commands "ghost"');

    // Execute/list forward untouched — permissions live in the port.
    void ctx.commands.execute("agent.spawn", { workspace: "w" });
    expect(commandsPort.execute).toHaveBeenCalledWith("agent.spawn", {
      workspace: "w",
    });
  });

  it("forwards setOverlayVisible to the host UI port with the plugin's identity", () => {
    const registries = createContributionRegistries();
    const { deps, ui } = fakeDeps();
    const { ctx } = buildPluginContext(declaring("p"), "builtin", registries, deps);

    ctx.ui.setOverlayVisible("viewer", false);
    expect(ui.setOverlayVisible).toHaveBeenCalledWith("p", "viewer", false);
  });

  it("forwards setOverlayCovers with the plugin's identity, and refuses an undeclared id", () => {
    // A covering overlay pauses the deck; an id the manifest never declared
    // must not be able to do that.
    const registries = createContributionRegistries();
    const { deps, ui } = fakeDeps();
    const { ctx } = buildPluginContext(declaring("p"), "builtin", registries, deps);

    ctx.ui.setOverlayCovers("viewer", true);
    expect(ui.setOverlayCovers).toHaveBeenCalledWith("p", "viewer", true);
    expect(() => ctx.ui.setOverlayCovers("ghost", true)).toThrow(
      'contribution not declared in the manifest: overlays "ghost"',
    );
    expect(ui.setOverlayCovers).toHaveBeenCalledTimes(1);
  });

  it("refuses setOverlayVisible for an UNDECLARED overlay id — no key seeding", () => {
    const registries = createContributionRegistries();
    const { deps, ui } = fakeDeps();
    const { ctx } = buildPluginContext(declaring("p"), "builtin", registries, deps);

    expect(() => ctx.ui.setOverlayVisible("ghost", true)).toThrow(
      'contribution not declared in the manifest: overlays "ghost"',
    );
    expect(ui.setOverlayVisible).not.toHaveBeenCalled();
  });

  it("refuses any contribution the manifest does not declare", () => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    // Declares view "t" + settings — registering anything else must throw.
    const { ctx } = buildPluginContext(declaring("p"), "builtin", registries, deps);

    expect(() =>
      ctx.ui.registerView({ id: "other", label: "O", create: createView }),
    ).toThrow('views "other"');
    expect(() =>
      ctx.ui.registerTopBarAction({ id: "a", title: "A", run() {} }),
    ).toThrow('topBarActions "a"');
    expect(registries.views.list()).toEqual([]);
    expect(registries.topBarActions.list()).toEqual([]);

    // And settings is gated by its boolean flag.
    const bare = buildPluginContext(
      manifest("q"),
      "builtin",
      registries,
      deps,
    );
    expect(() =>
      bare.ctx.settings.registerSection({ label: "S", fields: [] }),
    ).toThrow("settings");
  });

  it("refuses a second LIVE registration under a name already taken", () => {
    // The chrome keys its lists by plugin and contribution id, so two live
    // entries under one name are two elements React cannot tell apart.
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const { ctx } = buildPluginContext(declaring("p"), "builtin", registries, deps);

    const view = { id: "t", label: "T", create: createView };
    const handle = ctx.ui.registerView(view);
    expect(() => ctx.ui.registerView(view)).toThrow(
      'contribution already registered: views "t"',
    );
    expect(registries.views.list()).toHaveLength(1);

    // Disposing frees the name again — re-registering as a plugin's own state
    // changes is ordinary, and by then there is nothing to collide with.
    handle.dispose();
    expect(registries.views.list()).toEqual([]);
    ctx.ui.registerView(view);
    expect(registries.views.list()).toHaveLength(1);
  });

  it("does not hold a name for a registration that threw", () => {
    // The refusal comes from INSIDE the registration — an empty title is
    // caught by the title gate, after the name has been taken. Held on to,
    // the plugin's corrected second attempt would be refused against an empty
    // registry, and only a restart would clear it.
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const { ctx } = buildPluginContext(
      manifest("p", { contributes: { topBarActions: [{ id: "a", label: "A" }] } }),
      "builtin",
      registries,
      deps,
    );

    expect(() =>
      ctx.ui.registerTopBarAction({ id: "a", title: "  ", run() {} }),
    ).toThrow('contribution has no title: topBarActions "a"');
    expect(registries.topBarActions.list()).toEqual([]);

    // The name is free, so the fixed registration goes through.
    ctx.ui.registerTopBarAction({ id: "a", title: "Run", run() {} });
    expect(registries.topBarActions.list()).toHaveLength(1);
  });

  it("frees every claimed name when the plugin is swept", () => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const first = buildPluginContext(declaring("p"), "builtin", registries, deps);
    first.ctx.ui.registerView({ id: "t", label: "T", create: createView });
    first.disposeAll();

    // A fresh activation is a fresh context, so a reload cannot be refused by
    // the names its own previous life was holding.
    const second = buildPluginContext(declaring("p"), "builtin", registries, deps);
    expect(() =>
      second.ctx.ui.registerView({ id: "t", label: "T", create: createView }),
    ).not.toThrow();
    expect(registries.views.list()).toHaveLength(1);
  });

  it("agent registration passes the same declaration gate", () => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const { ctx } = buildPluginContext(
      manifest("cli", {
        category: "cli",
        capabilities: [{ kind: "exec", commands: ["claude", "codex"] }],
        contributes: { agents: [{ id: "claude", label: "Claude Code", features: [] }] },
      }),
      "builtin",
      registries,
      deps,
    );

    const agent = {
      id: "claude",
      label: "Claude Code",
      detect: { bin: "claude" },
      hooks: {},
    };
    ctx.agents.register(agent);
    expect(registries.agents.list()).toEqual([
      { pluginId: "cli", entry: agent },
    ]);
    expect(() =>
      ctx.agents.register({ ...agent, id: "codex" }),
    ).toThrow('agents "codex"');
  });

  it("refuses an agent id another plugin already registered", () => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const cliManifest = (id: string) =>
      manifest(id, {
        category: "cli",
        capabilities: [{ kind: "exec", commands: ["claude"] }],
        contributes: { agents: [{ id: "claude", label: "Claude Code", features: [] }] },
      });
    const agent = {
      id: "claude",
      label: "Claude Code",
      detect: { bin: "claude" },
      hooks: {},
    };

    const first = buildPluginContext(cliManifest("first"), "builtin", registries, deps);
    first.ctx.agents.register(agent);

    // Agent ids are a global namespace — pickers and spawn resolution go by
    // id, so a silent duplicate would ride the first plugin's identity. The
    // throw lands the SECOND plugin `failed`, naming who holds the id.
    const second = buildPluginContext(cliManifest("second"), "external", registries, deps);
    expect(() => second.ctx.agents.register({ ...agent })).toThrow(
      'already registered by plugin "first"',
    );
    expect(registries.agents.list()).toHaveLength(1);

    // The holder deactivating frees the id — re-registration is not blocked
    // by a plugin that no longer owns anything.
    first.disposeAll();
    expect(() => second.ctx.agents.register({ ...agent })).not.toThrow();
  });

  it("writes a declared settings key — a field's or a stored one — and refuses any other", async () => {
    const registries = createContributionRegistries();
    const { deps, settingsView } = fakeDeps();
    const { ctx } = buildPluginContext(declaring("p"), "builtin", registries, deps);
    ctx.settings.registerSection({
      label: "S",
      fields: [{ kind: "boolean", key: "on", label: "On", default: false }],
      stored: ["microphone"],
    });

    await ctx.settings.write("on", true);
    await ctx.settings.write("microphone", { id: "a", name: "A" });
    expect(settingsView.write).toHaveBeenCalledWith("on", true);
    expect(settingsView.write).toHaveBeenCalledWith("microphone", { id: "a", name: "A" });

    await expect(ctx.settings.write("stray", 1)).rejects.toThrow(/not declared: stray/);
    expect(settingsView.write).toHaveBeenCalledTimes(2);
  });

  it("threads storage/services/settings through the ports, namespaced by id", async () => {
    const { deps, storage, services, settingsView } = fakeDeps();
    const m = manifest("p");
    const { ctx } = buildPluginContext(m, "builtin", createContributionRegistries(), deps);

    expect(ctx.storage).toBe(storage);
    expect(deps.storage).toHaveBeenCalledWith("p");
    expect(deps.services).toHaveBeenCalledWith(m, "builtin");
    // Every service passes through as the gate built it…
    expect(ctx.services.ports).toBe(services.ports);
    expect(ctx.services.sessions).toBe(services.sessions);
    expect(ctx.services.downloads).toBe(services.downloads);
    // …except the two watches, which are wrapped so their OS watcher is
    // tracked like every other Disposable this context hands out.
    expect(ctx.services.fs.readDir).toBe(services.fs.readDir);
    expect(ctx.services.fs.watch).not.toBe(services.fs.watch);
    expect(ctx.services.git.watch).not.toBe(services.git.watch);

    await ctx.settings.read();
    expect(settingsView.read).toHaveBeenCalledTimes(1);
  });

  it("disposeAll tears down every outstanding subscription once", () => {
    const { deps, events } = fakeDeps();
    const { ctx, disposeAll } = buildPluginContext(
      manifest("p"),
      "builtin",
      createContributionRegistries(),
      deps,
    );

    ctx.events.onDeckChanged(() => {});
    ctx.events.onPaneSelected(() => {});
    const deck = events.onDeckChanged.mock.results[0].value.dispose;
    const pane = events.onPaneSelected.mock.results[0].value.dispose;

    disposeAll();
    expect(deck).toHaveBeenCalledTimes(1);
    expect(pane).toHaveBeenCalledTimes(1);
  });

  it("retires a refused watch before unload, even if the caller already disposed it", async () => {
    const { deps, services } = fakeDeps();
    const { ctx, disposeAll } = buildPluginContext(
      manifest("p"),
      "builtin",
      createContributionRegistries(),
      deps,
    );
    const denied = new Error("watch_unavailable");
    const fs = vi.fn();
    const git = vi.fn();
    vi.mocked(services.fs.watch).mockReturnValueOnce({ ready: Promise.reject(denied), dispose: fs });
    vi.mocked(services.git.watch).mockReturnValueOnce({ ready: Promise.reject(denied), dispose: git });
    const refused = ctx.services.fs.watch("/repo", vi.fn());
    const closed = ctx.services.git.watch("/repo", vi.fn());
    closed.dispose();
    await expect(refused.ready).rejects.toBe(denied);
    await expect(closed.ready).rejects.toBe(denied);
    expect(fs).toHaveBeenCalledOnce();
    expect(git).toHaveBeenCalledOnce();
    refused.dispose();
    disposeAll();
    expect(fs).toHaveBeenCalledOnce();
    expect(git).toHaveBeenCalledOnce();
  });

  it("disposeAll stops watches the plugin opened through ctx.services", () => {
    const { deps, services } = fakeDeps();
    const { ctx, disposeAll } = buildPluginContext(
      manifest("p"),
      "builtin",
      createContributionRegistries(),
      deps,
    );

    // A built-in may watch directly instead of going through a registration.
    // The Disposable owns an OS watcher, so it has to be torn down with the
    // rest — nothing else holds the handle after deactivate.
    ctx.services.fs.watch("/repo", () => {});
    ctx.services.git.watch("/repo", () => {});
    const fsWatch = vi.mocked(services.fs.watch).mock.results[0].value.dispose;
    const gitWatch = vi.mocked(services.git.watch).mock.results[0].value.dispose;

    disposeAll();
    expect(fsWatch).toHaveBeenCalledTimes(1);
    expect(gitWatch).toHaveBeenCalledTimes(1);
  });

  it("disposeAll stops the processes the host keeps for a plugin that declares servers, once", () => {
    const { deps } = fakeDeps();
    const server = { id: "app", command: "tool", args: [], methods: ["read"] };
    const withServers = buildPluginContext(
      manifest("p", { capabilities: [{ kind: "exec", commands: ["tool"], servers: [server] }] }),
      "builtin",
      createContributionRegistries(),
      deps,
    );
    const without = buildPluginContext(
      manifest("q", { capabilities: [{ kind: "exec", commands: ["tool"] }] }),
      "builtin",
      createContributionRegistries(),
      deps,
    );

    withServers.disposeAll();
    withServers.disposeAll();
    without.disposeAll();

    expect(deps.processes.stop).toHaveBeenCalledTimes(1);
    expect(deps.processes.stop).toHaveBeenCalledWith("p");
  });

  it("logs a failed stop instead of letting it escape the sweep", async () => {
    const { deps, logger } = fakeDeps();
    vi.mocked(deps.processes.stop).mockRejectedValueOnce(new Error("gone"));
    const server = { id: "app", command: "tool", args: [], methods: ["read"] };
    const { disposeAll } = buildPluginContext(
      manifest("p", { capabilities: [{ kind: "exec", commands: ["tool"], servers: [server] }] }),
      "builtin",
      createContributionRegistries(),
      deps,
    );

    disposeAll();
    await vi.waitFor(() =>
      expect(logger.error).toHaveBeenCalledWith(expect.stringContaining("stopping its processes failed: gone")),
    );
  });

  it("an early manual dispose retires the brace — disposeAll never runs it again", () => {
    const { deps, events } = fakeDeps();
    const { ctx, disposeAll } = buildPluginContext(
      manifest("p"),
      "builtin",
      createContributionRegistries(),
      deps,
    );

    const handle = ctx.events.onDeckChanged(() => {});
    const inner = events.onDeckChanged.mock.results[0].value.dispose;

    handle.dispose();
    expect(inner).toHaveBeenCalledTimes(1);
    disposeAll();
    expect(inner).toHaveBeenCalledTimes(1);
  });

  it("a throwing disposer is logged and does not abort the sweep", () => {
    const { deps, events, logger } = fakeDeps();
    const boom = {
      dispose: vi.fn(() => {
        throw new Error("boom");
      }),
    };
    const ok = spyDisposable();
    events.onDeckChanged.mockReturnValueOnce(boom).mockReturnValueOnce(ok);

    const { ctx, disposeAll } = buildPluginContext(
      manifest("p"),
      "builtin",
      createContributionRegistries(),
      deps,
    );
    ctx.events.onDeckChanged(() => {});
    ctx.events.onDeckChanged(() => {});

    expect(() => disposeAll()).not.toThrow();
    expect(boom.dispose).toHaveBeenCalledTimes(1);
    expect(ok.dispose).toHaveBeenCalledTimes(1);
    expect(logger.error).toHaveBeenCalledTimes(1);
  });
});

describe("an agent's presentation at registration", () => {
  const register = (presentation: unknown) => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const { ctx } = buildPluginContext(
      manifest("cli", {
        category: "cli",
        capabilities: [{ kind: "exec", commands: ["tool"] }],
        contributes: { agents: [{ id: "tool", label: "Tool", features: [] }] },
      }),
      "builtin",
      registries,
      deps,
    );
    const entry = { id: "tool", label: "Tool", detect: { bin: "tool" }, hooks: {} };
    // Through `Reflect.set`, a value the contract type would refuse at
    // compile time reaches the runtime check as an external realm's would.
    Reflect.set(entry, "presentation", presentation);
    ctx.agents.register(entry);
    return registries;
  };

  it("accepts glyphs, labels and a #RRGGBB colour", () => {
    const registries = register({ oscLeadingGlyphs: ["✶"], failureLabels: { e: "E" }, chartColor: "#3987e5" });
    expect(registries.agents.list()).toHaveLength(1);
  });

  it("refuses a colour the charts cannot draw, empty or control text, or an array of labels", () => {
    for (const presentation of [
      { chartColor: "blue" },
      { chartColor: "#12345" },
      { oscLeadingGlyphs: [""] },
      { oscLeadingGlyphs: ["\u001b[31m"] },
      { failureLabels: { e: "x".repeat(65) } },
      { failureLabels: ["E"] },
    ]) {
      expect(() => register(presentation), JSON.stringify(presentation)).toThrow("presentation is malformed");
    }
  });
});

describe("the agent-binary exec gate", () => {
  it("refuses an agent whose binary no exec capability covers", () => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const { ctx } = buildPluginContext(
      manifest("cli", {
        category: "cli",
        contributes: { agents: [{ id: "gemini", label: "Gemini", features: [] }] },
      }),
      "builtin",
      registries,
      deps,
    );
    expect(() =>
      ctx.agents.register({
        id: "gemini",
        label: "Gemini",
        detect: { bin: "gemini" },
        hooks: {},
      }),
    ).toThrow("exec capability");
    expect(registries.agents.list()).toEqual([]);
  });

  it("refuses an agent whose detect.bin drifts from the manifest's declared bin", () => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const { ctx } = buildPluginContext(
      manifest("cli", {
        category: "cli",
        capabilities: [{ kind: "exec", commands: ["gemini", "gemini-next"] }],
        contributes: {
          agents: [{ id: "gemini", label: "Gemini", bin: "gemini", features: [] }],
        },
      }),
      "builtin",
      registries,
      deps,
    );
    // exec-covered but NOT the declared bin — the static declaration the
    // activation gate reads must agree with the runtime registration.
    expect(() =>
      ctx.agents.register({
        id: "gemini",
        label: "Gemini",
        detect: { bin: "gemini-next" },
        hooks: {},
      }),
    ).toThrow('does not match the manifest\'s declared bin "gemini"');
    expect(registries.agents.list()).toEqual([]);
  });

  it("matches the drift check per agent id, not by list position", () => {
    const registries = createContributionRegistries();
    const { deps } = fakeDeps();
    const { ctx } = buildPluginContext(
      manifest("cli", {
        category: "cli",
        capabilities: [{ kind: "exec", commands: ["alpha", "beta", "gamma"] }],
        contributes: {
          agents: [
            { id: "alpha", label: "Alpha", bin: "alpha", features: [] },
            { id: "beta", label: "Beta", bin: "beta", features: [] },
          ],
        },
      }),
      "builtin",
      registries,
      deps,
    );
    // The FIRST agent is fine; the SECOND drifts — a positional lookup would
    // either pass it or blame the wrong id.
    ctx.agents.register({ id: "alpha", label: "Alpha", detect: { bin: "alpha" }, hooks: {} });
    expect(() =>
      ctx.agents.register({
        id: "beta",
        label: "Beta",
        detect: { bin: "gamma" },
        hooks: {},
      }),
    ).toThrow('agent "beta"');
    expect(registries.agents.list().map((c) => c.entry.id)).toEqual(["alpha"]);
  });
});
