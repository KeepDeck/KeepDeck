/**
 * A team as the role catalog's judges are handed it: the seats its members
 * hold. Who may join it, at which seat, and what a role change comes to are
 * the catalog's, in Rust (`keepdeck-roles`'s roster functions, asked through
 * the role doors) — the page reads the deck and hands over these facts, and
 * decides nothing.
 */
import { membersOf, type Workspace } from "../deck";
import type { TeamSeat } from "./roles";

/** Why a member's role was not changed: the member or the one asking is
 * gone; the member is on another team than the one asking (`team`, and
 * `mine`, by name); the role catalog refused the seat — its `Refusal` — or
 * the one asking, by its powers — its `Power` — both of which the domain
 * carries without reading; or the deck did not take the write. */
export type ReassignRefusal<Refusal, Power> =
  | { kind: "gone" }
  | { kind: "elsewhere"; team: string; mine: string }
  | { kind: "refused"; refusal: Refusal }
  | { kind: "power"; refusal: Power }
  | { kind: "busy" }
  | { kind: "selfBusy" }
  | { kind: "launchFailed" }
  | { kind: "unknown" }
  | { kind: "notTaken" };

/** The seat `pane` holds on its team. */
export function seatOf(pane: { team: { role: string; roleId: string | null } }): TeamSeat {
  return { address: pane.team.role, roleId: pane.team.roleId };
}

/** The seats every pane on the deck holds, in every workspace — an archived
 * one's too, whose panes a restore brings back: the roles an agent may not
 * make again while their holders stand. */
export function seatsOnDeck(workspaces: readonly Pick<Workspace, "panes">[]): TeamSeat[] {
  return workspaces.flatMap((workspace) => workspace.panes.map(seatOf));
}

/** The seats team `teamId` holds — but for `except`, a pane moving. */
export function seatsOnTeam(workspace: Workspace, teamId: string, except?: string): TeamSeat[] {
  return membersOf(workspace, teamId)
    .filter((member) => member.id !== except)
    .map(seatOf);
}
