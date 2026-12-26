import { createContext, useContext, type ComponentType } from "react";
import type {
  PluginEvents,
  PluginLogger,
  PluginOpener,
  PluginSettings,
  PluginStorage,
  TerminalViewProps,
} from "@keepdeck/plugin-api";
import type { RunManager } from "./manager";

/** The tab can operate on individual runs. The activation owns teardown. */
export interface RunRuntime {
  manager: Pick<RunManager, "launchRun" | "stopRun" | "restartRun" | "removeRun" | "removeDeadRunsFor" | "getSessions" | "subscribe">;
  ctx: RunViewPorts;
}

/** What the tab tree needs from the host — the parts of its context the
 * presets, the "Open in" choice and the log read: the log is a run's
 * terminal, shown by the host's terminal view. */
export interface RunViewPorts {
  storage: Pick<PluginStorage, "workspace">;
  events: Pick<PluginEvents, "onDeckChanged">;
  settings: Pick<PluginSettings, "read" | "onChange">;
  services: { opener: Pick<PluginOpener, "openPathWith"> };
  ui: { TerminalView: ComponentType<TerminalViewProps> };
  log: Pick<PluginLogger, "warn">;
}

export const RunRuntimeContext = createContext<RunRuntime | null>(null);

export function useRunRuntime(): RunRuntime {
  const runtime = useContext(RunRuntimeContext);
  if (!runtime) throw new Error("Run needs its activation's runtime provider");
  return runtime;
}
