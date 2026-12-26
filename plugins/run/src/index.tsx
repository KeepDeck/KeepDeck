/** The run manager belongs to the activation. Each workspace view owns
 * its draft and selection. Its log uses the host's main terminal surface. */
// The plugin's own stylesheet rides the module graph: Vite injects it in
// dev; the lib build emits it as the bundle's index.css for the host to link.
import "./styles.css";
import type { KeepDeckPlugin, PluginContext } from "@keepdeck/plugin-api";
import { DEFAULT_OPEN_APPS, OPEN_APPS_KEY } from "./domain";
import { createRunManager } from "./manager";
import { peekRuntime, setRuntime } from "./runtime";
import { createRunView } from "./components/RunTab";

const activate: KeepDeckPlugin["activate"] = (ctx: PluginContext) => {
  const { sessions, ports } = ctx.services;
  const { TerminalView } = ctx.ui;
  if (!sessions.spawnTerminal || !TerminalView) throw new Error("Run needs the host's terminal view");
  const manager = createRunManager({ spawnTerminal: sessions.spawnTerminal.bind(sessions), ports }, ctx.log);
  // The tab tree is mounted by the host (it can't be handed props), so the
  // manager and context reach it through this module-level holder.
  setRuntime({ manager, ctx: { ...ctx, ui: { TerminalView } } });

  ctx.ui.registerView({
    id: "run",
    label: "Run",
    create: createRunView,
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
