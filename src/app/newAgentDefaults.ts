import {
  defaultAgentType,
  type AgentInfo,
  type AgentType,
} from "../domain/agents";
import type { Workspace } from "../domain/deck";
import { getSettings } from "./settingsManager";

/**
 * Whether a fresh agent starts with YOLO on: the global preference, read at
 * the moment of asking. One that continues a session starts as that session
 * ran instead ([`startingYolo`]), which only the surface holding the session
 * can ask.
 */
export function nextYolo(): boolean {
  return getSettings()?.defaultYolo ?? false;
}

/** The member dialog suggests the last pane's agent if still selectable,
 * otherwise the first available one. Only the dialog makes a suggestion. */
export function nextAgentType(agents: AgentInfo[], ws: Workspace): AgentType | null {
  return defaultAgentType(agents, ws.panes[ws.panes.length - 1]?.agentType);
}
