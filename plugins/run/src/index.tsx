import "./styles.css";
import type { KeepDeckPlugin } from "@keepdeck/plugin-api";
import { DEFAULT_OPEN_APPS, OPEN_APPS_KEY } from "./domain";
import { createRunManager } from "./manager";
import { RunRuntimeContext, type RunRuntime } from "./runtime";
import { RunTab } from "./components/RunTab";

let dispose: (() => void) | undefined;

const activate: KeepDeckPlugin["activate"] = (ctx) => {
  const { sessions, ports, opener } = ctx.services;
  const { TerminalView } = ctx.ui;
  if (!sessions.spawnTerminal || !TerminalView) throw new Error("Run needs the host's terminal view");
  const manager = createRunManager({ spawnTerminal: sessions.spawnTerminal.bind(sessions), ports }, ctx.log);
  dispose = manager.stopAll;
  const runtime: RunRuntime = {
    manager,
    ctx: {
      storage: ctx.storage,
      events: ctx.events,
      settings: ctx.settings,
      services: { opener },
      ui: { TerminalView },
      log: ctx.log,
    },
  };

  ctx.ui.registerDockTab({
    id: "run",
    label: "Run",
    Component: (props) => (
      <RunRuntimeContext.Provider value={runtime}>
        <RunTab {...props} />
      </RunRuntimeContext.Provider>
    ),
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
  ctx.events.onWorkspaceClosed(({ workspace }) =>
    manager.stopWorkspaceRuns(workspace),
  );
};

const deactivate: KeepDeckPlugin["deactivate"] = () => {
  dispose?.();
  dispose = undefined;
};

const plugin: KeepDeckPlugin = { activate, deactivate };

export default plugin;
