import type { UnconnectedLaunch } from "../domain/agents";

/** What a pane whose agent the deck cannot hear says about it — the
 * header's dot and the bell's entry both read these words (task-572).
 * The state is named by what a person sees (no status, no mail, no resume),
 * not by the mechanism that caused it. */
export interface UnconnectedLaunchView {
  /** The state, capitalized — the dot's label. */
  label: string;
  /** The same fact as prose, for a notification title. */
  sentence: string;
  /** Why, and what it costs. */
  reason: string;
}

export function unconnectedLaunchView(launch: UnconnectedLaunch): UnconnectedLaunchView {
  return { label: "Not connected to KeepDeck", sentence: "not connected to KeepDeck", reason: reasonFor(launch) };
}

function reasonFor(launch: UnconnectedLaunch): string {
  switch (launch.cause) {
    case "plan-failed":
      return `KeepDeck could not set this agent up: ${launch.error}. ${lostUntil("the agent restarts")}`;
    case "command-refused":
      return `KeepDeck could not set this agent up: ${launch.pluginId} asked to run "${launch.command}", which it is not allowed to run. Status, mail and resume won't work until the agent restarts.`;
    case "bridge-down":
      return `KeepDeck's bridge to its agents did not start, so this agent and KeepDeck cannot reach each other. ${lostUntil("KeepDeck restarts")}`;
    case "pane-dir-failed":
      return `KeepDeck could not make this agent's bridge folder: ${launch.error}. ${lostUntil("the agent restarts")}`;
  }
}

/** What an agent without a bridge goes without, and the remedy. One whose
 * command was refused keeps the bridge, and may still have the tools. */
const lostUntil = (remedy: string) => `KeepDeck's tools, status, mail and resume won't work until ${remedy}.`;
