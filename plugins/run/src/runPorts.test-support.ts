import { createElement } from "react";
import type { TerminalViewProps } from "@keepdeck/plugin-api";
import type { RunRuntime, RunViewPorts } from "./runtime";

const unfaked = (what: string) => new Error(`${what}: not faked in this test`);

/** A terminal view that draws a marker of what it was asked to show. */
export function TerminalViewOf({ terminal, input, autoFocus, cwd }: TerminalViewProps) {
  return createElement("div", { className: "terminal-view-of", "data-terminal": terminal, "data-input": String(input), "data-autofocus": String(autoFocus), "data-cwd": cwd });
}

/** Ports that do nothing: an empty storage slot, events nobody fires, no
 * settings, an opener that refuses, a terminal view that marks what it shows.
 * Override the parts a test is about. */
export function inertViewPorts(over: Partial<RunViewPorts> = {}): RunViewPorts {
  return {
    storage: {
      workspace: () => ({
        get: async () => undefined,
        set: async () => {},
        delete: async () => {},
      }),
    },
    events: { onDeckChanged: () => ({ dispose: () => {} }) },
    settings: {
      read: async () => ({}),
      onChange: () => ({ dispose: () => {} }),
    },
    services: { opener: { openPathWith: async () => { throw unfaked("opener.openPathWith"); } } },
    ui: { TerminalView: TerminalViewOf },
    log: { warn: () => {} },
    ...over,
  };
}

/** A manager that runs nothing and holds no sessions. */
export function managerOf(): RunRuntime["manager"] {
  return {
    launchRun: async (): Promise<never> => {
      throw unfaked("manager.launchRun");
    },
    stopRun: () => {},
    restartRun: async () => {},
    removeRun: () => {},
    removeDeadRunsFor: () => {},
    getSessions: () => [],
    subscribe: () => () => {},
  };
}
