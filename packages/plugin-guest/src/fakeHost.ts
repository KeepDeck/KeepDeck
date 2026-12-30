import type {
  AgentContribution,
  CommandArgs,
  CommandResult,
  ViewContribution,
  FileOpenHandler,
  HostSettingsSnapshot,
  OverlayContribution,
  PaneActionContribution,
  PluginCommandSpec,
  PluginContext,
  PluginFs,
  PluginManifest,
  PluginNotifyInput,
  PluginSessionEvent,
  PluginSessionHandle,
  SettingsSectionContribution,
  TopBarActionContribution,
  WorkspaceRef,
} from "@keepdeck/plugin-api";
import { API_VERSION, createSessionStore, declaredKeys, mergeSectionValues } from "@keepdeck/plugin-api";
import { speechTranscript } from "@keepdeck/plugin-api/testing";

/**
 * A fake `PluginContext` for driving the RPC bridge in tests — the host-side
 * peer the real host would build for a plugin. It records what a plugin
 * registers, backs storage with plain maps, lets a test FIRE deck/settings
 * events and session output, and counts how often each subscription was torn
 * down — everything the round-trip assertions need to observe both ends.
 *
 * It is not a test file itself (no `.test.` suffix) so the harness never runs it
 * as a suite; it is imported by the ones that do.
 */
export interface FakeHost {
  ctx: PluginContext;
  /** Live recorded registrations — the synthesized `run` on an action is real,
   * so a test can fire it to exercise the action push path. */
  views: ViewContribution[];
  topBarActions: TopBarActionContribution[];
  paneActions: PaneActionContribution[];
  fileOpeners: FileOpenHandler[];
  overlays: OverlayContribution[];
  settingsSections: SettingsSectionContribution[];
  agents: AgentContribution[];
  /** Commands the plugin registered (specs verbatim, entry ids). */
  commands: PluginCommandSpec[];
  /** Recorded `commands.execute` calls, in order. */
  executedCommands: { id: string; args: CommandArgs }[];
  /** Prime a result per command id before the plugin executes it; an
   * unprimed id resolves `{ ok: true, value: null }`. */
  commandResults: Map<string, CommandResult>;
  /** Recorded `ctx.notify` calls, in order. */
  notifications: PluginNotifyInput[];
  /** Recorded `ui.setOverlayVisible` calls, in order. */
  overlayVisibility: [string, boolean][];
  /** Storage backing, so a test can inspect what a plugin persisted. */
  globalStore: Map<string, unknown>;
  workspaceStore: Map<string, unknown>;
  /** Fire a host-side event/settings change into whatever the plugin subscribed. */
  fire: {
    workspaceClosed(e: { workspace: WorkspaceRef }): void;
    paneSelected(e: { workspace: WorkspaceRef; paneId: string | null }): void;
    deckChanged(): void;
    settingsChanged(values: Record<string, unknown>): void;
  };
  /** How many times each subscription was disposed on the host side. */
  unsubscribes: Record<
    "workspaceClosed" | "paneSelected" | "deckChanged" | "settingsChanged",
    number
  >;
  /** Live sessions the plugin spawned, in spawn order. */
  sessions: FakeSession[];
  /** Recorded logger lines. */
  logs: { info: string[]; warn: string[]; error: string[] };
}

export interface FakeSession {
  id: string;
  writes: string[];
  resizes: [number, number][];
  closed: number;
  /** Push an event as if the backend produced it. */
  emit(event: PluginSessionEvent): void;
}

export function fakeManifest(
  id = "dev.example",
  overrides: Partial<PluginManifest> = {},
): PluginManifest {
  return {
    id,
    name: id,
    version: "1.0.0",
    // The current contract: a fake manifest routed through the real gate
    // is one the host loads.
    minApiVersion: API_VERSION,
    category: "deck",
    capabilities: [],
    contributes: {},
    ...overrides,
  };
}

/** A filesystem with nothing in it — every read answers "empty, whole". */
const emptyFs: PluginFs = {
  readDir: async () => [],
  readFile: async (path) => ({
    path,
    text: "",
    isBinary: false,
    size: 0,
    truncated: false,
    readBytes: 0,
  }),
  watch: () => ({ ready: Promise.resolve(), dispose() {} }),
};

export function createFakeHost(
  options: {
    settingsValues?: Record<string, unknown>;
    hostSettings?: HostSettingsSnapshot;
    manifest?: PluginManifest;
  } = {},
): FakeHost {
  const views: ViewContribution[] = [];
  const topBarActions: TopBarActionContribution[] = [];
  const paneActions: PaneActionContribution[] = [];
  const fileOpeners: FileOpenHandler[] = [];
  const overlays: OverlayContribution[] = [];
  const settingsSections: SettingsSectionContribution[] = [];
  /** The section a read resolves against: the MOST RECENT registration. The
   * real host retires the previous one when a plugin is deactivated, so after a
   * restart exactly one is live — reading the first would answer from the dead
   * one and hide a broken re-registration. */
  const currentSection = () => settingsSections[settingsSections.length - 1];
  /** The persisted bag. `fire.settingsChanged` replaces it, so a read after a
   * change sees what the change said — as it would through the real store. */
  let storedValues = options.settingsValues;
  const agents: AgentContribution[] = [];
  const commands: PluginCommandSpec[] = [];
  const executedCommands: { id: string; args: CommandArgs }[] = [];
  const notifications: PluginNotifyInput[] = [];
  const commandResults = new Map<string, CommandResult>();
  const overlayVisibility: [string, boolean][] = [];
  const globalStore = new Map<string, unknown>();
  const workspaceStore = new Map<string, unknown>();
  const logs = { info: [] as string[], warn: [] as string[], error: [] as string[] };
  const sessions: FakeSession[] = [];
  const unsubscribes = {
    workspaceClosed: 0,
    paneSelected: 0,
    deckChanged: 0,
    settingsChanged: 0,
  };

  // Listener sets a test fires into. At most one per channel is expected (the
  // guest fans out locally), but sets keep the fake honest if that changes.
  const workspaceClosedCbs = new Set<
    (e: { workspace: WorkspaceRef }) => void
  >();
  const paneSelectedCbs = new Set<
    (e: { workspace: WorkspaceRef; paneId: string | null }) => void
  >();
  const deckChangedCbs = new Set<() => void>();
  const settingsCbs = new Set<(v: Record<string, unknown>) => void>();

  /** Record `entry` into `into`, returning a Disposable that removes it. */
  function record<T>(into: T[], entry: T) {
    into.push(entry);
    return {
      dispose() {
        const i = into.indexOf(entry);
        if (i >= 0) into.splice(i, 1);
      },
    };
  }

  const ctxManifest = options.manifest ?? fakeManifest();
  const ctx: PluginContext = {
    manifest: ctxManifest,
    ui: {
      registerView: (view) => record(views, view),
      registerTopBarAction: (action) => record(topBarActions, action),
      registerPaneAction: (action) => record(paneActions, action),
      registerOverlay: (overlay) => record(overlays, overlay),
      setOverlayVisible: (id, visible) => {
        overlayVisibility.push([id, visible]);
      },
      // Accepted and forgotten: no guest test reads the cover yet.
      setOverlayCovers: () => {},
    },
    openers: {
      register: (handler) => record(fileOpeners, handler),
    },
    settings: {
      registerSection: (section) => record(settingsSections, section),
      // Answered with the contract's OWN merge, exactly as the host answers it
      // (`readPluginValues` → `mergeSectionValues`): values reach a plugin only
      // through a REGISTERED section, and only under the keys that section
      // declares. Anything looser lets a test pass on a value production drops
      // — a read taken before registration, or a key the plugin never declared.
      // Both of those shipped as real bugs before the fake agreed with the host.
      read: async () => mergeSectionValues(currentSection(), storedValues),
      // Refuses what the host refuses (an undeclared key), then lands in the
      // same bag a read merges and fans out like a host-side change.
      write: async (key, value) => {
        if (!declaredKeys(currentSection()).includes(key)) {
          throw new Error(`settings key is not declared: ${key}`);
        }
        storedValues = { ...storedValues, [key]: value };
        const values = mergeSectionValues(currentSection(), storedValues);
        for (const cb of [...settingsCbs]) cb(values);
      },
      onChange: (cb) => {
        settingsCbs.add(cb);
        return {
          dispose() {
            settingsCbs.delete(cb);
            unsubscribes.settingsChanged += 1;
          },
        };
      },
    },
    agents: {
      register: (agent) => record(agents, agent),
    },
    commands: {
      register: (spec) => record(commands, spec),
      execute: async (id, args) => {
        executedCommands.push({ id, args });
        return commandResults.get(id) ?? { ok: true, value: null };
      },
      list: async () =>
        commands.map((s) => ({
          id: s.id,
          title: s.title,
          args: s.args,
        })),
    },
    resources: { path: async () => null },
    workspaces: {
      // A path, never a directory: the fake host writes nothing.
      dir: async (workspace) => `/fake-home/plugin-workspaces/${ctxManifest.id}/${workspace.id}`,
    },
    storage: {
      workspace: (workspace) => ({
        get: async <T>(
          key: string,
          accepts: (value: unknown) => value is T,
        ) => {
          const value = workspaceStore.get(
            `${workspace.id}:${workspace.instance}::${key}`,
          );
          return accepts(value) ? value : undefined;
        },
        set: async (key, value) =>
          void workspaceStore.set(
            `${workspace.id}:${workspace.instance}::${key}`,
            value,
          ),
        delete: async (key) =>
          void workspaceStore.delete(
            `${workspace.id}:${workspace.instance}::${key}`,
          ),
      }),
      global: {
        get: async <T>(
          key: string,
          accepts: (value: unknown) => value is T,
        ) => {
          const value = globalStore.get(key);
          return accepts(value) ? value : undefined;
        },
        set: async (key, value) => void globalStore.set(key, value),
        delete: async (key) => void globalStore.delete(key),
      },
    },
    events: {
      onWorkspaceClosed: (cb) => {
        workspaceClosedCbs.add(cb);
        return {
          dispose() {
            workspaceClosedCbs.delete(cb);
            unsubscribes.workspaceClosed += 1;
          },
        };
      },
      onPaneSelected: (cb) => {
        paneSelectedCbs.add(cb);
        return {
          dispose() {
            paneSelectedCbs.delete(cb);
            unsubscribes.paneSelected += 1;
          },
        };
      },
      onDeckChanged: (cb) => {
        deckChangedCbs.add(cb);
        return {
          dispose() {
            deckChangedCbs.delete(cb);
            unsubscribes.deckChanged += 1;
          },
        };
      },
    },
    services: {
      downloads: {
        async *start(request) {
          yield {
            id: request.id,
            phase: "completed" as const,
            received: request.integrity?.bytes ?? 0,
            total: request.integrity?.bytes ?? null,
          };
        },
        cancel: async () => {},
        exists: async () => false,
      remove: async () => {},
      },
      speech: {
        engines: async () => ["whisper"],
        devices: async () => [{ id: "fake:mic", name: "Test Microphone", isDefault: true }],
        startCapture: async () => ({
          device: "Test Microphone",
          deviceMissing: false,
          stop: async () => speechTranscript({ text: "", seconds: 0, level: 0 }),
          cancel: async () => {},
        }),
      },
      clipboard: {
        writeText: async () => {},
        readText: async () => "",
      },
      exec: {
        runOnce: async () => ({ ran: true, ok: true, said: "" }),
        // Echoes the request back, so a round trip shows it crossed whole.
        read: async (request) => ({ ok: true, stdout: JSON.stringify(request) }),
      },
      // Echoes the params back as the result, so a round trip shows both
      // directions crossed whole.
      rpc: { request: async (call) => ({ result: JSON.stringify(call.params ?? null), sentAt: 1 }) },
      // Echo the request back so a round trip shows it crossed whole.
      http: { get: async (request) => ({ status: 200, body: JSON.stringify(request), truncated: false, sentAt: 1 }) },
      env: { get: async (name) => (name === "FAKE_HOME" ? "/fake/home" : null) },
      sessions: {
        spawn: async (_opts, onEvent) => {
          const id = `s${sessions.length + 1}`;
          const session: FakeSession = {
            id,
            writes: [],
            resizes: [],
            closed: 0,
            emit: (event) => onEvent(event),
          };
          sessions.push(session);
          const handle: PluginSessionHandle = {
            id,
            write: async (data) => void session.writes.push(data),
            resize: async (cols, rows) => void session.resizes.push([cols, rows]),
            close: async () => void (session.closed += 1),
          };
          return handle;
        },
      },
      ports: { allocate: async () => 3000 },
      opener: { openUrl: async () => {}, openPath: async () => {}, openPathWith: async () => {} },
      fs: emptyFs,
      // Built on the fake fs exactly as the real tiers build it on theirs —
      // an empty store reads as an empty store, with no second fake to keep
      // in step.
      sessionStore: createSessionStore(emptyFs),
      sqlite: {
        query: async () => ({ rows: [], stopped: "exhausted" as const, payloadBytes: 0 }),
      },
      fsWrite: {
        mkdir: async () => {},
        copyFile: async () => {},
        remove: async () => {},
        writeFile: async () => {},
        appendLine: async () => {},
        move: async () => {},
        copyDir: async () => {},
      },
      git: {
        status: async () => ({
          branch: "main",
          detached: false,
          oid: null,
          upstream: null,
          ahead: null,
          behind: null,
          entries: [],
        }),
        diffFile: async () => ({ text: "", truncated: false }),
        fileAt: async () => null,
        history: async () => ({ forkSha: null, ahead: null, commits: [] }),
        branches: async () => ({ current: null, branches: [] }),
        changedFiles: async () => [],
        watch: () => ({ ready: Promise.resolve(), dispose() {} }),
      },
    },
    host: {
      settings: async () => options.hostSettings ?? { terminalScrollback: 100_000 },
    },
    log: {
      info: (m) => void logs.info.push(m),
      warn: (m) => void logs.warn.push(m),
      error: (m) => void logs.error.push(m),
    },
    notify: (input) => void notifications.push(input),
  };

  return {
    ctx,
    views,
    topBarActions,
    paneActions,
    fileOpeners,
    overlays,
    settingsSections,
    agents,
    commands,
    executedCommands,
    notifications,
    commandResults,
    overlayVisibility,
    globalStore,
    workspaceStore,
    fire: {
      workspaceClosed: (e) => workspaceClosedCbs.forEach((cb) => cb(e)),
      paneSelected: (e) => paneSelectedCbs.forEach((cb) => cb(e)),
      deckChanged: () => deckChangedCbs.forEach((cb) => cb()),
      // Through the same merge as `read`, and over the SAME bag: the host
      // pushes `readPluginValues()` off the store it just wrote, so a later
      // read agrees with the push. (The host also drops a push whose values
      // didn't change; the fake fires whenever a test asks, since the test IS
      // the change.)
      settingsChanged: (v) => {
        storedValues = v;
        settingsCbs.forEach((cb) => cb(mergeSectionValues(currentSection(), v)));
      },
    },
    unsubscribes,
    sessions,
    logs,
  };
}
