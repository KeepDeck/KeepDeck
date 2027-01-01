import type { AgentDialogTarget, SessionStartMode } from "../domain/agents";
import { remoteEndpointOf, type Pane } from "../domain/deck";

/** Resume shows the picked session's own folder. A fork starts in the team. */
export function memberStartView(target: AgentDialogTarget, mode: SessionStartMode, remote: boolean) {
  if (target.kind !== "member" || remote || mode === "resume") return null;
  return { label: "Start folder", value: target.cwd ?? "Pending" };
}

export interface PaneStartView {
  label: string;
  value: string;
  title: string;
}

/** A remote pane's local directory belongs to its client alone. */
export function paneStartView(pane: Pick<Pane, "location">, cwd: string | null): PaneStartView {
  const value = remoteEndpointOf(pane) !== null ? "Remote" : cwd ?? "Unknown";
  const label = "Start ·";
  return { label, value, title: `${label} ${value}` };
}
