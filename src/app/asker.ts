/**
 * Who asks a door that judges its caller, as the page names it (`Asker`):
 * the person, or an agent by its seat on its team. The one builder, for the
 * board's doors and the spawn judge alike. It reads the deck and decides
 * nothing: what the role on a seat may do is the role catalog's to say, in
 * Rust — never the page's.
 */
import type { CommandSource } from "../domain/commands";
import { findWorkspaceOfPane, teamOfPane, type Pane, type Team, type Workspace } from "../domain/deck";
import { seatOf } from "../domain/mail";
import type { Asker } from "../ipc/generated/shell/Asker";

/** The agent in `pane`, on `team`, by its seat — the role beside the
 * address included, so the head of a role of one's own is judged as that
 * role. */
export function agentAsker(pane: Pane, team: Team): Asker {
  return { kind: "agent", seat: seatOf(pane), teamId: team.id };
}

/** Who a command's call comes from: the person, for a plugin — a plugin
 * acts for the person who installed it — or the agent in the pane an
 * outside call came from; null for an outside call no pane on the deck
 * holds. */
export function commandAsker(source: CommandSource, workspaces: readonly Workspace[]): Asker | null {
  if (source.kind === "plugin") return { kind: "user" };
  const workspace = findWorkspaceOfPane(workspaces, source.pane.id);
  const pane = workspace?.panes.find((candidate) => candidate.id === source.pane.id);
  return workspace && pane ? agentAsker(pane, teamOfPane(workspace, pane)) : null;
}
