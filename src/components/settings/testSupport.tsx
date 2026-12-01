// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { vi } from "vitest";

/**
 * What the two SettingsDialog suites share: the mocked host the dialog is
 * rendered against, and the DOM helpers its controls are driven with.
 *
 * The mocks live HERE rather than twice over. Splitting the plugin-section
 * cases into their own file copied a hundred lines of doubles with them, and
 * two copies of a host is two hosts to keep true — the MCP status double had
 * already gone stale in one of them. Everything the suites need is
 * re-exported, and they import nothing else from the module graph: a direct
 * import of a mocked module would load the real one before these register.
 */

// The dialog's sections talk to the real settings manager over a mocked IPC —
// the tests cover the whole loop: control → store → re-render.
const settingsIpc = vi.hoisted(() => ({
  loadSettings: vi.fn<() => Promise<string | null>>(async () => null),
  saveSettings: vi.fn<(json: string) => Promise<void>>(async () => {}),
  quarantineSettings: vi.fn<() => Promise<void>>(async () => {}),
  snapshotSettings: vi.fn<() => Promise<void>>(async () => {}),
}));
vi.mock("../../ipc/settings", () => settingsIpc);

// The General section's artifacts and MCP rows read the MCP transport's
// confirmed status from the app runtime; the dialog tests run without a
// runtime provider, so the hook is answered directly — socket not
// confirmed, nothing to connect to.
vi.mock("../../app/mcp/useMcpStatus", () => ({
  useMcpStatus: () => ({
    socket: null,
    error: null,
    refused: [],
  }),
}));

// The General section assembles the agent catalog from the plugin registry
// (seeded with the three built-in cli agents) plus per-mount detection —
// detectBins is the refetch tripwire.
const agents = vi.hoisted(() => ({
  detectBins: vi.fn(async (bins: string[]) =>
    bins.map((bin) => ({ bin, installed: true, path: null })),
  ),
}));
vi.mock("../../ipc/agents", () => agents);

// A controllable installed-plugins store: tests install/uninstall plugins and
// the dialog reacts through the same useSyncExternalStore path as the real
// host (stable snapshots, notified subscribers).
const plugins = vi.hoisted(() => {
  let installed: unknown[] = [];
  const subscribers = new Set<() => void>();
  return {
    getInstalled: () => installed,
    subscribe: (cb: () => void) => {
      subscribers.add(cb);
      return () => subscribers.delete(cb);
    },
    set(next: unknown[]) {
      installed = next;
      for (const cb of [...subscribers]) cb();
    },
  };
});

// The three built-in cli agents the dialog lists, and the installed plugin
// that declares them: an agent's features come from its manifest, so the
// registered agents need one to be startable.
const { TEST_AGENTS, AGENTS_PLUGIN } = vi.hoisted(() => {
  const TEST_AGENTS = [
    { id: "claude", label: "Claude Code" },
    { id: "codex", label: "Codex" },
    { id: "opencode", label: "OpenCode" },
  ];
  return {
    TEST_AGENTS,
    AGENTS_PLUGIN: {
      manifest: {
        id: "test-plugin",
        name: "Test agents",
        version: "1.0.0",
        minApiVersion: 30,
        category: "cli",
        capabilities: [],
        contributes: {
          agents: TEST_AGENTS.map(({ id, label }) => ({
            id,
            label,
            bin: id,
            features: [{ id: "session.new", label: "New sessions" }],
          })),
        },
      },
      status: { kind: "active" },
    },
  };
});

const runtime = vi.hoisted(() => ({
  registries: undefined as
    | ReturnType<
        typeof import("../../plugins/registries/contributions").createContributionRegistries
      >
    | undefined,
}));

vi.mock("../../app/runtimeContext", async () => {
  const { createContributionRegistries } = await import(
    "../../plugins/registries/contributions"
  );
  const registries = createContributionRegistries();
  runtime.registries = registries;
  for (const { id, label } of TEST_AGENTS) {
    registries.agents.add(AGENTS_PLUGIN.manifest.id, {
      id,
      label,
      detect: { bin: id },
      hooks: {},
    });
  }
  return {
    ...(await import("../../app/runtimeContext.test-support")).runtimePartsModule({
      clipboard: {
        writeText: async () => {},
        readText: async () => "",
        readImageTempPath: async () => null,
      },
      shell: {
        openUrl: async () => {},
        listApplications: async () => [],
      },
      notificationPermission: {
        notificationPermissionGranted: async () => false,
        ensureNotificationPermission: async () => false,
      },
      plugins: {
        pluginRegistries: registries,
        bootstrapPlugins: () => Promise.resolve(),
        // Per-plugin sections render in the dialog's nav tree — the controllable
        // store keeps it honest without pulling the real Tauri-backed manager in.
        pluginHost: {
          getInstalled: plugins.getInstalled,
          subscribe: plugins.subscribe,
          setEnabled: async () => {},
        },
        externalPluginInfo: () => null,
        rescanPlugins: async () => {},
        restartPlugin: async () => {},
      },
      // The Tasks row reads whether the boards are on; off here.
      tasks: (await import("../../app/testing")).boardsOff(),
    }),
    AppRuntimeProvider: ({ children }: { children: unknown }) => children,
  };
});

import {
  initSettings,
  resetSettingsManager,
  updateSettings,
} from "../../app/testing";
import type { Settings } from "../../domain/settings";
import { present } from "@keepdeck/plugin-api/testing";

export { getSettings, resetSettingsManager, updateSettings } from "../../app/testing";
export { DEFAULT_SETTINGS, SCROLLBACK_MIN } from "../../domain/settings";
export type { Settings } from "../../domain/settings";

// Re-exported through bindings of their own: a hoisted declaration cannot be
// an export itself, and the suites assert on these.
export const ipc = settingsIpc;
export const agentsIpc = agents;
export const pluginStore = plugins;
export const agentsPlugin = AGENTS_PLUGIN;

/** The contribution registries the mocked runtime hands the dialog — where a
 * test adds the section a plugin contributes.
 *
 * Async because the mock factory only runs when the runtime module is first
 * imported, and nothing has imported it until the dialog mounts; awaiting the
 * import here is what makes the registries exist before a test seeds them. */
export async function pluginRegistries() {
  await import("../../app/runtimeContext");
  if (!runtime.registries) throw new Error("the runtime mock did not build the registries");
  return runtime.registries;
}

/** The button labelled `text`, or undefined — the one matching rule, for
 * the checks that a button is absent as well as for `button()`. */
export const findButton = (text: string) =>
  Array.from(document.querySelectorAll("button")).find((b) => b.textContent === text);

export const button = (text: string) => present(findButton(text), `the "${text}" button`);

export const scrollbackInput = () =>
  document.querySelector<HTMLInputElement>(
    'input[aria-label="Terminal scrollback lines"]',
  );

/** The section panel an element lives in — visibility is per panel (`hidden`),
 * inactive sections stay mounted. */
export const panelOf = (el: Element) => present(el.closest(".settings__section"), "element \".settings__section\"");

/** Type into a controlled React input: set via the native setter (bypassing
 * React's value tracker) and fire a bubbling `input` event. */
export function type(el: HTMLInputElement, text: string) {
  const set = present(present(Object.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    "value",
  ), "input value property descriptor").set, "input value setter");
  act(() => {
    set.call(el, text);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

export const blur = (el: HTMLElement) =>
  act(() => {
    el.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
  });

/** A clean host for one test: the doubles' call history dropped, the settings
 * store reset, the plugin list down to the one declaring the test agents, and
 * a fresh React root to render into. */
export function dialogHost(): Root {
  settingsIpc.saveSettings.mockClear();
  agents.detectBins.mockClear();
  resetSettingsManager();
  plugins.set([AGENTS_PLUGIN]);
  document.body.innerHTML = "<div id='host'></div>";
  return createRoot(present(document.getElementById("host"), "element \"host\""));
}

/** Render the dialog with `overrides` already stored — the seeding writes are
 * not under test, so the queued save is let land and then dropped.
 *
 * The dialog is imported HERE, not at the top: a static import would pull it —
 * and the runtime context it reads — into this module's own evaluation, which
 * runs before the `vi.mock` registrations above and would hand it the real
 * one. */
/** The dialog's module, loaded once per suite. Loaded late on purpose — a
 * static import would pull the real modules in before the mocks above
 * register — but its FIRST load transforms the dialog's whole graph (every
 * section, the plugin host), which under a full parallel run can take longer
 * than one test's timeout. Suites preload it in `beforeAll` with
 * `DIALOG_LOAD_TIMEOUT_MS`, so no test pays for it. */
let dialogModule: Promise<typeof import("./SettingsDialog")> | null = null;
export function loadSettingsDialog(): Promise<typeof import("./SettingsDialog")> {
  dialogModule ??= import("./SettingsDialog");
  return dialogModule;
}

/** Room for the cold load of the dialog's module graph under full load. */
export const DIALOG_LOAD_TIMEOUT_MS = 60_000;

export async function mountDialog(
  root: Root,
  onClose: () => void,
  overrides: Partial<Settings> = {},
  initialSectionId?: string,
): Promise<void> {
  const { SettingsDialog } = await loadSettingsDialog();
  await initSettings();
  if (Object.keys(overrides).length > 0) updateSettings(overrides);
  await new Promise((resolve) => setTimeout(resolve, 0));
  settingsIpc.saveSettings.mockClear();
  await act(async () =>
    root.render(createElement(SettingsDialog, { onClose, initialSectionId })),
  );
  await act(async () => {}); // flush the agent-catalog load
}
