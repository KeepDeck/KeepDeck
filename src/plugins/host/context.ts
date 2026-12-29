import type {
  Disposable,
  WatchHandle,
  PluginContext,
  PluginManifest,
} from "@keepdeck/plugin-api";
import { declaredKeys, errorMessage, isAgentPresentation } from "@keepdeck/plugin-api";
import { execCovers } from "../capabilities/execCovers";
import type { ContributionRegistries } from "../registries/contributions";
import type { PluginSource } from "../model/installed";
import type { PluginHostDeps } from "./deps";
import { actionTitle } from "./actionTitle";
import { validateAgentFeatureImplementations } from "./agentFeatures";


/**
 * Build the `PluginContext` handed to one plugin's `activate`, wired for
 * cleanup by construction.
 *
 * Every `register*` and `on*` the plugin calls returns a `Disposable` that the
 * context TRACKS. Two paths retire a tracked disposable, and they must never
 * collide:
 *
 * - The plugin disposes one early (it kept the handle) → that disposable is
 *   run once and dropped from the set, so `disposeAll` won't touch it again.
 * - The host deactivates (or an activation throws mid-registration) →
 *   `disposeAll` runs whatever remains, exactly once each.
 *
 * `disposeAll` tolerates a disposer that throws: a plugin's teardown is
 * third-party code, and one bad brace must not leak the rest. The failure is
 * logged against the plugin and the sweep continues.
 *
 * The context depends on the narrow ports (`PluginHostDeps`) and the
 * registries, never on the host — so it is exercised in isolation.
 */
export function buildPluginContext(
  manifest: PluginManifest,
  source: PluginSource,
  registries: ContributionRegistries,
  deps: PluginHostDeps,
  active?: () => boolean,
): { ctx: PluginContext; revokeContext(): void; disposeAll(): void } {
  const pluginId = manifest.id;
  const log = deps.log(pluginId);
  const settingsPort = deps.settings(pluginId);

  // The live cleanup set: one entry per outstanding registration, keyed by an
  // identity-stable runner so early disposal and `disposeAll` share one source
  // of truth and can never double-run a disposer.
  const disposers = new Set<() => void>();

  function track(inner: Disposable): Disposable {
    const run = () => inner.dispose();
    disposers.add(run);
    return {
      dispose() {
        // `delete` returns false once already retired → idempotent, and it is
        // what stops `disposeAll` from running an early-disposed brace again.
        if (disposers.delete(run)) run();
      },
    };
  }

  function disposeSafely(run: () => void): void {
    try {
      run();
    } catch (error) {
      log.error(`teardown failed: ${errorMessage(error)}`);
    }
  }

  /** A refused watch no longer needs a slot in the plugin's teardown set.
   * Keep the original ready promise so the caller still sees the refusal. */
  function trackWatch(handle: WatchHandle): WatchHandle {
    const tracked = track(handle);
    void handle.ready.catch(() => disposeSafely(tracked.dispose));
    return { ready: handle.ready, dispose: () => tracked.dispose() };
  }

  // The plugin's host-kept processes go with it. Registered once, here,
  // rather than per call: a child outlives the call that started it.
  if (manifest.capabilities.some((capability) => capability.kind === "exec" && capability.servers)) {
    disposers.add(() => {
      deps.processes.stop(pluginId).catch((error: unknown) => {
        log.error(`stopping its processes failed: ${errorMessage(error)}`);
      });
    });
  }

  // Revoke authority and stop accepting views before async deactivate.
  // An old context can finish after a replacement has claimed the same id.
  const previews = new Set<AbortController>();
  let revoked = false;
  function revokeContext(): void {
    if (revoked) return;
    revoked = true;
    for (const controller of previews) controller.abort();
    previews.clear();
    git?.revoke();
    registries.views.removeAllFor(pluginId);
  }

  function disposeAll(): void {
    revokeContext();
    for (const run of [...disposers]) {
      disposers.delete(run);
      disposeSafely(run);
    }
  }

  /** What of the host's terminals this plugin's tier gets: a built-in is
   * drawn in the host's own tree, so it may keep a terminal the host draws
   * (`sessions.spawnTerminal`) and show it (`ui.TerminalView`); an external
   * plugin gets neither, and its processes' bytes stay its own. The view is
   * made once per activation: one made per render would remount its hole. */
  const builtin = source === "builtin";
  const git = builtin && pluginId === "keepdeck.git" && active ? deps.gitOperations?.(active) : undefined;
  const terminalView = builtin ? deps.terminalView(pluginId) : null;

  function ofTier({ gitOperations: _private, ...services }: PluginContext["services"]): PluginContext["services"] {
    if (builtin) return git ? { ...services, gitOperations: git.service } : services;
    const { sessions } = services;
    return { ...services, sessions: { spawn: (opts, onEvent) => sessions.spawn(opts, onEvent) } };
  }

  async function whileActive<T>(signal: AbortSignal | undefined, read: (active: AbortSignal) => Promise<T>): Promise<T> {
    if (revoked || signal?.aborted) throw "cancelled";
    const controller = new AbortController();
    const cancel = () => controller.abort();
    previews.add(controller);
    signal?.addEventListener("abort", cancel, { once: true });
    try {
      const result = await read(controller.signal);
      if (controller.signal.aborted) throw "cancelled";
      return result;
    } finally {
      previews.delete(controller);
      signal?.removeEventListener("abort", cancel);
    }
  }

  // Abort work on either viewer cancellation or context revocation.
  // Watch handles share the normal disposable lifetime.
  function withTrackedResources(services: PluginContext["services"]): PluginContext["services"] {
    const capture = services.fs.previewScope;
    const previewScope: typeof capture = capture && ((path, source) => {
      const scope = !revoked && capture(path, source);
      if (!scope) return null;
      return {
        current: () => !revoked && scope.current(),
        subscribe(listener) {
          if (revoked) return () => {};
          return track({ dispose: scope.subscribe(listener) }).dispose;
        },
      };
    });
    const open = services.fs.preview;
    const preview: typeof open = open && (async (path, signal) => {
      const doc = await whileActive(signal, (active) => open(path, active));
      return {
        file: doc.file,
        kind: doc.kind,
        render: (mode, next) => whileActive(next, (active) => doc.render(mode, active)),
      };
    });
    return {
      ...services,
      fs: {
        ...services.fs,
        ...(preview && { preview }),
        ...(previewScope && { previewScope }),
        watch: (path, onChange) => trackWatch(services.fs.watch(path, onChange)),
      },
      git: {
        ...services.git,
        watch: (repo, onChange) => trackWatch(services.git.watch(repo, onChange)),
      },
    };
  }

  // Registration is bounded by the manifest: only DECLARED contributions may
  // register (the same fail-closed idiom the capability gate applies to
  // services). A mismatch throws — activation catches it, the plugin lands
  // `failed` with zero residue, and the author reads exactly what to fix.
  function declared(
    kind: keyof PluginManifest["contributes"],
    id: string,
  ): void {
    const list = manifest.contributes[kind];
    if (Array.isArray(list) && list.some((s) => s.id === id)) return;
    throw new Error(
      `contribution not declared in the manifest: ${kind} "${id}"`,
    );
  }

  // A registration is identified by its kind and id, and TWO live ones under
  // the same name is not a thing the host can draw: the chrome keys its lists
  // by exactly that pair, so the second copy collides with the first and React
  // starts reconciling two elements it cannot tell apart.
  //
  // Refused rather than tolerated, in the same fail-closed idiom as the
  // manifest gate above — and only against a LIVE one. Registering again after
  // disposing is ordinary (a plugin re-registering as its own state changes),
  // and the name is free again by then.
  const live = new Set<string>();

  function claim(
    kind: keyof PluginManifest["contributes"],
    id: string,
    register: () => Disposable,
  ): Disposable {
    declared(kind, id);
    const name = `${kind}:${id}`;
    if (live.has(name)) {
      throw new Error(`contribution already registered: ${kind} "${id}"`);
    }
    live.add(name);
    // A refusal INSIDE the registration (an empty title, a listener that
    // throws while the registry notifies) would otherwise leave the name held
    // by a registration that never happened — and the plugin's corrected
    // second attempt would be refused against an empty registry. The name is
    // only taken if the thing taking it exists.
    let inner: Disposable;
    try {
      inner = register();
    } catch (error) {
      live.delete(name);
      throw error;
    }
    return track({
      dispose() {
        live.delete(name);
        inner.dispose();
      },
    });
  }

  const ctx: PluginContext = {
    manifest,
    ui: {
      registerView: (view) =>
        revoked ? { dispose() {} } : claim("views", view.id, () => registries.views.add(pluginId, view)),
      registerTopBarAction: (action) =>
        claim("topBarActions", action.id, () =>
          registries.topBarActions.add(pluginId, {
            ...action,
            title: actionTitle("topBarActions", action.id, action.title),
          }),
        ),
      registerPaneAction: (action) =>
        claim("paneActions", action.id, () =>
          registries.paneActions.add(pluginId, {
            ...action,
            title: actionTitle("paneActions", action.id, action.title),
          }),
        ),
      registerOverlay: (overlay) =>
        claim("overlays", overlay.id, () =>
          registries.overlays.add(pluginId, overlay),
        ),
      setOverlayVisible: (id, visible) => {
        // Same fail-closed gate as every contribution surface — and the one
        // route that could otherwise SEED a visibility key for an id the
        // plugin never declared (a stale `true` would then override the
        // iframe tier's hidden default on a later registration).
        declared("overlays", id);
        deps.ui.setOverlayVisible(pluginId, id, visible);
      },
      setOverlayCovers: (id, covers) => {
        // The same gate: an undeclared id must not be able to pause the deck.
        declared("overlays", id);
        deps.ui.setOverlayCovers(pluginId, id, covers);
      },
      ...(terminalView !== null && { TerminalView: terminalView }),
    },
    openers: {
      register: (handler) =>
        claim("fileOpeners", handler.id, () =>
          registries.fileOpeners.add(pluginId, handler),
        ),
    },
    settings: {
      // No `claim` here, and not an oversight: a section has no id to claim.
      // Its gate is the manifest's boolean, and two sections from one plugin
      // are two sections — the nav lists them by label and nothing keys on
      // identity, so there is nothing for a second one to collide with.
      registerSection: (section) => {
        if (manifest.contributes.settings !== true) {
          throw new Error(
            "contribution not declared in the manifest: settings",
          );
        }
        return track(registries.settingsSections.add(pluginId, section));
      },
      read: () => settingsPort.read(),
      // Only a key this plugin's section declares: anything else would be
      // stored and never handed back by `read`.
      write: async (key, value) => {
        const section = registries.settingsSections.list().find((c) => c.pluginId === pluginId)?.entry;
        if (!declaredKeys(section).includes(key)) {
          throw new Error(`settings key is not declared: ${key}`);
        }
        return settingsPort.write(key, value);
      },
      onChange: (cb) => track(settingsPort.onChange(cb)),
    },
    commands: (() => {
      // Bound lazily-enough: the port is built once per context, and the
      // context enforces the DECLARATION half (manifest lists the entry id)
      // while the port enforces identity + execute permissions.
      const port = deps.commands(manifest, source);
      return {
        register: (spec: Parameters<typeof port.register>[0]) =>
          claim("commands", spec.id, () => port.register(spec)),
        execute: (id: string, args: Parameters<typeof port.execute>[1]) =>
          port.execute(id, args),
        list: () => port.list(),
      };
    })(),
    agents: {
      register: (agent) => {
        const declaredAgent = manifest.contributes.agents?.find(
          (entry) => entry.id === agent.id,
        );
        if (!declaredAgent) {
          throw new Error(`contribution not declared in the manifest: agents "${agent.id}"`);
        }
        validateAgentFeatureImplementations(declaredAgent, agent, {
          external: source === "external",
        });
        // Presentation is shown as it is — a title glyph, a label, a chart
        // colour — so a malformed one is refused here, both tiers.
        if (agent.presentation !== undefined && !isAgentPresentation(agent.presentation)) {
          throw new Error(`agent "${agent.id}": presentation is malformed (short plain text, #RRGGBB colour)`);
        }
        // The agent's binary is what spawn plans fall back to — it must be
        // legitimate by declaration, both tiers, no exceptions.
        if (!execCovers(manifest.capabilities, agent.detect.bin)) {
          throw new Error(
            `agent "${agent.id}": detect.bin "${agent.detect.bin}" is not covered by an exec capability`,
          );
        }
        // When the manifest declares the agent's bin statically (the host's
        // pre-activation availability input), the runtime registration must
        // agree with it — a drift would silently defeat the activation gate.
        const declaredBin = declaredAgent.bin;
        if (declaredBin !== undefined && declaredBin !== agent.detect.bin) {
          throw new Error(
            `agent "${agent.id}": detect.bin "${agent.detect.bin}" does not match the manifest's declared bin "${declaredBin}"`,
          );
        }
        // Agent ids are a global namespace: pickers list by id and spawn
        // resolution is `find(id === …)`, so a second registration would
        // silently ride the first-activated one's identity. A wiring bug in
        // whichever plugin came second — refuse it there, like every check
        // above; activation lands that plugin `failed` with this reason.
        const taken = registries.agents
          .list()
          .find((c) => c.entry.id === agent.id);
        if (taken) {
          throw new Error(
            `agent "${agent.id}": already registered by plugin "${taken.pluginId}"`,
          );
        }
        return track(registries.agents.add(pluginId, agent));
      },
    },
    storage: deps.storage(pluginId),
    workspaces: deps.workspaces(pluginId),
    resources: deps.resources(manifest, source),
    events: {
      onWorkspaceClosed: (cb) => track(deps.events.onWorkspaceClosed(cb)),
      onPaneSelected: (cb) => track(deps.events.onPaneSelected(cb)),
      onDeckChanged: (cb) => track(deps.events.onDeckChanged(cb)),
    },
    services: withTrackedResources(ofTier(deps.services(manifest, source))),
    host: deps.hostFacts,
    log,
    notify: deps.notifications(manifest, source),
  };

  return { ctx, revokeContext, disposeAll };
}
