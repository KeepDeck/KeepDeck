import type { WorkspaceRef } from "../domain/workspaceInstance";
import { createPluginViews, type ViewRegistration } from "./pluginViews";
import { historyStores } from "./historyStores";
import { invoke } from "@tauri-apps/api/core";
import { execRunOnce } from "../ipc/exec";
import { pluginRpcRequest, pluginRpcStop } from "../ipc/rpc";
import { pluginsSqliteQuery } from "../ipc/history";
import { findWorkspaceByRef, workspaceDirectories } from "../domain/deck";
import {
  pluginsFsWriteAppend,
  pluginsFsWriteCopy,
  pluginsFsWriteCopyDir,
  pluginsFsWriteRemove,
  pluginsFsWriteFile,
  pluginsFsWriteMkdir,
  pluginsFsWriteMove,
} from "../ipc/pluginsFsWrite";
import { pluginWorkspaceDir } from "../ipc/pluginWorkspaces";
import { createPluginWorkspaceDirs } from "./pluginWorkspaceDirs";
import { agentSummary } from "./agentSummary";
import type { AgentFeature } from "../domain/agents";
import { readText as clipboardReadText, writeText as clipboardWriteText } from "../ipc/clipboard";
import {
  declaredAgentBins,
  mergeSectionValues,
  readManifest,
  satisfiesApiFloor,
  type DownloadRequest,
  type DownloadTarget,
  type Disposable,
  type WatchHandle,
  type KeepDeckPlugin,
  type PluginCategory,
  type PluginManifest,
  type WorkspaceRef as PluginWorkspaceRef,
  errorMessage,
  isJsonRecord,
} from "@keepdeck/plugin-api";
import {
  createContributionRegistries,
  PluginHost,
  type PluginInstall,
} from "../plugins";
import { undeclaredStoredKeys } from "./pluginSettingsValues";
import {
  createCapabilityGate,
  createPluginCommandsPort,
  type FsScope,
  type ResolvedPermissions,
  type ServiceBackends,
} from "../plugins/capabilities";
import { pluginHttpGet } from "../ipc/http";
import { forgetPluginPermissions, resolvePluginPermissions } from "../ipc/permissions";
import { createPluginGrants } from "./pluginGrants";
import {
  onProjectFsChange,
  projectFsReadDir,
  projectFsReadFile,
  projectFsReadImage,
  projectFsUnwatch,
  projectFsWatch,
} from "../ipc/projectFs";
import {
  onProjectGitChange,
  projectGitBranches,
  projectGitChangedFiles,
  projectGitDiffFile,
  projectGitFileAt,
  projectGitHistory,
  projectGitStatus,
  projectGitUnwatch,
  projectGitWatch,
} from "../ipc/projectGit";
import type { CommandRegistry } from "../domain/commands";
import { builtinCatalog as shipped, enabledByPolicy } from "../plugins/host/enabledPolicy";
import {
  composePluginNotification,
  createPluginNotifyPort,
} from "../plugins/host/notifyPort";
import { pluginNotificationSource } from "./notificationProducers";
import { notify } from "./notificationCenter";
import { makeExternalPlugin } from "../plugins/external/realmPlugin";
import { capabilityFingerprint } from "../plugins/external/consent";
import { openPath, openPathWith, openUrl } from "../ipc/app";
import { voiceDevices, voiceEngines, voiceCaptureStart } from "../ipc/voice";
import { writePluginValue } from "./pluginValues";
import { log } from "../ipc/log";
import { createAgentBins } from "./plugins/agentBins";
import {
  binOfAgent,
  probeableBinOfAgent,
} from "./plugins/agentVersionGate";
import { allocatePorts } from "../ipc/ports";
import { scanPlugins } from "../ipc/plugins";
import { openSession } from "../ipc/session";
import { createPluginSessions, type PluginSessionsDeps } from "./plugins/pluginSessions";
import { createGitOperations } from "./plugins/gitOperations";
import type { DeckStore } from "./deckStore";
import { pluginTerminalView } from "./plugins/pluginTerminalView";
import { DEFAULT_SETTINGS } from "../domain/settings";
import {
  getSettings,
  initSettings,
  subscribeSettings,
  updateSettings,
} from "./settingsManager";
import { makeGlobalKvStub, makeWorkspaceKv, type DeckAccess } from "./pluginKv";
import { ensurePluginStylesheet } from "./pluginStylesheets";
import {
  clearOverlayVisibility,
  setOverlayVisibility,
} from "./overlayVisibility";
import { clearOverlayCover, setOverlayCover } from "./overlayCover";
import { clearPluginCrashes, pluginCrashes } from "./pluginHealth";
import type { DownloadManager } from "./downloadManager";
import {
  applyBuiltinDownloadMigrations,
  hasBuiltinOnlyDownloadMigrations,
} from "./pluginMigrations";

/**
 * The owner of the plugin system — constructed by the app composition root.
 * It constructs the contribution
 * registries and the `PluginHost`, supplies every port the host needs
 * (storage over the deck, settings values over `settingsManager`, deck
 * events, capability-gated platform services, the namespaced log), and boots
 * the built-in plugins. React reads through the `useContributions` /
 * `useInstalledPlugins` bridges; the deck side is wired late by
 * the app-owned plugin deck bridge because the deck has its own store.
 */

export interface DeckUiAccess {
  reveal(workspace: WorkspaceRef, registration: ViewRegistration): void;
}

/** Build a path-watch fan-out over one backend watcher family. Each call owns
 * its subscription and listener map; `rootsForScope` binds app-runtime state
 * without turning the helper into a service locator. */
export function makeWatchFanout(
  backend: {
    label: string;
    subscribe: (handler: (path: string) => void) => Promise<() => void>;
    start: (path: string, roots: string[], everywhere: boolean) => Promise<void>;
    stop: (path: string) => Promise<void>;
  },
  rootsForScope: (scope: FsScope) => string[] = () => [],
) {
  const watchCbs = new Map<string, Set<() => void>>();
  // Each path's `start` outcome, for as long as the path is watched: every
  // subscriber's `ready` IS this promise, so one that joins while the start
  // is still in flight learns of a refusal the same way the first one does.
  const armed = new Map<string, Promise<void>>();
  let changeListener: Promise<() => void> | null = null;

  // One serialized chain of backend calls per path. `start` is async while
  // `stop` is not, so issuing them unchained lets them land out of order:
  // stop-before-start strands an OS watcher nobody will ever close, and a
  // stop that overtakes a re-watch's start kills a watcher that should be
  // live. Both are reachable from a subscribe-then-immediately-dispose —
  // StrictMode's mount/cleanup/mount, or a fast toggle.
  const chains = new Map<string, Promise<void>>();

  /** Queue one backend call behind whatever is already in flight for `path`.
   * Returns that call's own outcome; the chain logs a failure and moves on,
   * so the call queued behind a refused one still runs. */
  function enqueue(path: string, what: string, op: () => Promise<void>): Promise<void> {
    const outcome = (chains.get(path) ?? Promise.resolve()).then(op);
    const next = outcome
      .catch((e) =>
        log.warn(
          "web:plugins",
          `${backend.label} ${what} ${path} failed: ${errorMessage(e)}`,
        ),
      )
      .finally(() => {
        // Nothing queued behind us: drop the chain so the map holds live
        // work only, instead of a settled promise per path ever watched.
        if (chains.get(path) === next) chains.delete(path);
      });
    chains.set(path, next);
    return outcome;
  }

  return function watchPath(
    path: string,
    scope: FsScope,
    onChange: () => void,
  ): WatchHandle {
    changeListener ??= backend
      .subscribe((changed) => {
        const cbs = watchCbs.get(changed);
        if (!cbs) return;
        for (const cb of [...cbs]) {
          try {
            cb();
          } catch (error) {
            log.warn(
              "web:plugins",
              `${backend.label} subscriber for ${changed} threw: ${errorMessage(error)}`,
            );
          }
        }
      })
      .catch((error) => {
        log.warn(
          "web:plugins",
          `${backend.label} change listener failed: ${errorMessage(error)}`,
        );
        return () => {};
      });

    let set = watchCbs.get(path);
    if (!set) {
      const fresh = new Set<() => void>();
      set = fresh;
      watchCbs.set(path, fresh);
      const start = enqueue(path, "watch", () =>
        backend.start(path, rootsForScope(scope), scope === "everywhere"),
      );
      armed.set(path, start);
      // A refused start leaves nothing that will ever fire. Forget the set,
      // so the next watch of this path asks the backend again instead of
      // silently joining a watcher that never came to be — the subscribers
      // already on it hear the refusal through `ready` and retry that way.
      start.catch(() => {
        if (watchCbs.get(path) !== fresh) return;
        watchCbs.delete(path);
        armed.delete(path);
      });
    }
    set.add(onChange);
    const ready = armed.get(path) ?? Promise.resolve();

    let live = true;
    return {
      ready,
      dispose() {
        if (!live) return;
        live = false;
        const current = watchCbs.get(path);
        if (!current) return;
        current.delete(onChange);
        if (current.size === 0) {
          watchCbs.delete(path);
          armed.delete(path);
          enqueue(path, "unwatch", () => backend.stop(path));
        }
      },
    };
  };
}

/** Where the built-in plugins come from: the app's own — from source in dev,
 * the prebuilt bundles in a build — or the ones a host test runs the page
 * with, which must not be whatever CLIs this machine happens to have. */
type BuiltinCandidate = PluginInstall & {
  /** Source directory from the host catalog. Only a synthetic test plugin
   * with an id outside that catalog can omit it. */
  source?: string;
};
export type BuiltinPlugins = () => Promise<BuiltinCandidate[]>;

export function createPluginManager(
  appDownloads: DownloadManager,
  /** How a plugin's own process is launched — see `createPluginSessions`. */
  launches: Omit<PluginSessionsDeps, "open">,
  /** The command registry the deck's own commands are in: a plugin's are
   * registered beside them, and run from it. */
  commandRegistry: CommandRegistry,
  builtinPlugins?: BuiltinPlugins,
  workspaceRoots?: DeckStore["workspaceRoots"],
) {
  const pluginRegistries = createContributionRegistries();

  // ------------------------------------------------------------- deck access

  /** Late-bound deck accessors (see `DeckAccess`). Until the bridge wires them
   * (first App render), workspace storage answers as an empty deck — plugins
   * only touch storage from interactions, which require a mounted App. */
  let deckAccess: DeckAccess = {
    workspaces: () => [],
    setPluginSlot: () => {},
  };

  const pluginViews = createPluginViews(
    pluginRegistries.views,
    (instance) => deckAccess.workspaces().some((ws) => ws.instance === instance),
    (id, message) => loggerFor(id).error(message),
  );

  function wireDeckAccess(access: DeckAccess): void {
    deckAccess = access;
    pluginViews.removeStale();
  }

  // The indirection keeps KV instances valid across re-wires.
  const liveDeckAccess: DeckAccess = {
    workspaces: () => deckAccess.workspaces(),
    setPluginSlot: (wsId, workspaceInstance, pluginId, value) =>
      deckAccess.setPluginSlot(wsId, workspaceInstance, pluginId, value),
  };

  /** Plugins' private per-workspace directories, handed out against the
   * live deck; they go with their workspace when the lifecycle forgets it. */
  const workspaceDirs = createPluginWorkspaceDirs({
    workspaces: () => liveDeckAccess.workspaces(),
    create: pluginWorkspaceDir,
  });

  /** The deck's UI actions, late-bound like `DeckAccess` but a SEPARATE port:
   * the KV factories consume DeckAccess as a storage port and must not be
   * handed UI powers they never use. */
  let deckUi: DeckUiAccess | null = null;

  function wireDeckUi(ui: DeckUiAccess): () => void {
    deckUi = ui;
    return () => { if (deckUi === ui) deckUi = null; };
  }

  function canReveal(workspace: WorkspaceRef, registration: ViewRegistration): boolean {
    const target = findWorkspaceByRef(deckAccess.workspaces(), workspace);
    return !!target && !target.archived && pluginRegistries.views.list().includes(registration) &&
      !pluginViews.stateFor(registration, target.instance, pluginCrashes()).failed;
  }

  function revealPluginView(workspace: WorkspaceRef, pluginId: string, viewId: string): boolean {
    const registration = pluginRegistries.views.list().find(
      (c) => c.pluginId === pluginId && c.entry.id === viewId,
    );
    if (!deckUi || !registration || !canReveal(workspace, registration)) return false;
    deckUi.reveal({ id: workspace.id, instance: workspace.instance }, registration);
    return true;
  }

  // ------------------------------------------------------------- deck events

  type Listener<E> = (event: E) => void;

  function channel<E>() {
    const listeners = new Set<Listener<E>>();
    return {
      on(cb: Listener<E>): Disposable {
        listeners.add(cb);
        return {
          dispose() {
            listeners.delete(cb);
          },
        };
      },
      emit(event: E): void {
        for (const cb of [...listeners]) cb(event);
      },
    };
  }

  const workspaceClosed = channel<{ workspace: PluginWorkspaceRef }>();
  /** The plugins' own processes. A terminal a plugin keeps goes with the
   * workspace it was started in, whatever the plugin does, once the
   * lifecycle forgets that workspace (`releasePluginTerminals`). */
  const pluginSessions = createPluginSessions({ ...launches, open: openSession }, pluginViews.releaseTerminal);
  const paneSelected = channel<{
    workspace: PluginWorkspaceRef;
    paneId: string | null;
  }>();
  const deckChanged = channel<void>();

  /** Fired by the app-owned deck bridge — not exported to
   * plugins; they subscribe through their context, which tracks disposal. */
  const pluginDeckEvents = {
    emitWorkspaceClosed: (e: { workspace: PluginWorkspaceRef }) => {
      pluginViews.removeStale();
      workspaceClosed.emit(e);
    },
    emitPaneSelected: (e: {
      workspace: PluginWorkspaceRef;
      paneId: string | null;
    }) => paneSelected.emit(e),
    emitDeckChanged: () => deckChanged.emit(),
  };

  /** What the host knows about the agent CLIs on this machine — installed,
   * and which release. See [`createAgentBins`]. */
  const agentBins = createAgentBins();

  // ------------------------------------------------------------------ ports

  function loggerFor(pluginId: string) {
    return {
      info: (m: string) => log.info(`web:plugin:${pluginId}`, m),
      warn: (m: string) => log.warn(`web:plugin:${pluginId}`, m),
      error: (m: string) => log.error(`web:plugin:${pluginId}`, m),
    };
  }

  /** The folders a `workspace`-scoped `fs` call may reach: every open
   * workspace's cwd plus the folders its panes RUN in — the live "workspace
   * folder and its panes' worktrees" the capability's scope names, through
   * the deck's one directory projection, read fresh per call so a
   * just-opened workspace is reachable at once. A team with nobody on it
   * contributes nothing: no pane runs there, so no plugin reaches there.
   * `everywhere` needs none (the Rust side skips containment). */
  function fsRoots(scope: FsScope): string[] {
    if (scope === "everywhere") return [];
    const roots = new Set<string>();
    for (const ws of liveDeckAccess.workspaces()) {
      if (!ws.cwd) continue;
      for (const dir of workspaceDirectories(ws)) roots.add(dir);
    }
    return [...roots];
  }

  const watchProjectDir = makeWatchFanout(
    {
      label: "fs",
      subscribe: onProjectFsChange,
      start: projectFsWatch,
      stop: projectFsUnwatch,
    },
    fsRoots,
  );

  const watchProjectGit = makeWatchFanout(
    {
      label: "git",
      subscribe: onProjectGitChange,
      start: projectGitWatch,
      stop: projectGitUnwatch,
    },
    fsRoots,
  );

  function pluginTarget(
    pluginId: string,
    target: DownloadTarget,
  ): DownloadTarget {
    return { ...target, path: `plugins/${pluginId}/${target.path}` };
  }

  function pluginRequest(
    pluginId: string,
    request: DownloadRequest,
  ): DownloadRequest {
    return { ...request, target: pluginTarget(pluginId, request.target) };
  }

  /** The ungated platform services — what the capability gate decorates. `fs`
   * is scope-aware here (the gate injects the scope it derived from the
   * manifest); this backend turns that scope into concrete roots. */
  const serviceBackend: ServiceBackends = {
    exec: { runOnce: (request) => execRunOnce(request) },
    rpc: {
      request: (pluginId, server, method, params) =>
        pluginRpcRequest(pluginId, server, method, params),
      stop: (pluginId) => pluginRpcStop(pluginId),
    },
    sessions: pluginSessions,
    ports: { allocate: (key) => allocatePorts(key) },
    http: {
      get: (pluginId, request) => pluginHttpGet(pluginId, request),
    },
    downloads: {
      start: (pluginId, request, onTerminal) =>
        appDownloads.start(pluginRequest(pluginId, request), { pluginId }, { onTerminal }),
      cancel: (id) => appDownloads.cancel(id),
      exists: (pluginId, target, integrity) =>
        appDownloads.exists(pluginTarget(pluginId, target), integrity),
      remove: (pluginId, target) =>
        appDownloads.remove(pluginTarget(pluginId, target)),
    },
    speech: {
      engines: () => voiceEngines(),
      devices: () => voiceDevices(),
      startCapture: (pluginId, onLevel, options) =>
        voiceCaptureStart(pluginId, (rms, level) => onLevel?.(rms, level), options),
    },
    clipboard: {
      writeText: (text) => clipboardWriteText(text),
      readText: () => clipboardReadText(),
    },
    opener: {
      openUrl: (url) => openUrl(url),
      openPath: (path) => openPath(path),
      openPathWith: (path, application) => openPathWith(path, application),
    },
    sqlite: { query: pluginsSqliteQuery },
    fsWrite: {
      mkdir: pluginsFsWriteMkdir,
      copyFile: (pluginId, src, dst, options) => pluginsFsWriteCopy(pluginId, src, dst, options?.replace),
      remove: pluginsFsWriteRemove,
      writeFile: pluginsFsWriteFile,
      appendLine: pluginsFsWriteAppend,
      move: pluginsFsWriteMove,
      copyDir: pluginsFsWriteCopyDir,
    },
    fs: {
      readImage: (documentPath, source) =>
        projectFsReadImage(documentPath, source, fsRoots("workspace")),
      readDir: (path, scope) =>
        projectFsReadDir(path, fsRoots(scope), scope === "everywhere"),
      readFile: (path, scope, opts) =>
        projectFsReadFile(
          path,
          fsRoots(scope),
          scope === "everywhere",
          opts?.maxBytes,
          opts?.offset,
          opts?.inflate,
        ),
      watch: (path, scope, onChange) => watchProjectDir(path, scope, onChange),
    },
    git: {
      status: (repo, scope) =>
        projectGitStatus(repo, fsRoots(scope), scope === "everywhere"),
      diffFile: (repo, file, scope, opts) =>
        projectGitDiffFile(repo, fsRoots(scope), scope === "everywhere", {
          file,
          staged: opts?.staged ?? false,
          from: opts?.from,
          to: opts?.to,
          origPath: opts?.origPath,
        }),
      fileAt: (repo, file, rev, scope) =>
        projectGitFileAt(repo, fsRoots(scope), scope === "everywhere", file, rev),
      history: (repo, scope, opts) =>
        projectGitHistory(
          repo,
          fsRoots(scope),
          scope === "everywhere",
          opts?.base,
          opts?.limit,
          opts?.rev,
        ),
      branches: (repo, scope) =>
        projectGitBranches(repo, fsRoots(scope), scope === "everywhere"),
      changedFiles: (repo, from, to, scope) =>
        projectGitChangedFiles(
          repo,
          fsRoots(scope),
          scope === "everywhere",
          from,
          to,
        ),
      watch: (repo, scope, onChange) => watchProjectGit(repo, scope, onChange),
    },
  };

  const pluginHost = new PluginHost(
    {
      storage: (pluginId) => ({
        workspace: (workspace) =>
          makeWorkspaceKv(liveDeckAccess, pluginId, workspace),
        global: makeGlobalKvStub((m) => loggerFor(pluginId).warn(m)),
      }),
      settings: (pluginId) => ({
        read: async () => readPluginValues(pluginId),
        write: async (key, value) => writePluginValue(pluginId, key, value),
        onChange: (cb) => {
          // Fire only when this plugin's effective values actually changed —
          // the settings store notifies on every app-settings write.
          let last = JSON.stringify(readPluginValues(pluginId));
          const unsubscribe = subscribeSettings(() => {
            const next = readPluginValues(pluginId);
            const fingerprint = JSON.stringify(next);
            if (fingerprint === last) return;
            last = fingerprint;
            cb(next);
          });
          return { dispose: unsubscribe };
        },
      }),
      events: {
        onWorkspaceClosed: (cb) => workspaceClosed.on(cb),
        onPaneSelected: (cb) => paneSelected.on(cb),
        onDeckChanged: (cb) => deckChanged.on(cb),
      },
      processes: { stop: (pluginId) => serviceBackend.rpc.stop(pluginId) },
      gitOperations: workspaceRoots && createGitOperations(workspaceRoots),
      services: (manifest, source) =>
        createCapabilityGate(manifest, serviceBackend, {
          // Both tiers enforce the manifest. Built-ins additionally log a
          // diagnostic because a violation there is our own packaging bug.
          builtin: source === "builtin",
          diagnostics: source === "external" ? "silent" : "log",
          log: loggerFor(manifest.id),
          permissions: permissionsOf(manifest.id),
        }),
      workspaces: (pluginId) => workspaceDirs.forPlugin(pluginId),
      commands: (manifest) =>
        createPluginCommandsPort(
          manifest,
          commandRegistry,
          loggerFor(manifest.id),
        ),
      resources: (manifest, source) => {
        const generation = externalPlugins.get(manifest.id)?.generation;
        return {
          async path(relative: string) {
            // Plain /-separated segments only — a resource name, not a path
            // expression. (The dev candidate's own ../ prefix is OURS, below.)
            const segments = relative.split("/");
            if (
              segments.some((seg) => seg === "" || seg === "." || seg === "..") ||
              relative.startsWith("/")
            ) {
              loggerFor(manifest.id).warn(
                `resources.path: rejected "${relative}"`,
              );
              return null;
            }
            if (source === "external") {
              if (!generation) return null;
              return invoke<string | null>("plugin_external_resource_path", {
                id: manifest.id,
                generation,
                relative,
              }).catch(() => null);
            }
            // Built-in: the built plugin dirs ship as real files under the
            // app's Resource dir — in a bundle AND in dev (tauri copies the
            // configured resources next to the debug binary at dev start, so
            // this path resolves identically in both modes; a dev copy is a
            // snapshot of dist/, refreshed by `pnpm build`).
            return invoke<string | null>("plugin_resource_path", {
              path: `plugins/${manifest.id}/resources/${relative}`,
            }).catch(() => null);
          },
        };
      },
      terminalView: (pluginId) => pluginTerminalView(pluginId, pluginSessions.terminalOf),
      ui: {
        setOverlayVisible: (pluginId, entryId, visible) =>
          setOverlayVisibility(`${pluginId}:${entryId}`, visible),
        setOverlayCovers: (pluginId, entryId, covers) =>
          setOverlayCover(pluginId, entryId, covers),
      },
      notifications: (manifest, source) =>
        createPluginNotifyPort(manifest, {
          mode: source === "external" ? "enforce" : "warn",
          log: loggerFor(manifest.id),
          muted: () =>
            (
              getSettings()?.notifications ?? DEFAULT_SETTINGS.notifications
            ).mutedPlugins.includes(manifest.id),
          deliver: (delivery) => {
            const composed = composePluginNotification(manifest.name, delivery);
            notify({
              ...composed,
              source: pluginNotificationSource(
                composed.source.pluginId,
                delivery.workspace,
                composed.source.viewId,
              ),
            });
          },
        }),
      log: loggerFor,
      hostFacts: {
        // The whitelisted read-only host facts (see PluginHostFacts): grown a
        // field at a time when a real plugin needs one.
        settings: async () => ({
          terminalScrollback:
            getSettings()?.scrollback ?? DEFAULT_SETTINGS.scrollback,
        }),
      },
      isEnabled: (pluginId) => {
        const stored = getSettings()?.plugins.enabled[pluginId];
        const external = externalPlugins.get(pluginId);
        if (external) {
          // Externals are opt-in AND need CURRENT consent: an update that
          // escalated capabilities no longer matches the recorded fingerprint,
          // so it drops back to off until the user consents again.
          if (stored !== true) return false;
          const consented = getSettings()?.plugins.consented[pluginId];
          const receipt = consentReceipt(external.manifest);
          return receipt !== null && consented === receipt;
        }
        // Optional built-ins resolve through the default policy: cli agents ON unless
        // explicitly turned off, deck plugins opt-in (user decisions,
        // 2026-07-06 opt-in / 2026-07-11 cli override).
        return enabledByPolicy(
          stored,
          "builtin",
          builtinCategories.get(pluginId) ?? "deck",
        );
      },
      onEnabledChanged: (pluginId, enabled) => {
        // Either flip is a fresh start for the plugin's surfaces — stale crash
        // reports must not paint a just-re-enabled plugin as broken, and stale
        // visibility must not bring its overlays back over the window.
        clearPluginCrashes(pluginId);
        clearOverlayVisibility(pluginId);
        clearOverlayCover(pluginId);
        const plugins = getSettings()?.plugins ?? DEFAULT_SETTINGS.plugins;
        const external = externalPlugins.get(pluginId);
        updateSettings({
          plugins: {
            ...plugins,
            enabled: { ...plugins.enabled, [pluginId]: enabled },
            consented: consentedAfter(plugins.consented, pluginId, enabled ? external?.manifest : undefined),
          },
        });
      },
      // The activation gate's availability read — sync from the cache
      // `detectAndCacheBins` keeps warm; unknown bins stay permissive (this
      // is a UX gate, never a lockout boundary).
      isAgentBinInstalled: agentBins.installed,
      refreshAgentBins: agentBins.detect,
      // A failed plugin otherwise surfaces only as a log line and a hint in
      // Settings → Plugins — invisible unless the user goes looking. Plugin
      // source, deliberately: notification navigation maps it to the
      // plugin's OWN settings page, where the failure reason renders — an
      // `app` source is a hard-wired alias for the Updates section and
      // would land the click on the wrong page. This call does not go
      // through the plugin's notify port, so the plugin's mute setting
      // doesn't silence its own failure report. Tagged so a Rescan retry
      // replaces the banner instead of stacking it.
      onPluginFailed: (manifest, reason) =>
        notify({
          title: `Plugin "${manifest.name}" failed to load`,
          body: reason,
          severity: "error",
          source: { type: "plugin", pluginId: manifest.id },
          tag: `plugin-failed:${manifest.id}`,
        }),
    },
    pluginRegistries,
  );

  /** Every agent bin declared by the currently installed plugins, deduped. */
  function binsOfInstalled(): string[] {
    return [
      ...new Set(
        pluginHost
          .getInstalled()
          .flatMap((plugin) => declaredAgentBins(plugin.manifest)),
      ),
    ];
  }

  /** One detection pass over everything installed. Presence only: nothing
   * here starts a program, so it costs milliseconds and the boot gate that
   * waits on it (`agents.ready()`, which releases pane spawning) is not
   * holding the deck behind a row of `--version` calls. */
  async function detectInstalledBins(): Promise<void> {
    await agentBins.detect(binsOfInstalled());
  }

  /**
   * Learn what this agent's CLI answers to `--version`, if we may ask and
   * have not already.
   *
   * Deliberately not awaited by its caller: nothing needs the answer until a
   * teammate message is rendered for that pane, which is seconds away at the
   * very least. Until then `versionOf` reads null, which every consumer
   * already takes as "assume the current schema".
   *
   * Whether we MAY ask is [`probeableBinOfAgent`] — a pure rule with a test,
   * because it is the one thing standing between a manifest field and a
   * process being started.
   */
  async function ensureAgentVersion(agentId: string): Promise<void> {
    const bin = probeableBin(agentId);
    if (bin) await agentBins.ensureVersion(bin);
  }

  /** The bin of this agent the host may run to ask its version, or null. */
  /** What an agent's plugin declares it does (its manifest `features`) — []
   * when no installed plugin provides it. Read per call: a plugin can be
   * installed, updated or removed while the deck is up. */
  function agentFeatures(agentId: string): readonly AgentFeature[] {
    const contribution = pluginRegistries.agents.list().find(({ entry }) => entry.id === agentId);
    return contribution
      ? agentSummary(pluginHost.getInstalled(), contribution.pluginId, contribution.entry).features
      : [];
  }

  function probeableBin(agentId: string): string | null {
    return probeableBinOfAgent(
      pluginRegistries.agents.list(),
      pluginHost.getInstalled(),
      agentId,
    );
  }

  /**
   * What THIS AGENT's binary answers to `--version`, or null when nothing
   * legible came back. Read by mail rendering, where the CLI's hook-output
   * schema differs by release, and by launch plans (`agentCliVersion`).
   *
   * Keyed by agent id, not by bin: the walk from an agent to its declared
   * bin is a fact about the registry, and a caller doing it itself would be
   * a second place that knows where `detect.bin` lives.
   */
  function agentBinVersion(agentId: string): string | null {
    const bin = binOfAgent(pluginRegistries.agents.list(), agentId);
    return bin ? agentBins.version(bin) : null;
  }

  /** Built-in plugins' categories, recorded at install — `isEnabled(id)` is a
   * narrow port and needs the category to resolve the default policy. */
  let stores = historyStores([]);
  const builtinCategories = new Map<string, PluginCategory>();
  const reserved = new Set(shipped.keys());

  // ----------------------------------------------------- external discovery

  /** The currently-installed EXTERNAL plugins, keyed by id: the manifest (the
   * host contract exposes only `isEnabled(id)`/`onEnabledChanged(id)`, so this
   * is how those closures recover the manifest for the consent fingerprint) and
   * whether it came from an unpacked DEV folder rather than a `.kdplugin`. Kept
   * in lockstep with what's installed as external. */
  const externalPlugins = new Map<
    string,
    { manifest: PluginManifest; dev: boolean; generation: string }
  >();

  /** External-plugin facts the settings UI needs: whether an id is external
   * (its capabilities need consent) and whether it's a dev-folder install (a
   * badge). `undefined` for a built-in. */
  function externalPluginInfo(
    pluginId: string,
  ): { dev: boolean; generation: string; permissions: ResolvedPermissions } | undefined {
    const entry = externalPlugins.get(pluginId);
    return entry ? { dev: entry.dev, generation: entry.generation, permissions: permissionsOf(pluginId) } : undefined;
  }

  const grants = createPluginGrants({
    resolve: resolvePluginPermissions,
    forget: forgetPluginPermissions,
    logger: loggerFor,
  });
  const permissionsOf = grants.permissionsOf;

  /** Enabling an external plugin records consent for what it asks NOW —
   * that receipt is what a later update is checked against. Disabling, or
   * a declaration that did not resolve, leaves the old receipt untouched. */
  function consentedAfter(
    consented: Readonly<Record<string, string>>,
    pluginId: string,
    enabling: PluginManifest | undefined,
  ): Readonly<Record<string, string>> {
    const receipt = enabling ? consentReceipt(enabling) : null;
    return receipt === null ? consented : { ...consented, [pluginId]: receipt };
  }

  /** The consent receipt for an external plugin, or null when its
   * declaration did not resolve — nothing can be consented to then. */
  function consentReceipt(manifest: PluginManifest): string | null {
    const resolved = grants.resolved(manifest.id);
    return resolved ? capabilityFingerprint(manifest, resolved) : null;
  }

  function pluginSection(pluginId: string) {
    return pluginRegistries.settingsSections.list().find((c) => c.pluginId === pluginId)?.entry;
  }

  function readPluginValues(pluginId: string): Record<string, unknown> {
    return mergeSectionValues(pluginSection(pluginId), getSettings()?.plugins.values[pluginId]);
  }

  /** Plugins whose declaration has already been checked — once per id per run.
   * The check belongs at DECLARATION, not on the read path: `readPluginValues`
   * also computes the change fingerprint, so warning there would repeat on
   * every settings write. */
  const driftChecked = new Set<string>();

  /** Name, once, any stored value a plugin's own section declares no field for
   * — the host can never hand those back, so they are silently dead. */
  function reportSettingsDrift(): void {
    for (const { pluginId, entry } of pluginRegistries.settingsSections.list()) {
      if (driftChecked.has(pluginId)) continue;
      driftChecked.add(pluginId);
      const stray = undeclaredStoredKeys(
        entry,
        getSettings()?.plugins.values[pluginId],
      );
      if (stray.length > 0) {
        loggerFor(pluginId).warn(
          `stored settings this section declares no field for: ${stray.join(", ")}` +
            " — the plugin is never handed them; declare a field or drop the value",
        );
      }
    }
  }
  pluginRegistries.settingsSections.subscribe(reportSettingsDrift);

  // -------------------------------------------------------------- bootstrap

  let boot: Promise<void> | null = null;

  /**
   * Discover and start the built-in plugins, once (idempotent, like
   * `initSettings`). Discovery differs by mode on purpose (see the loader
   * spike): in production the import map resolves a bundle's bare specifiers,
   * so plugins load as prebuilt ESM from `dist/plugins/`; in dev WebKit
   * rejects the late import map, so plugins load from SOURCE through Vite,
   * which resolves the same specifiers itself.
   */
  function bootstrapPlugins(): Promise<void> {
    boot ??= (async () => {
      // Discovery is pure IO and needs nothing from settings, so it runs
      // ALONGSIDE the settings load rather than behind it — gating the whole
      // bootstrap on that read would add its latency to every launch.
      const discovery = builtinPlugins
        ? builtinPlugins()
        : import.meta.env.DEV
          ? Promise.resolve(discoverDevPlugins())
          : discoverBuiltPlugins();
      // But nothing may be INSTALLED or activated until settings are in hand:
      // which plugins are enabled lives there, and so do the values a plugin
      // reads the moment it activates. Gating this at the CALL sites left it to
      // whichever one ran first — and one of them (the agent catalog's) doesn't
      // gate at all, so a plugin the user turned off could activate on the
      // default policy before the file was read.
      await initSettings();
      const builtins = selectBuiltins(await discovery);
      const compatible = builtins.filter(({ manifest }) => satisfiesApiFloor(manifest.minApiVersion));
      // Resolve identity before activation. A missing binary does not
      // revoke its old history or make the remaining client a new store.
      stores = historyStores(compatible.flatMap(({ manifest }) => manifest.contributes.agents ?? []));
      for (const install of builtins) {
        builtinCategories.set(install.manifest.id, install.manifest.category);
        if (!satisfiesApiFloor(install.manifest.minApiVersion)) {
          pluginHost.install(install, "builtin");
          continue;
        }
        await applyBuiltinDownloadMigrations(
          install.manifest,
          loggerFor(install.manifest.id),
        );
        pluginHost.install(await grants.prepare(install, "builtin"), "builtin");
      }
      await syncExternalPlugins();
      // One detection pass over every declared agent bin BEFORE the
      // activation gate reads it — a plugin whose CLI is missing must land in
      // `unavailable` on boot, not activate into a broken setup.
      await detectInstalledBins();
      await pluginHost.activateAll();
      // The one boot line that says the system came up — failures are logged
      // per plugin by the host, so silence here would hide a healthy boot.
      const states = pluginHost
        .getInstalled()
        .map((p) => `${p.manifest.id}=${p.status.kind}`);
      log.info(
        "web:plugins",
        `bootstrap: ${states.join(", ") || "no plugins"}`,
      );
    })().catch((e) => {
      log.error("web:plugins", `bootstrap failed: ${errorMessage(e)}`);
    });
    return boot;
  }

  // Boot, rescan and restart share one source selection. A late scan cannot
  // publish an obsolete grant after the next generation has been installed.
  let pendingScan = Promise.resolve();
  function rescanPlugins(restart?: string): Promise<void> {
    const run = pendingScan.then(async () => {
      await bootstrapPlugins();
      if (!await syncExternalPlugins(restart)) return;
      if (restart !== undefined) {
        const selected = externalPlugins.get(restart);
        if (!selected) return;
        if (satisfiesApiFloor(selected.manifest.minApiVersion)) {
          await agentBins.detect(declaredAgentBins(selected.manifest));
        }
        await pluginHost.activate(restart);
        return;
      }
      await detectInstalledBins();
      await pluginHost.activateAll();
    });
    pendingScan = run.catch(() => {});
    return run;
  }

  async function restartPlugin(pluginId: string): Promise<void> {
    if (externalPlugins.has(pluginId)) return rescanPlugins(pluginId);
    clearPluginCrashes(pluginId);
    clearOverlayVisibility(pluginId);
    await pluginHost.restart(pluginId);
  }

  async function syncExternalPlugins(restart?: string): Promise<boolean> {
    let records: Awaited<ReturnType<typeof scanPlugins>>;
    try {
      records = await scanPlugins([...reserved], restart);
    } catch (e) {
      log.warn("web:plugins", `plugin scan failed: ${errorMessage(e)}`);
      return false;
    }

    // Same-priority conflicts were removed by the native scan.
    const scanned = new Map<
      string,
      { manifest: PluginManifest; dev: boolean; generation: string }
    >();
    for (const record of records) {
      const manifest = validate(record.dirName, safeJson(record.manifestJson));
      if (!manifest || reserved.has(manifest.id) || !record.generation) continue;
      if (restart !== undefined && manifest.id !== restart) continue;
      if (satisfiesApiFloor(manifest.minApiVersion) && hasBuiltinOnlyDownloadMigrations(manifest)) {
        loggerFor(manifest.id).error(
          "legacyDownloads migrations are reserved for bundled plugins",
        );
        continue;
      }
      scanned.set(manifest.id, {
        manifest,
        dev: record.source === "dev",
        generation: record.generation,
      });
    }

    for (const id of [...externalPlugins.keys()]) {
      if ((restart !== undefined && id !== restart) || scanned.has(id)) continue;
      await pluginHost.uninstall(id);
      externalPlugins.delete(id);
      await grants.drop(id);
      clearRuntime(id);
    }

    for (const [id, next] of scanned) {
      const current = externalPlugins.get(id);
      if (restart !== id && current?.generation === next.generation) continue;
      await pluginHost.replaceExternal(id, async () => {
        if (current) {
          clearRuntime(id);
          if (grants.resolved(id)) await grants.drop(id);
        }
        externalPlugins.set(id, next);
        const install = {
          manifest: next.manifest,
          load: async () => makeExternalPlugin(next.manifest, next.generation),
        };
        return satisfiesApiFloor(next.manifest.minApiVersion)
          ? grants.prepare(install, "external")
          : install;
      });
    }
    return true;
  }

  function clearRuntime(id: string) {
    clearPluginCrashes(id);
    clearOverlayVisibility(id);
    clearOverlayCover(id);
  }

  function safeJson(text: string): unknown {
    try {
      return JSON.parse(text);
    } catch {
      return null;
    }
  }

  /** Check identity before history, download migrations or permissions see
   * any declarations. The test harness also reserves its synthetic ids. */
  function selectBuiltins(candidates: BuiltinCandidate[]): PluginInstall[] {
    const accepted = new Map<string, PluginInstall | null>();
    for (const candidate of candidates) {
      const { id } = candidate.manifest;
      const expected = shipped.get(id);
      const fixture = builtinPlugins && !expected && candidate.source === undefined;
      if (!fixture && (!expected || expected.source !== candidate.source)) {
        log.error("web:plugins", `Unexpected built-in plugin ${id} from ${candidate.source}`);
        continue;
      }
      if (accepted.has(id)) {
        accepted.set(id, null);
        log.error("web:plugins", `Duplicate built-in plugin ${id}`);
        continue;
      }
      accepted.set(id, candidate);
      reserved.add(id);
    }
    for (const { id, required } of shipped.values()) {
      if (required && !accepted.get(id)) log.error("web:plugins", `Missing required built-in plugin ${id}`);
    }
    return [...accepted.values()].filter((install) => install !== null);
  }

  /** Dev: every `plugins/<dir>/manifest.json` in the workspace, entries loaded
   * from source through Vite. Both globs are dev-only dead code in the built
   * bundle (`bootstrapPlugins` never reaches them there). */
  function discoverDevPlugins(): BuiltinCandidate[] {
    const manifests = import.meta.glob("/plugins/*/manifest.json", {
      eager: true,
      import: "default",
    });
    const entries = import.meta.glob("/plugins/*/src/index.{ts,tsx}");
    const installs: BuiltinCandidate[] = [];
    for (const [path, raw] of Object.entries(manifests)) {
      const manifest = validate(path, raw);
      if (!manifest) continue;
      const dir = path.slice(0, -"/manifest.json".length);
      const entryKey = Object.keys(entries).find((key) =>
        key.startsWith(`${dir}/src/index.`),
      );
      if (!entryKey) {
        log.error("web:plugins", `${dir}: no src/index.ts(x) entry — skipped`);
        continue;
      }
      installs.push({
        source: dir.slice("/plugins/".length),
        manifest,
        load: () => entries[entryKey]().then(defaultExport),
      });
    }
    return installs;
  }

  /** Production: `dist/plugins/index.json` (written by scripts/build-plugins)
   * names each prebuilt bundle; manifests are fetched, bundles dynamically
   * imported — computed URLs, same origin, resolved via the import map. An
   * entry flagged `css: true` carries the second half of its bundle, the
   * emitted `index.css` — linked alongside the module import (awaited, so the
   * tab never renders before its styles) the first time the plugin loads. */
  async function discoverBuiltPlugins(): Promise<BuiltinCandidate[]> {
    let index: unknown;
    try {
      index = await (await fetch("/plugins/index.json")).json();
    } catch {
      log.warn("web:plugins", "No built-in plugins index");
      return [];
    }
    const listed = isJsonRecord(index) ? index.plugins : undefined;
    if (!Array.isArray(listed)) {
      log.error("web:plugins", "Malformed plugins index");
      return [];
    }
    const entries: unknown[] = listed;
    const installs: BuiltinCandidate[] = [];
    for (const entry of entries) {
      if (!isJsonRecord(entry) || typeof entry.id !== "string" || entry.dir !== `plugins/${entry.id}`) {
        log.error("web:plugins", "Unexpected built-in plugin index entry");
        continue;
      }
      const expected = shipped.get(entry.id);
      if (!expected) {
        log.error("web:plugins", `Unknown built-in plugin ${entry.id}`);
        continue;
      }
      const { dir, css } = entry;
      try {
        const raw: unknown = await (await fetch(`/${dir}/manifest.json`)).json();
        const manifest = validate(dir, raw);
        if (!manifest) continue;
        installs.push({
          source: expected.source,
          manifest,
          load: async () => {
            const bundle: Promise<unknown> = import(/* @vite-ignore */ `/${dir}/index.js`);
            const [module] = await Promise.all([
              bundle,
              css
                ? ensurePluginStylesheet(
                    manifest.id,
                    `/${dir}/index.css`,
                    loggerFor(manifest.id).warn,
                  )
                : null,
            ]);
            return defaultExport(module);
          },
        });
      } catch (e) {
        log.error("web:plugins", `${dir}: unreadable — ${errorMessage(e)}`);
      }
    }
    return installs;
  }

  function validate(source: string, raw: unknown): PluginManifest | null {
    // An older schema may contain fields this reader no longer knows.
    // Read its identity for diagnostics without trusting any declarations.
    const result = readManifest(isJsonRecord(raw) && !satisfiesApiFloor(raw.minApiVersion)
      ? { id: raw.id, name: raw.name, version: raw.version, minApiVersion: raw.minApiVersion,
          category: raw.category, capabilities: [], contributes: {} }
      : raw);
    if (result.ok) return result.manifest;
    log.error(
      "web:plugins",
      `${source}: invalid manifest — ${result.errors.join("; ")}`,
    );
    return null;
  }

  function defaultExport(module: unknown): KeepDeckPlugin {
    const plugin = isJsonRecord(module) ? module.default : undefined;
    if (!isKeepDeckPlugin(plugin)) {
      throw new Error("plugin bundle has no default export with activate()");
    }
    return plugin;
  }

  /** A plugin as a bundle's default export must be: an object that can be
   * activated. The rest of its shape is the plugin's own to keep. */
  function isKeepDeckPlugin(value: unknown): value is KeepDeckPlugin {
    return isJsonRecord(value) && typeof value.activate === "function";
  }

  return {
    pluginRegistries,
    pluginViews,
    historyStores: () => stores,
    wireDeckAccess,
    wireDeckUi,
    revealPluginView,
    canReveal,
    pluginDeckEvents,
    /** Let go of every terminal a plugin kept in a workspace the lifecycle
     * forgot — the plugins' owner of the machine's commands carries it. */
    releasePluginTerminals: pluginSessions.releaseWorkspace,
    /** Whose terminal a session is, for naming it — the plugin and the
     * workspace it was started in. */
    pluginTerminalOwner: pluginSessions.ownerOf,
    pluginHost,
    externalPluginInfo,
    bootstrapPlugins,
    rescanPlugins,
    restartPlugin,
    agentBinVersion,
    agentFeatures,
    ensureAgentVersion,
    /**
     * What this agent's CLI answers to `--version` RIGHT NOW — asked anew for
     * every launch plan, which may pick its flags by release, so a CLI
     * swapped while the app runs is launched as what it now is. Null when the
     * binary may not be run or did not answer legibly.
     *
     * Awaited, unlike the mail path's `learnVersion`: a plan's argv cannot be
     * corrected after the process starts. Panes starting together share one
     * ask, and its answer is what mail rendering reads afterwards too.
     */
    agentCliVersion: async (agentId: string): Promise<string | null> => {
      const bin = probeableBin(agentId);
      if (bin) await agentBins.refreshVersion(bin).catch(() => {});
      return agentBinVersion(agentId);
    },
  };
}

export type PluginManager = ReturnType<typeof createPluginManager>;
