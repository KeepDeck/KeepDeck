/**
 * The deck as the facts a mail address is resolved against: what the page
 * hands the roles domain's door, which decides who an address names. It
 * reads the deck and decides nothing — ids and seats, no team's name and no
 * pane's title, since neither names anyone.
 */
import { teamsOf, type Pane, type Workspace } from "../../domain/deck";
import { seatOf } from "../../domain/mail";
import type { AddressBook } from "../../ipc/generated/roles/AddressBook";
import type { Sender } from "../../ipc/generated/roles/Sender";

/** Every workspace's teams by id, and the seat each of its panes holds on
 * its team. */
export function addressBook(workspaces: readonly Workspace[]): AddressBook {
  return {
    workspaces: workspaces.map((workspace) => ({
      id: workspace.id,
      teams: teamsOf(workspace).map((team) => team.id),
      members: workspace.panes.map((pane) => ({ pane: pane.id, team: pane.team.teamId, seat: seatOf(pane) })),
    })),
  };
}

/** `pane`, in `workspace`, as the sender an address is read for. */
export function addressSender(workspace: Workspace, pane: Pane): Sender {
  return { pane: pane.id, team: pane.team.teamId, workspace: workspace.id };
}
