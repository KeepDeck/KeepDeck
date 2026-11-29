/**
 * A team as the role catalog's judges are handed it: the seats its members
 * hold. Who may join it, at which seat, and what a role change comes to are
 * the catalog's, in Rust (`keepdeck-roles`'s roster functions, asked through
 * the role doors) — the page reads the deck and hands over these facts, and
 * decides nothing.
 */
import { membersOf, type Workspace } from "../deck";

/** Where a member sits, as the catalog's judges read it: its address, and
 * the role on it when that is not the one the address spells. */
export interface TeamSeat {
  address: string;
  roleId: string | null;
}

/** Why a member's role was not changed: the member or the one asking is
 * gone; the member is on another team than the one asking (`team`, and
 * `mine`, by name); the role catalog refused the seat — its `Refusal`, which
 * the domain carries without reading; or the deck did not take the write. */
export type ReassignRefusal<Refusal> =
  | { kind: "gone" }
  | { kind: "elsewhere"; team: string; mine: string }
  | { kind: "refused"; refusal: Refusal }
  | { kind: "notTaken" };

/** The seat `pane` holds on its team. */
export function seatOf(pane: { team: { role: string; roleId: string | null } }): TeamSeat {
  return { address: pane.team.role, roleId: pane.team.roleId };
}

/** The seats team `teamId` holds — but for `except`, a pane moving. */
export function seatsOnTeam(workspace: Workspace, teamId: string, except?: string): TeamSeat[] {
  return membersOf(workspace, teamId)
    .filter((member) => member.id !== except)
    .map(seatOf);
}
