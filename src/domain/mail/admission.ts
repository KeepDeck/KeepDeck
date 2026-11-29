/**
 * A team as the role catalog's judges are handed it: the addresses its
 * members hold. Who may join it, under which address, and whether its
 * roster is a team are the catalog's, in Rust (`keepdeck-roles`'s roster
 * functions, asked through the role doors) — the page reads the deck and
 * hands over these facts, and decides nothing.
 */
import { membersOf, type Workspace } from "../deck";

/** Why a member's role was not changed: the member or the one asking is
 * gone; the member is on another team than the one asking (`team`, and
 * `mine`, by name); the roster it would make is no team — the role
 * catalog's `Problem`, which the domain carries without reading; or the
 * deck did not take the write. */
export type ReassignRefusal<Problem> =
  | { kind: "gone" }
  | { kind: "elsewhere"; team: string; mine: string }
  | { kind: "roster"; problem: Problem }
  | { kind: "notTaken" };

/** The addresses team `teamId` holds — but for `except`, a pane moving. */
export function rolesOnTeam(workspace: Workspace, teamId: string, except?: string): string[] {
  return membersOf(workspace, teamId)
    .filter((member) => member.id !== except)
    .map((member) => member.team.role);
}
