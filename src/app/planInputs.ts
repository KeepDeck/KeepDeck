/**
 * PlanInputs: what a plan for an agent is built from beyond the deck and its
 * pane — its plugin's contribution and that plugin's settings, the app's MCP
 * socket, and the user's MCP library — as a value that moves when any of
 * them does. A plan built before one moved was built from what it no longer
 * is.
 */
import type { PlanInputsPort } from "./agentOrchestrator";
import type { Contribution } from "../plugins/registries/contributions";

type Subscribe = (listener: () => void) => () => void;

export interface PlanInputsSources {
  /** The agents the plugins contribute. */
  agents: { list(): readonly Contribution<{ id: string }>[]; subscribe: Subscribe };
  /** A plugin's settings as they stand. */
  settings: { of(pluginId: string): unknown; subscribe: Subscribe };
  /** The app's MCP socket, as the transport confirmed it. */
  mcp: { socket(): unknown; subscribe: Subscribe };
  /** The user's MCP library: read whole at each plan, so only its edits are
   * heard. */
  library: { subscribe: Subscribe };
}

export interface PlanInputs extends PlanInputsPort {
  dispose(): void;
}

export function createPlanInputs(sources: PlanInputsSources): PlanInputs {
  /** A number for each contribution registered in this page life: a plugin
   * that registers its agent anew — restarted, reloaded — gives a new one. */
  const contributions = new WeakMap<object, number>();
  let contributed = 0;
  const numberOf = (entry: object): number => {
    const known = contributions.get(entry);
    if (known !== undefined) return known;
    contributed += 1;
    contributions.set(entry, contributed);
    return contributed;
  };
  /** Each library edit heard, counted before anyone is told. */
  let libraryEdits = 0;
  const libraryEdited = new Set<() => void>();
  const stopLibrary = sources.library.subscribe(() => {
    libraryEdits += 1;
    for (const listener of [...libraryEdited]) listener();
  });

  return {
    of(agent) {
      const contribution = sources.agents.list().find(({ entry }) => entry.id === agent);
      return {
        contribution: contribution ? numberOf(contribution.entry) : null,
        settings: contribution ? (sources.settings.of(contribution.pluginId) ?? null) : null,
        mcp: sources.mcp.socket(),
        library: libraryEdits,
      };
    },
    subscribe(listener) {
      libraryEdited.add(listener);
      const stops = [
        sources.agents.subscribe(listener),
        sources.settings.subscribe(listener),
        sources.mcp.subscribe(listener),
        () => libraryEdited.delete(listener),
      ];
      return () => {
        for (const stop of stops) stop();
      };
    },
    dispose() {
      stopLibrary();
      libraryEdited.clear();
    },
  };
}
