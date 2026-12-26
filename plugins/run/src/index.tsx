/**
 * The Run built-in plugin — the app's Run panel, ported off the host's own
 * state onto the plugin API. `activate` builds a per-activation run manager
 * over `ctx.services` (the host's terminals + port allocation), stashes it
 * with the context in a module-level holder the dock-tab tree reads back, and
 * registers the Run dock tab. Each run's log is a terminal the host keeps and
 * draws, shown by the host's terminal view. Presets live in the plugin's
 * per-workspace storage slot; everything else (sessions, their logs) is
 * transient, exactly as the legacy feature was.
 */
// The plugin's own stylesheet rides the module graph: Vite injects it in
// dev; the lib build emits it as the bundle's index.css for the host to link.
import "./styles.css";
import type { KeepDeckPlugin, PluginContext } from "@keepdeck/plugin-api";
import { DEFAULT_OPEN_APPS, OPEN_APPS_KEY } from "./domain";
import { createRunManager } from "./manager";
import { peekRuntime, setRuntime } from "./runtime";
import { RunTab } from "./components/RunTab";

const activate: KeepDeckPlugin["activate"] = (ctx: PluginContext) => {
  // A built-in at revision 88 is handed both: without them there is no log.
  const { sessions, ports } = ctx.services;
  const { TerminalView } = ctx.ui;
  if (!sessions.spawnTerminal || !TerminalView) throw new Error("Run needs the host's terminal view");
  const manager = createRunManager({ spawnTerminal: sessions.spawnTerminal.bind(sessions), ports }, ctx.log);
  // The tab tree is mounted by the host (it can't be handed props), so the
  // manager and context reach it through this module-level holder.
  setRuntime({ manager, ctx: { ...ctx, ui: { TerminalView } } });

  ctx.ui.registerDockTab({
    id: "run",
    label: "Run",
    Component: RunTab,
  });

  // The tab's "Open in" applications — a user-managed list, host-rendered.
  ctx.settings.registerSection({
    label: "Run",
    fields: [
      {
        kind: "stringList",
        key: OPEN_APPS_KEY,
        label: "Open in applications",
        default: DEFAULT_OPEN_APPS,
        picker: "application",
      },
    ],
  });

  // A workspace closing takes its runs with it — nothing may leak. (The
  // subscription auto-disposes at deactivation, per the context contract.)
  ctx.events.onPaneSelected(({ workspace }) => manager.cancelPendingOutside(workspace));
  ctx.events.onWorkspaceClosed(({ workspace }) =>
    manager.stopWorkspaceRuns(workspace),
  );
};

const deactivate: KeepDeckPlugin["deactivate"] = () => {
  // NEW behaviour, deliberate: disabling the Run plugin KILLS its sessions.
  // The context's disposables reclaim the tab and the event subscription, but
  // the live PTYs and their terminals are the plugin's own resource — exactly
  // what `deactivate` exists for — so close them here rather than orphaning
  // dev servers.
  peekRuntime()?.manager.stopAll();
  setRuntime(null);
};

const plugin: KeepDeckPlugin = { activate, deactivate };

export default plugin;
