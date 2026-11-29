/**
 * A team as the role catalog's judges are handed it: the addresses its
 * members hold. Who may join it, under which address, and whether its
 * roster is a team are the catalog's, in Rust (`keepdeck-roles`'s roster
 * functions, asked through the role doors) — the page reads the deck and
 * hands over these facts, and decides nothing.
 */
import { membersOf, type Workspace } from "../deck";

/** The addresses team `teamId` holds — but for `except`, a pane moving. */
export function rolesOnTeam(workspace: Workspace, teamId: string, except?: string): string[] {
  return membersOf(workspace, teamId)
    .filter((member) => member.id !== except)
    .map((member) => member.team.role);
}
