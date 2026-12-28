import type {
  CommandArgs,
  CommandInfo,
  CommandResult,
  Disposable,
  GitOperations,
  PluginCommandSpec,
  PluginEvents,
  PluginHostFacts,
  PluginLogger,
  PluginNotify,
  PluginResources,
  PluginManifest,
  PluginServices,
  PluginSettings,
  PluginStorage,
  PluginWorkspaces,
  TerminalViewProps,
} from "@keepdeck/plugin-api";
import type { ComponentType } from "react";
import type { PluginSource } from "../model/installed";

/** One plugin's window onto the command registry, already bound to its
 * identity: `register` lands specs under the plugin's namespace (the dep
 * derives the full id — a plugin cannot register into someone else's), and
 * `execute` carries the plugin as the journaled source and refuses ids its
 * manifest's `commands` capability does not cover (own namespace always
 * passes). */
export interface PluginCommandsPort {
  register(spec: PluginCommandSpec): Disposable;
  execute(id: string, args: CommandArgs): Promise<CommandResult>;
  list(): Promise<CommandInfo[]>;
}

/**
 * The ports the plugin core needs from the app — dependency inversion in one
 * interface. The core owns the registries, the context wiring, and the
 * lifecycle; it owns NONE of the backends. Storage, settings values,
 * platform services, and the log all arrive through these functions, so tests
 * hand the host cheap `vi.fn` fakes and the real app hands it the Tauri-backed
 * implementations — the core code is identical in both.
 *
 * Everything is per-plugin because everything the contract exposes is
 * namespaced by plugin id (or gated by the plugin's manifest). The core threads
 * identity through; the dep decides what that identity is allowed to touch.
 */
export interface PluginHostDeps {
  /** This plugin's namespaced persistence (workspace + global KV). */
  storage(pluginId: string): PluginStorage;
  /** This plugin's private directory per workspace. */
  workspaces(pluginId: string): PluginWorkspaces;
  /**
   * This plugin's settings VALUES only — `registerSection` is the core's job
   * (it lands in the contributions registry), so the dep supplies just the
   * read side and the change feed.
   */
  settings(pluginId: string): Pick<PluginSettings, "read" | "onChange" | "write">;
  /** The single global deck-event source. The context wraps it per plugin so
   * each subscription is tracked and torn down on deactivation — the dep need
   * not know about any plugin. */
  events: PluginEvents;
  /** Platform services for a plugin. The manifest is threaded through so the
   * capability gate (built inside this dep, not here) can refuse a call the
   * plugin never declared; `source` picks the gate's TIER — a trusted
   * built-in warns on a violation, an untrusted external throws (enforce). */
  services(manifest: PluginManifest, source: PluginSource): PluginServices;
  /** A separate host port, bound to one successful built-in activation. */
  gitOperations?(active: () => boolean): { service: GitOperations; revoke(): void };
  /** The processes the host keeps on a plugin's behalf (`services.rpc`'s
   * children): stopped when the plugin goes away — deactivated, disabled,
   * uninstalled, or failed mid-activation. */
  processes: { stop(pluginId: string): Promise<void> };
  /** This plugin's command-registry window (see `PluginCommandsPort`). The
   * manifest is threaded for the execute-permission patterns; `source` for
   * tier-specific handling, mirroring `services`. */
  commands(manifest: PluginManifest, source: PluginSource): PluginCommandsPort;
  /** This plugin's bundle resources (absolute on-disk paths). `source`
   * picks the backing: built-ins resolve inside the app bundle, externals
   * inside their install folder. */
  resources(manifest: PluginManifest, source: PluginSource): PluginResources;
  /** Host UI actions a context forwards verbatim (identity threaded so the
   * host can namespace — a view's full id is `pluginId:entryId`). */
  ui: {
    /** Show/hide one of this plugin's overlays (see `PluginUi`). */
    setOverlayVisible(pluginId: string, entryId: string, visible: boolean): void;
    /** One of this plugin's overlays covers the window, or no longer does. */
    setOverlayCovers(pluginId: string, entryId: string, covers: boolean): void;
  };
  /** The host's terminal view as this plugin is handed it
   * (`ui.TerminalView`): it shows the plugin's own terminals only. Asked
   * once per activation, of a built-in only. */
  terminalView(pluginId: string): ComponentType<TerminalViewProps>;
  /** This plugin's `ctx.notify` — capability-checked (tier from `source`,
   * mirroring `services`), sanitized, rate-limited and attributed by the
   * host (see `createPluginNotifyPort`). */
  notifications(manifest: PluginManifest, source: PluginSource): PluginNotify;
  /** This plugin's logger — lines land in the shared log namespaced by id. */
  log(pluginId: string): PluginLogger;
  /** Read-only whitelisted host facts, shared by every plugin. */
  hostFacts: PluginHostFacts;
  /**
   * Whether a plugin is enabled, read once at install to seed its status.
   * Absent → enabled by default. PERSISTENCE of the flag lives outside the
   * core (this port reads it, `onEnabledChanged` writes it back).
   */
  isEnabled?(pluginId: string): boolean;
  /** Fired when `setEnabled` flips a plugin's enabled flag, so the owner can
   * persist it. The core keeps no store of its own. */
  onEnabledChanged?(pluginId: string, enabled: boolean): void;
  /**
   * A plugin just landed `failed` (the host's single path to that status).
   * The owner surfaces it to the USER — a log line and a settings hint are
   * where a failure hides, not where it is seen. Optional like the other
   * owner-side hooks: the host works without an owner listening.
   */
  onPluginFailed?(manifest: PluginManifest, reason: string): void;
  /**
   * Whether an agent plugin's statically-declared binary is installed on this
   * machine — the single availability read behind the activation gate. Sync
   * (it serves a cache the owner keeps warm); an absent dep or an unknown bin
   * is PERMISSIVE (`true`), so a detection failure can never lock a plugin
   * out — availability is a UX gate, not a security boundary.
   */
  isAgentBinInstalled?(bin: string): boolean;
  /**
   * Refresh the cache behind `isAgentBinInstalled` for the given bins. The
   * host calls this before the enable gesture's activation, so "installed the
   * CLI, then flipped the toggle" works without an app restart.
   *
   * Presence only — a PATH lookup, and nothing is executed. What a binary
   * ANSWERS is asked elsewhere, lazily, by whoever needs it.
   */
  refreshAgentBins?(bins: string[]): Promise<void>;
}
