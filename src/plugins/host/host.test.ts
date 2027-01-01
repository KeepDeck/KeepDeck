import { describe, expect, it, vi } from "vitest";
import {
  API_VERSION,
  MIN_COMPATIBLE_API_VERSION,
  type GitOperations,
  type KeepDeckPlugin,
  type PluginContext,
  type PluginManifest,
  type PluginServices,
  type PluginStorage,
} from "@keepdeck/plugin-api";
import {
  createContributionRegistries,
  type ContributionRegistries,
} from "../registries/contributions";
import type { InstalledPlugin, PluginStatus } from "../model/installed";
import type { PluginHostDeps } from "./deps";
import { PluginHost } from "./host";
import { speechTranscript, speechCapture } from "@keepdeck/plugin-api/testing";
import { createGitOperations } from "../../app/plugins/gitOperations";
import type { StartWorkspace } from "../../ipc/generated/lifecycle/StartWorkspace";

const manifest = (
  id: string,
  overrides: Partial<PluginManifest> = {},
): PluginManifest => ({
  id,
  name: id,
  version: "1.0.0",
  minApiVersion: API_VERSION,
  category: "deck",
  capabilities: [],
  // Declare the tab `registrar` registers — registration is manifest-gated.
  contributes: { views: [{ id, label: id }] },
  ...overrides,
});

const spyDisposable = () => ({ dispose: vi.fn() });

function fakeDeps() {
  const logger = { info: vi.fn(), warn: vi.fn(), error: vi.fn() };
  const storage: PluginStorage = {
    workspace: vi.fn(() => storage.global),
    global: { get: vi.fn(), set: vi.fn(), delete: vi.fn() },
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
    sessions: { spawn: vi.fn() },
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
  const isEnabled = vi.fn((_id: string) => true);
  const onEnabledChanged = vi.fn();
  const deps: PluginHostDeps = {
    storage: vi.fn(() => storage),
    workspaces: vi.fn(() => ({ dir: vi.fn(async () => "/plugin-workspaces/p/ws") })),
    settings: vi.fn(() => ({
      read: vi.fn(async () => ({})),
      write: vi.fn(async () => {}),
      onChange: vi.fn(spyDisposable),
    })),
    events,
    services: vi.fn(() => services),
    processes: { stop: vi.fn(async () => {}) },
    commands: vi.fn(() => ({
      register: vi.fn(spyDisposable),
      execute: vi.fn(async () => ({ ok: true, value: null }) as const),
      list: vi.fn(async () => []),
    })),
    resources: vi.fn(() => ({ path: vi.fn(async () => null) })),
    terminalView: vi.fn(() => () => null),
    ui: { setOverlayVisible: vi.fn(), setOverlayCovers: vi.fn() },
    notifications: vi.fn(() => vi.fn()),
    log: vi.fn(() => logger),
    hostFacts: { settings: vi.fn(async () => ({ terminalScrollback: 10_000 })) },
    isEnabled,
    onEnabledChanged,
  };
  return { deps, logger, events, isEnabled, onEnabledChanged };
}

/** A plugin whose `activate` contributes one view tagged with its own id —
 * enough to observe activation order and cascade cleanup. */
const registrar = (deactivate = vi.fn()): KeepDeckPlugin => ({
  activate: vi.fn((ctx: PluginContext) => {
    ctx.ui.registerView({
      id: ctx.manifest.id,
      label: ctx.manifest.id,
      create: () => ({ Component: () => null, update() {}, dispose() {} }),
    });
    ctx.events.onDeckChanged(() => {});
  }),
  deactivate,
});

const statusOf = (host: PluginHost, id: string): PluginStatus | undefined =>
  host.getInstalled().find((p: InstalledPlugin) => p.manifest.id === id)
    ?.status;

const viewOwners = (registries: ContributionRegistries): string[] =>
  registries.views.list().map((c) => c.pluginId);

const allEmpty = (registries: ContributionRegistries): boolean =>
  [
    registries.views,
    registries.topBarActions,
    registries.paneActions,
    registries.settingsSections,
    registries.agents,
  ].every((r) => r.list().length === 0);

describe("PluginHost", () => {
  it("activates built-ins first, then external, in install order — contributions follow", async () => {
    const { deps } = fakeDeps();
    const registries = createContributionRegistries();
    const host = new PluginHost(deps, registries);

    host.install({ manifest: manifest("b2"), load: async () => registrar() }, "builtin");
    host.install({ manifest: manifest("e1"), load: async () => registrar() }, "external");
    host.install({ manifest: manifest("b1"), load: async () => registrar() }, "builtin");
    await host.activateAll();

    expect(viewOwners(registries)).toEqual(["b2", "b1", "e1"]);
    expect(statusOf(host, "e1")).toEqual({ kind: "active" });
  });

  it("is idempotent — activating an already-active plugin does not reload or re-register", async () => {
    const { deps } = fakeDeps();
    const registries = createContributionRegistries();
    const host = new PluginHost(deps, registries);
    const load = vi.fn(async () => registrar());
    host.install({ manifest: manifest("p"), load }, "builtin");

    await host.activate("p");
    await host.activate("p");
    expect(load).toHaveBeenCalledTimes(1);
    expect(viewOwners(registries)).toEqual(["p"]);
  });

  it("rejects a duplicate id — first install wins and the loader never runs", async () => {
    const { deps, logger } = fakeDeps();
    const host = new PluginHost(deps, createContributionRegistries());
    const first = vi.fn(async () => registrar());
    const second = vi.fn(async () => registrar());

    host.install({ manifest: manifest("p"), load: first }, "builtin");
    host.install({ manifest: manifest("p"), load: second }, "external");
    await host.activateAll();

    expect(logger.warn).toHaveBeenCalledTimes(1);
    expect(logger.warn.mock.calls[0][0]).toContain("duplicate");
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).not.toHaveBeenCalled();
    expect(statusOf(host, "p")).toEqual({ kind: "active" });
  });

  it.each(["builtin", "external"] as const)("refuses incompatible %s code even when required", async (source) => {
    const { deps } = fakeDeps();
    const host = new PluginHost(deps, createContributionRegistries());
    const load = vi.fn(async () => registrar());
    const id = source === "builtin" ? "keepdeck.git" : "p";
    host.install(
      { manifest: manifest(id, { minApiVersion: API_VERSION + 1 }), load },
      source,
    );

    await host.activate(id);

    const status = statusOf(host, id);
    expect(status?.kind).toBe("failed");
    if (status?.kind === "failed") {
      expect(status.reason).toContain(String(API_VERSION + 1));
      expect(status.reason).toContain(String(API_VERSION));
    }
    expect(load).not.toHaveBeenCalled();
  });

  it("fails a plugin older than the host's compatibility window", async () => {
    const { deps } = fakeDeps();
    const host = new PluginHost(deps, createContributionRegistries());
    const load = vi.fn(async () => registrar());
    host.install(
      {
        manifest: manifest("p", {
          minApiVersion: MIN_COMPATIBLE_API_VERSION - 1,
        }),
        load,
      },
      "external",
    );

    await host.activate("p");

    expect(statusOf(host, "p")?.kind).toBe("failed");
    expect(load).not.toHaveBeenCalled();
  });

  it("leaves ZERO residue when activate throws mid-registration", async () => {
    const { deps, events } = fakeDeps();
    const registries = createContributionRegistries();
    const host = new PluginHost(deps, registries);
    const activate = vi.fn((ctx: PluginContext) => {
      ctx.ui.registerView({ id: "d", label: "d", create: () => ({ Component: () => null, update() {}, dispose() {} }) });
      ctx.ui.registerTopBarAction({ id: "tb", title: "tb", run: () => {} });
      ctx.ui.registerPaneAction({ id: "pa", title: "pa", run: () => {} });
      ctx.settings.registerSection({ label: "s", fields: [] });
      ctx.agents.register({ id: "ag", label: "ag", detect: { bin: "x" }, hooks: {} });
      ctx.events.onDeckChanged(() => {});
      throw new Error("activate blew up");
    });
    host.install(
      {
        // Every kind declared — all registrations must land BEFORE the
        // plugin's own throw, so the sweep has real residue to clear.
        manifest: manifest("p", {
          capabilities: [{ kind: "exec", commands: ["x"] }],
          contributes: {
            views: [{ id: "d", label: "d" }],
            topBarActions: [{ id: "tb", label: "tb" }],
            paneActions: [{ id: "pa", label: "pa" }],
            settings: true,
            agents: [{ id: "ag", label: "ag", features: [] }],
          },
        }),
        load: async () => ({ activate }),
      },
      "builtin",
    );

    await host.activate("p");

    expect(allEmpty(registries)).toBe(true);
    expect(events.onDeckChanged.mock.results[0].value.dispose).toHaveBeenCalledTimes(1);
    const status = statusOf(host, "p");
    expect(status?.kind).toBe("failed");
    if (status?.kind === "failed") {
      expect(status.reason).toBe("activate blew up");
    }
  });

  it("reports every landing on failed through onPluginFailed", async () => {
    const { deps } = fakeDeps();
    const onPluginFailed = vi.fn();
    const host = new PluginHost(
      { ...deps, onPluginFailed },
      createContributionRegistries(),
    );

    // Route 1: refused before any code runs (API floor too new).
    host.install(
      { manifest: manifest("floor", { minApiVersion: API_VERSION + 1 }), load: async () => registrar() },
      "external",
    );
    await host.activate("floor");

    // Route 2: the plugin's own activate throws.
    host.install(
      {
        manifest: manifest("thrower"),
        load: async () => ({
          activate: () => {
            throw new Error("activate blew up");
          },
        }),
      },
      "builtin",
    );
    await host.activate("thrower");

    // A log line and a settings hint are where a failure hides; this hook is
    // how the owner shows it. Both routes go through the one fail() path.
    expect(onPluginFailed).toHaveBeenCalledTimes(2);
    expect(onPluginFailed.mock.calls[0][0].id).toBe("floor");
    expect(onPluginFailed.mock.calls[1][0].id).toBe("thrower");
    expect(onPluginFailed.mock.calls[1][1]).toBe("activate blew up");
  });

  it("never activates a disabled plugin", async () => {
    const { deps, isEnabled } = fakeDeps();
    isEnabled.mockReturnValue(false);
    const registries = createContributionRegistries();
    const host = new PluginHost(deps, registries);
    const load = vi.fn(async () => registrar());
    host.install({ manifest: manifest("p"), load }, "builtin");

    expect(statusOf(host, "p")).toEqual({ kind: "disabled" });
    await host.activateAll();
    expect(load).not.toHaveBeenCalled();
    expect(allEmpty(registries)).toBe(true);
  });

  it("uninstall runs the hook and clears contributions and event subscriptions", async () => {
    const { deps, events } = fakeDeps();
    const registries = createContributionRegistries();
    const host = new PluginHost(deps, registries);
    const deactivate = vi.fn();
    host.install(
      { manifest: manifest("p"), load: async () => registrar(deactivate) },
      "builtin",
    );

    await host.activate("p");
    expect(viewOwners(registries)).toEqual(["p"]);

    await host.uninstall("p");
    expect(deactivate).toHaveBeenCalledTimes(1);
    expect(allEmpty(registries)).toBe(true);
    expect(events.onDeckChanged.mock.results[0].value.dispose).toHaveBeenCalledTimes(1);
    expect(statusOf(host, "p")).toBeUndefined();
  });

  it("cancels preview reads and refuses both late pixels and a retained document on disable", async () => {
    const { deps } = fakeDeps();
    const host = new PluginHost(deps, createContributionRegistries());
    const render = vi.fn<import("@keepdeck/plugin-api").FsPreview["render"]>();
    const open = vi.fn(async () => ({
      file: { path: "/p", text: null, isBinary: true, readBytes: 4, size: 4, truncated: false },
      kind: "image" as const, render,
    }));
    const services = deps.services(manifest("p"), "builtin");
    services.fs.preview = open;
    services.fs.previewScope = () => ({ current: () => true, subscribe: () => () => {} });
    let fs!: PluginServices["fs"];
    host.install({
      manifest: manifest("p", { capabilities: [{ kind: "fs", scope: "workspace" }] }),
      load: async () => ({ activate(ctx) { fs = ctx.services.fs; } }),
    }, "builtin");
    await host.activate("p");
    const scope = fs.previewScope?.("/p");
    expect(scope?.current()).toBe(true);
    const document = await fs.preview?.("/p");
    if (!document) throw new Error("Missing file preview");
    let finish!: () => void;
    render.mockImplementation(() => new Promise(resolve => {
      finish = () => resolve({ kind: "image", width: 1, height: 1, src: "late" });
    }));
    const result = document.render("image");
    const disabling = host.setEnabled("p", false);
    expect(scope?.current()).toBe(false);
    expect(fs.previewScope?.("/p")).toBeNull();
    expect(render.mock.calls[0][1]?.aborted).toBe(true);
    finish();
    await expect(result).rejects.toBe("cancelled");
    await expect(document.render("image")).rejects.toBe("cancelled");
    await expect(fs.preview?.("/p")).rejects.toBe("cancelled");
    expect(render).toHaveBeenCalledOnce();
    expect(open).toHaveBeenCalledOnce();
    await disabling;
  });

  it("revokes views before disable waits for deactivate and rejects late registrations", async () => {
    const { deps } = fakeDeps();
    const registries = createContributionRegistries();
    const host = new PluginHost(deps, registries);
    let finish!: () => void;
    const pending = new Promise<void>((resolve) => { finish = resolve; });
    let register!: () => void;
    host.install({
      manifest: manifest("p"),
      load: async () => ({
        activate(ctx) {
          register = () => {
            ctx.ui.registerView({
              id: "p", label: "p",
              create: () => ({ Component: () => null, update() {}, dispose() {} }),
            });
          };
          register();
        },
        deactivate: () => pending,
      }),
    }, "builtin");
    await host.activate("p");
    expect(viewOwners(registries)).toEqual(["p"]);
    const disabling = host.setEnabled("p", false);
    expect(viewOwners(registries)).toEqual([]);
    register();
    expect(viewOwners(registries)).toEqual([]);
    finish();
    await disabling;
    expect(allEmpty(registries)).toBe(true);
  });

  it("a throwing deactivate hook still clears the plugin's contributions", async () => {
    const { deps } = fakeDeps();
    const registries = createContributionRegistries();
    const host = new PluginHost(deps, registries);
    const deactivate = vi.fn(() => {
      throw new Error("bad teardown");
    });
    host.install(
      { manifest: manifest("p"), load: async () => registrar(deactivate) },
      "builtin",
    );

    await host.activate("p");
    await host.setEnabled("p", false);

    expect(allEmpty(registries)).toBe(true);
    expect(statusOf(host, "p")).toEqual({ kind: "disabled" });
  });

  it("setEnabled(false) tears an active plugin down; setEnabled(true) re-activates it", async () => {
    const { deps, onEnabledChanged } = fakeDeps();
    const registries = createContributionRegistries();
    const host = new PluginHost(deps, registries);
    const deactivate = vi.fn();
    host.install(
      { manifest: manifest("p"), load: async () => registrar(deactivate) },
      "builtin",
    );
    await host.activate("p");

    await host.setEnabled("p", false);
    expect(deactivate).toHaveBeenCalledTimes(1);
    expect(allEmpty(registries)).toBe(true);
    expect(statusOf(host, "p")).toEqual({ kind: "disabled" });
    expect(onEnabledChanged).toHaveBeenCalledWith("p", false);

    await host.setEnabled("p", true);
    expect(statusOf(host, "p")).toEqual({ kind: "active" });
    expect(viewOwners(registries)).toEqual(["p"]);
    expect(onEnabledChanged).toHaveBeenCalledWith("p", true);
  });

  it("publishes a stable installed-snapshot that changes only on real change", async () => {
    const { deps } = fakeDeps();
    const host = new PluginHost(deps, createContributionRegistries());
    const listener = vi.fn();
    host.subscribe(listener);

    const before = host.getInstalled();
    host.install({ manifest: manifest("p"), load: async () => registrar() }, "builtin");
    const afterInstall = host.getInstalled();

    expect(listener).toHaveBeenCalledTimes(1);
    expect(afterInstall).not.toBe(before);
    expect(host.getInstalled()).toBe(afterInstall);

    await host.activate("p");
    expect(host.getInstalled()).not.toBe(afterInstall);
  });

  it("binds Git to a committed activation only and revokes before deactivation", async () => {
    const { deps } = fakeDeps();
    const ref = { id: "ws", instance: "current" };
    const roots = new Map<string, StartWorkspace>([[ref.id, {
      instance: ref.instance,
      assignedAt: 1,
      folders: { repo: { cwd: "/repo", assignedAt: 1 } },
      teams: {},
    }]]);
    const ipc = {
      bind: vi.fn().mockResolvedValueOnce("first").mockResolvedValueOnce("second"),
      revoke: vi.fn(async () => {}),
      discover: vi.fn().mockResolvedValue({ scope: "a" }),
      setup: vi.fn(), cancelSetup: vi.fn(),
      snapshot: vi.fn(),
      graph: vi.fn(),
      graphWindow: vi.fn().mockResolvedValue(null),
      branchSummary: vi.fn(),
      syncOptions: vi.fn(), startSync: vi.fn(), cancelSync: vi.fn(),
      search: vi.fn(),
      tree: vi.fn(),
      changes: vi.fn(),
      range: vi.fn(), exportPatch: vi.fn(), compareCommit: vi.fn(),
      cancelComparison: vi.fn(async () => {}),
      file: vi.fn(), fileTrace: vi.fn(),
      conflict: vi.fn(), applyConflict: vi.fn(), planIntegration: vi.fn(), planBranch: vi.fn(), worktrees: vi.fn().mockResolvedValue([]), projectWorktrees: vi.fn(), planWorktree: vi.fn(), remotes: vi.fn(), planRemote: vi.fn(), tag: vi.fn(), planTag: vi.fn(), submodules: vi.fn(), planSubmodule: vi.fn(), stashes: vi.fn(), planStash: vi.fn(), discardPoints: vi.fn(), planDiscard: vi.fn(), exportRecovery: vi.fn(), resetPoints: vi.fn(), planReset: vi.fn(), reflog: vi.fn(), planContact: vi.fn(), inspectContact: vi.fn(), acknowledgePush: vi.fn(), cancelContact: vi.fn(),
      planCommit: vi.fn(), publishCommit: vi.fn(), cancelCommit: vi.fn(),
      startPlan: vi.fn(), saveResolution: vi.fn(), commit: vi.fn(), commitRequirements: vi.fn(), prepareIndex: vi.fn(), decideIndex: vi.fn(),
      review: vi.fn(), reviewAccess: vi.fn(), reviewInputs: vi.fn(), compareLocal: vi.fn(),
      openReviewRound: vi.fn(), compareReviewRound: vi.fn(), reviewRound: vi.fn(),
      wait: vi.fn(),
    };
    deps.gitOperations = createGitOperations(() => roots, ipc);
    const host = new PluginHost(deps, createContributionRegistries());
    const ports: GitOperations[] = [];
    const revoked = { ok: false, error: "revoked" };
    const id = "keepdeck.git";
    const during: unknown[] = [];
    const plugin: KeepDeckPlugin = {
      async activate(ctx) {
        const port = ctx.services.gitOperations;
        if (!port) throw new Error("Missing Git service");
        ports.push(port);
        during.push(await port.discover(ref));
        if (ports.length === 1) throw new Error("failed activation");
      },
      async deactivate() {
        during.push(await ports[1].snapshot("a"));
      },
    };
    host.install({ manifest: manifest(id), load: async () => plugin }, "builtin");
    await host.activate(id);
    await host.activate(id);
    expect(await ports[0].discover(ref)).toEqual(revoked);
    expect(ipc.bind).not.toHaveBeenCalled();
    expect((await ports[1].discover(ref)).ok).toBe(true);
    await host.restart(id);
    expect(during).toEqual([revoked, revoked, revoked, revoked]);
    expect(await ports[1].discover(ref)).toEqual(revoked);
    expect((await ports[2].discover(ref)).ok).toBe(true);
    expect(ipc.revoke).toHaveBeenCalledExactlyOnceWith("first");
    const target = { workspace: ref.id, instance: ref.instance, assignedAt: 1, team: null, folderId: "repo" };
    expect(ipc.discover.mock.calls.map(([owner, selected]) => [owner, selected])).toEqual([["first", target], ["second", target]]);
    expect(ipc.snapshot).not.toHaveBeenCalled();
  });

  it("keeps the private Git port out of another built-in and an external namesake", async () => {
    const { deps } = fakeDeps();
    deps.gitOperations = vi.fn();
    const host = new PluginHost(deps, createContributionRegistries());
    const seen: unknown[] = [];
    const load = async () => ({ activate(ctx: PluginContext) { seen.push(ctx.services.gitOperations); } });
    host.install({ manifest: manifest("keepdeck.files"), load }, "builtin");
    host.install({ manifest: manifest("keepdeck.git"), load }, "external");
    await host.activateAll();
    expect(seen).toEqual([undefined, undefined]);
    expect(deps.gitOperations).not.toHaveBeenCalled();
  });

  it("protects the required built-in through load, activation and use, while restart still cleans up", async () => {
    const { deps, isEnabled, onEnabledChanged } = fakeDeps();
    isEnabled.mockReturnValue(false);
    const registries = createContributionRegistries();
    const host = new PluginHost(deps, registries);
    const id = "keepdeck.git";
    let loaded!: () => void;
    let started!: () => void;
    let finish!: () => void;
    const loading = new Promise<void>((ready) => { loaded = ready; });
    const activating = new Promise<void>((ready) => { started = ready; });
    const pending = new Promise<void>((ready) => { finish = ready; });
    const deactivate = vi.fn();
    const plugin = registrar(deactivate);
    const load = vi.fn(async () => {
      await loading;
      return {
        async activate(ctx: PluginContext) {
          await plugin.activate(ctx);
          started();
          await pending;
        },
        deactivate,
      };
    });
    host.install({ manifest: manifest(id), load }, "builtin");
    const refuse = async () => {
      const before = host.getInstalled();
      await host.setEnabled(id, false);
      await host.uninstall(id);
      expect(host.getInstalled()).toBe(before);
      expect(onEnabledChanged).not.toHaveBeenCalled();
      expect(deactivate).not.toHaveBeenCalled();
    };
    const boot = host.activateAll();
    expect("deactivate" in host).toBe(false);
    expect(load).toHaveBeenCalledOnce();
    await refuse();
    loaded();
    await activating;
    await refuse();
    finish();
    await boot;
    await refuse();
    expect(viewOwners(registries)).toEqual([id]);
    await host.restart(id);
    expect(deactivate).toHaveBeenCalledOnce();
    expect(load).toHaveBeenCalledTimes(2);
    expect(viewOwners(registries)).toEqual([id]);
    expect(statusOf(host, id)?.kind).toBe("active");
  });

  it("retries a failed required plugin with one live registration", async () => {
    const { registries, host } = hostWithRegistries();
    const id = "keepdeck.git";
    const plugin = registrar();
    const load = vi.fn(async () => plugin).mockResolvedValueOnce({
      async activate(ctx) {
        await plugin.activate(ctx);
        throw new Error("could not finish");
      },
    });
    host.install({ manifest: manifest(id), load }, "builtin");
    await host.activateAll();
    expect(statusOf(host, id)?.kind).toBe("failed");
    expect(allEmpty(registries)).toBe(true);
    await Promise.all([host.activate(id), host.activate(id)]);
    expect(load).toHaveBeenCalledTimes(2);
    expect(viewOwners(registries)).toEqual([id]);
    expect(statusOf(host, id)?.kind).toBe("active");
  });

  it("a mid-flight disable wins over the activation — disabled, zero residue", async () => {
    const { deps, registries, host } = hostWithRegistries();
    const deactivate = vi.fn();
    // A loader the test resolves by hand, holding the activation in flight.
    let release!: (plugin: KeepDeckPlugin) => void;
    const gate = new Promise<KeepDeckPlugin>((r) => {
      release = r;
    });
    host.install({ manifest: manifest("p"), load: () => gate }, "builtin");

    const activation = host.activate("p");
    await host.setEnabled("p", false);
    release(registrar(deactivate));
    await activation;

    expect(statusOf(host, "p")).toEqual({ kind: "disabled" });
    expect(allEmpty(registries)).toBe(true);
    // The fresh instance got its farewell even though it never committed.
    expect(deactivate).toHaveBeenCalledTimes(1);
    expect(deps.onEnabledChanged).toHaveBeenCalledWith("p", false);
  });

  it("a re-enable during the unwind reactivates, not left enabled-but-dead", async () => {
    const { registries, host } = hostWithRegistries();
    let releaseLoad!: (p: KeepDeckPlugin) => void;
    const loadGate = new Promise<KeepDeckPlugin>((r) => {
      releaseLoad = r;
    });
    // deactivate parks the unwind so a re-enable can land mid-teardown.
    let releaseDeact!: () => void;
    let deactEntered!: () => void;
    const entered = new Promise<void>((r) => {
      deactEntered = r;
    });
    const deactGate = new Promise<void>((r) => {
      releaseDeact = r;
    });
    const deactivate = vi.fn(() => {
      deactEntered();
      return deactGate;
    });

    host.install({ manifest: manifest("p"), load: () => loadGate }, "builtin");
    const activation = host.activate("p");
    await host.setEnabled("p", false); // disable while load() is in flight
    releaseLoad(registrar(deactivate)); // flight resumes → unwind → awaits deactivate
    await entered; // the unwind is now parked inside deactivate()
    await host.setEnabled("p", true); // re-enable DURING the unwind
    releaseDeact(); // let the unwind finish
    await activation;

    // The reconcile after the flight settles must honor the re-enable.
    expect(statusOf(host, "p")).toEqual({ kind: "active" });
    expect(viewOwners(registries)).toEqual(["p"]);
  });

  it("concurrent activations load once and register once", async () => {
    const { registries, host } = hostWithRegistries();
    let release!: (plugin: KeepDeckPlugin) => void;
    const gate = new Promise<KeepDeckPlugin>((r) => {
      release = r;
    });
    const load = vi.fn(() => gate);
    host.install({ manifest: manifest("p"), load }, "builtin");

    const first = host.activate("p");
    const second = host.activate("p");
    release(registrar());
    await Promise.all([first, second]);

    expect(load).toHaveBeenCalledTimes(1);
    expect(viewOwners(registries)).toEqual(["p"]);
    expect(statusOf(host, "p")).toEqual({ kind: "active" });
  });
  it("uninstall tears an active plugin down and forgets it", async () => {
    const { registries, host } = hostWithRegistries();
    const deactivate = vi.fn();
    host.install(
      { manifest: manifest("p"), load: async () => registrar(deactivate) },
      "external",
    );
    await host.activate("p");

    await host.uninstall("p");

    expect(deactivate).toHaveBeenCalledTimes(1);
    expect(allEmpty(registries)).toBe(true);
    expect(statusOf(host, "p")).toBeUndefined();
    // A later install of the same id is a fresh registration, not a dup.
    host.install({ manifest: manifest("p"), load: async () => registrar() }, "external");
    await host.activate("p");
    expect(statusOf(host, "p")).toEqual({ kind: "active" });
  });

  it("a mid-flight uninstall wins over the activation — zero residue", async () => {
    const { registries, host } = hostWithRegistries();
    let release!: (plugin: KeepDeckPlugin) => void;
    const gate = new Promise<KeepDeckPlugin>((r) => {
      release = r;
    });
    host.install({ manifest: manifest("p"), load: () => gate }, "external");

    const activation = host.activate("p");
    await host.uninstall("p");
    release(registrar());
    await activation;

    expect(statusOf(host, "p")).toBeUndefined();
    expect(allEmpty(registries)).toBe(true);
  });

  it("does not reactivate over a pending restart or override a subsequent disable", async () => {
    const { registries, host } = hostWithRegistries();
    let finish!: () => void;
    const pending = new Promise<void>((ready) => { finish = ready; });
    const load = vi.fn(async () => registrar(vi.fn(() => pending)));
    host.install({ manifest: manifest("p"), load }, "builtin");
    await host.activateAll();
    const restarting = host.restart("p");
    await host.restart("p");
    expect(load).toHaveBeenCalledOnce();
    await host.setEnabled("p", false);
    finish();
    await restarting;
    expect(load).toHaveBeenCalledOnce();
    expect(statusOf(host, "p")?.kind).toBe("disabled");
    expect(allEmpty(registries)).toBe(true);
  });

  it("a slow restart leaves the instance from a later disable and re-enable alone", async () => {
    const { deps, registries, host } = hostWithRegistries();
    const outgoing = spyDisposable();
    const current = spyDisposable();
    vi.mocked(deps.events.onDeckChanged).mockReturnValueOnce(outgoing).mockReturnValueOnce(current);
    let finish!: () => void;
    const pending = new Promise<void>((ready) => { finish = ready; });
    const deactivate = vi.fn().mockReturnValueOnce(pending);
    const load = vi.fn(async () => registrar(deactivate));
    host.install({ manifest: manifest("p"), load }, "builtin");
    await host.activate("p");
    const first = host.builtinActivation("p");
    expect(first).toBeDefined();

    const restarting = host.restart("p");
    expect(host.builtinActivation("p")).toBeUndefined();
    await host.setEnabled("p", false);
    await host.setEnabled("p", true);
    const next = host.builtinActivation("p");
    expect(next).toBeDefined();
    expect(next).not.toBe(first);
    finish();
    await restarting;

    expect(host.builtinActivation("p")).toBe(next);
    expect(load).toHaveBeenCalledTimes(2);
    expect(statusOf(host, "p")?.kind).toBe("active");
    expect(viewOwners(registries)).toEqual(["p"]);
    expect(outgoing.dispose).toHaveBeenCalledOnce();
    expect(current.dispose).not.toHaveBeenCalled();
    await host.setEnabled("p", false);
    expect(host.builtinActivation("p")).toBeUndefined();
    expect(deactivate).toHaveBeenCalledTimes(2);
    expect(current.dispose).toHaveBeenCalledOnce();
    expect(allEmpty(registries)).toBe(true);
  });

  it("restart reloads: teardown, then a fresh load and re-registration", async () => {
    const { registries, host } = hostWithRegistries();
    const deactivate = vi.fn();
    const load = vi.fn(async () => registrar(deactivate));
    host.install({ manifest: manifest("p"), load }, "builtin");
    await host.activate("p");

    await host.restart("p");

    expect(deactivate).toHaveBeenCalledTimes(1);
    expect(load).toHaveBeenCalledTimes(2);
    expect(viewOwners(registries)).toEqual(["p"]);
    expect(statusOf(host, "p")).toEqual({ kind: "active" });
  });
});

describe("agent availability gate", () => {
  /** Host + registries + the REAL deps object the host holds (mutating a
   * spread copy would not reach it). */
  const gateHarness = () => {
    const { deps, onEnabledChanged } = fakeDeps();
    const registries = createContributionRegistries();
    const host = new PluginHost(deps, registries);
    return { deps, onEnabledChanged, registries, host };
  };

  /** A cli plugin declaring one agent with a static bin, and a plugin module
   * that registers exactly that agent on activation. */
  const cliSetup = (id: string, bin: string) => ({
    install: {
      manifest: manifest(id, {
        category: "cli",
        capabilities: [{ kind: "exec", commands: [bin] }],
        contributes: { agents: [{ id, label: id, bin, features: [] }] },
      }),
      load: vi.fn(
        async (): Promise<KeepDeckPlugin> => ({
          activate: vi.fn((ctx: PluginContext) => {
            ctx.agents.register({ id, label: id, detect: { bin }, hooks: {} });
          }),
        }),
      ),
    },
  });

  it("refuses activation when the declared agent bin is not installed", async () => {
    const { deps, registries, host } = gateHarness();
    deps.isAgentBinInstalled = vi.fn(() => false);
    const { install } = cliSetup("keepdeck.kimi", "kimi");
    host.install(install, "builtin");

    await host.activateAll();

    expect(statusOf(host, "keepdeck.kimi")).toEqual({
      kind: "unavailable",
      reason: 'agent "kimi" is not installed',
    });
    // The gate runs BEFORE any plugin code: the loader never fired.
    expect(install.load).not.toHaveBeenCalled();
    expect(registries.agents.list()).toEqual([]);
  });

  it("activates when every declared bin is installed; unknown bins stay permissive", async () => {
    const { deps, registries, host } = gateHarness();
    deps.isAgentBinInstalled = vi.fn((bin: string) => bin === "kimi");
    const { install } = cliSetup("keepdeck.kimi", "kimi");
    host.install(install, "builtin");

    await host.activateAll();

    expect(statusOf(host, "keepdeck.kimi")).toEqual({ kind: "active" });
    expect(registries.agents.list()).toHaveLength(1);
  });

  it("gates on a declared bin the plugin has no capability to run", async () => {
    // Two questions with two answers. Whether a name RESOLVES is a PATH
    // lookup and gates activation; whether the host may RUN it (a `--version`
    // probe) is what the `exec` capability governs. Gating on the probeable
    // subset made a plugin whose CLI was absent activate anyway and
    // contribute an agent that could not start.
    const { deps, registries, host } = gateHarness();
    deps.isAgentBinInstalled = vi.fn(() => false);
    host.install(
      {
        manifest: manifest("keepdeck.kimi", {
          category: "cli",
          capabilities: [],
          contributes: { agents: [{ id: "kimi", label: "kimi", bin: "kimi", features: [] }] },
        }),
        load: async () => registrar(),
      },
      "builtin",
    );

    await host.activateAll();

    expect(statusOf(host, "keepdeck.kimi")).toEqual({
      kind: "unavailable",
      reason: 'agent "kimi" is not installed',
    });
    expect(registries.agents.list()).toEqual([]);
  });

  it("re-detects every declared bin, and asks for nothing to be run", async () => {
    // The refresh answers ONE question — is it there — for every bin the
    // manifest declares, including one no `exec` capability covers. Asking a
    // binary its version is a different call made somewhere else, by whoever
    // needs the answer, and this port cannot request it at all.
    const { deps, host } = gateHarness();
    deps.isAgentBinInstalled = vi.fn(() => true);
    const refreshAgentBins = vi.fn(async () => {});
    deps.refreshAgentBins = refreshAgentBins;
    host.install(
      {
        manifest: manifest("keepdeck.kimi", {
          category: "cli",
          capabilities: [{ kind: "exec", commands: ["kimi"] }],
          contributes: {
            agents: [
              { id: "kimi", label: "kimi", bin: "kimi", features: [] },
              { id: "sneaky", label: "sneaky", bin: "curl", features: [] },
            ],
          },
        }),
        load: async () => registrar(),
      },
      "builtin",
    );
    await host.activateAll();

    await host.setEnabled("keepdeck.kimi", false);
    await host.setEnabled("keepdeck.kimi", true);

    expect(refreshAgentBins).toHaveBeenCalledWith(["kimi", "curl"]);
  });

  it("a plugin without declared bins is never gated", async () => {
    const { deps, registries, host } = gateHarness();
    deps.isAgentBinInstalled = vi.fn(() => false);
    host.install({ manifest: manifest("p"), load: async () => registrar() }, "builtin");

    await host.activateAll();

    expect(statusOf(host, "p")).toEqual({ kind: "active" });
    expect(viewOwners(registries)).toEqual(["p"]);
  });

  it("disable → re-enable retries with a fresh detection", async () => {
    const { deps, registries, host } = gateHarness();
    let installed = false;
    deps.isAgentBinInstalled = vi.fn(() => installed);
    const refreshAgentBins = vi.fn(async (bins: string[]) => {
      expect(bins).toEqual(["kimi"]);
      installed = true; // the user installed the CLI between the toggles
    });
    deps.refreshAgentBins = refreshAgentBins;
    const { install } = cliSetup("keepdeck.kimi", "kimi");
    host.install(install, "builtin");
    await host.activateAll();
    expect(statusOf(host, "keepdeck.kimi")?.kind).toBe("unavailable");

    await host.setEnabled("keepdeck.kimi", false);
    expect(statusOf(host, "keepdeck.kimi")?.kind).toBe("disabled");

    await host.setEnabled("keepdeck.kimi", true);

    expect(refreshAgentBins).toHaveBeenCalledOnce();
    expect(statusOf(host, "keepdeck.kimi")).toEqual({ kind: "active" });
    expect(registries.agents.list()).toHaveLength(1);
  });

  it("a still-missing bin on re-enable keeps the plugin unavailable", async () => {
    const { deps, host } = gateHarness();
    deps.isAgentBinInstalled = vi.fn(() => false);
    deps.refreshAgentBins = vi.fn(async () => {});
    const { install } = cliSetup("keepdeck.kimi", "kimi");
    host.install(install, "builtin");
    await host.activateAll();

    await host.setEnabled("keepdeck.kimi", false);
    await host.setEnabled("keepdeck.kimi", true);

    expect(statusOf(host, "keepdeck.kimi")).toEqual({
      kind: "unavailable",
      reason: 'agent "kimi" is not installed',
    });
    expect(install.load).not.toHaveBeenCalled();
  });

  it("a concurrent second enable during detection does not clobber the first activation", async () => {
    const { deps, registries, host } = gateHarness();
    deps.isAgentBinInstalled = vi.fn(() => true);
    const resolvers: Array<() => void> = [];
    deps.refreshAgentBins = vi.fn(
      () => new Promise<void>((resolve) => resolvers.push(resolve)),
    );
    const { install } = cliSetup("keepdeck.kimi", "kimi");
    host.install(install, "builtin");
    await host.activateAll();
    await host.setEnabled("keepdeck.kimi", false);

    install.load.mockClear();

    // Both clicks pass the disabled guard and suspend in the refresh…
    const first = host.setEnabled("keepdeck.kimi", true);
    const second = host.setEnabled("keepdeck.kimi", true);
    expect(deps.refreshAgentBins).toHaveBeenCalledTimes(2);
    // The discriminating timing: the first enable's activation fully COMMITS
    // before the second refresh resolves — exactly when a stale second call
    // would flip active back to registered and re-run load (load×2, duplicate
    // registry entries) without the generation guard.
    resolvers[0]();
    await first;
    resolvers[1]();
    await second;

    expect(install.load).toHaveBeenCalledTimes(1);
    expect(statusOf(host, "keepdeck.kimi")).toEqual({ kind: "active" });
    expect(registries.agents.list()).toHaveLength(1);
  });

  it("a user's disable supersedes an older in-flight enable", async () => {
    const { deps, onEnabledChanged, registries, host } = gateHarness();
    deps.isAgentBinInstalled = vi.fn(() => true);
    const resolvers: Array<() => void> = [];
    deps.refreshAgentBins = vi.fn(
      () => new Promise<void>((resolve) => resolvers.push(resolve)),
    );
    const { install } = cliSetup("keepdeck.kimi", "kimi");
    host.install(install, "builtin");
    await host.activateAll();
    await host.setEnabled("keepdeck.kimi", false);

    // Two enables suspend in detection; the second wins the flip…
    const first = host.setEnabled("keepdeck.kimi", true);
    const second = host.setEnabled("keepdeck.kimi", true);
    resolvers[1]();
    await vi.waitFor(() => expect(install.load).toHaveBeenCalledTimes(2)); // boot + this
    // …the user then DISABLES (their last gesture), and only now does the
    // stale first enable resume. A status re-check cannot tell "nothing
    // happened" from "enable then disable happened" — the generation can.
    await host.setEnabled("keepdeck.kimi", false);
    resolvers[0]();
    await Promise.all([first, second]);

    expect(statusOf(host, "keepdeck.kimi")?.kind).toBe("disabled");
    expect(registries.agents.list()).toEqual([]);
    expect(onEnabledChanged).toHaveBeenLastCalledWith("keepdeck.kimi", false);
  });

  it("an enable racing an uninstall persists nothing for the removed plugin", async () => {
    const { deps, onEnabledChanged, host } = gateHarness();
    deps.isEnabled = vi.fn(() => false); // seed disabled
    deps.isAgentBinInstalled = vi.fn(() => true);
    const resolvers: Array<() => void> = [];
    deps.refreshAgentBins = vi.fn(
      () => new Promise<void>((resolve) => resolvers.push(resolve)),
    );
    const { install } = cliSetup("keepdeck.kimi", "kimi");
    host.install(install, "external");

    const pending = host.setEnabled("keepdeck.kimi", true); // suspends
    await host.uninstall("keepdeck.kimi"); // rescan finds the folder gone
    resolvers[0]();
    await pending;

    expect(onEnabledChanged).not.toHaveBeenCalled();
    expect(statusOf(host, "keepdeck.kimi")).toBeUndefined();
  });

  it("activateAll revives an unavailable plugin once its bin appears (the rescan path)", async () => {
    const { deps, registries, host } = gateHarness();
    let installed = false;
    deps.isAgentBinInstalled = vi.fn(() => installed);
    const { install } = cliSetup("keepdeck.kimi", "kimi");
    host.install(install, "builtin");
    await host.activateAll();
    expect(statusOf(host, "keepdeck.kimi")?.kind).toBe("unavailable");

    installed = true; // the CLI appeared; a rescan re-detects and re-activates
    await host.activateAll();

    expect(statusOf(host, "keepdeck.kimi")).toEqual({ kind: "active" });
    expect(registries.agents.list()).toHaveLength(1);
  });

  it("stays permissive when the host wires no availability dep at all", async () => {
    const { registries, host } = gateHarness(); // no isAgentBinInstalled set
    const { install } = cliSetup("keepdeck.kimi", "kimi");
    host.install(install, "builtin");

    await host.activateAll();

    expect(statusOf(host, "keepdeck.kimi")).toEqual({ kind: "active" });
    expect(registries.agents.list()).toHaveLength(1);
  });

  it("names every missing bin when a plugin declares several agents", async () => {
    const { deps, host } = gateHarness();
    deps.isAgentBinInstalled = vi.fn((bin: string) => bin === "alpha");
    const install = {
      manifest: manifest("keepdeck.multi", {
        category: "cli",
        capabilities: [{ kind: "exec", commands: ["alpha", "beta", "gamma"] }],
        contributes: {
          agents: [
            { id: "a1", label: "a1", bin: "beta", features: [] },
            { id: "a2", label: "a2", bin: "gamma", features: [] },
            { id: "a3", label: "a3", bin: "alpha", features: [] },
          ],
        },
      }),
      load: vi.fn(async () => registrar()),
    };
    host.install(install, "builtin");

    await host.activateAll();

    expect(statusOf(host, "keepdeck.multi")).toEqual({
      kind: "unavailable",
      reason: 'agents "beta", "gamma" are not installed',
    });
    expect(install.load).not.toHaveBeenCalled();
  });
});


/** Host + its registries + deps in one line, for tests that inspect all. */
function hostWithRegistries() {
  const { deps, onEnabledChanged } = fakeDeps();
  const registries = createContributionRegistries();
  const host = new PluginHost(deps, registries);
  return { deps: { ...deps, onEnabledChanged }, registries, host };
}
