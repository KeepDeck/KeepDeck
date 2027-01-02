/**
 * The deck as the facts a mail address is resolved against: what the page
 * hands the roles domain's door, which decides who an address names. It
 * reads the deck and decides nothing — ids and seats, no team's name and no
 * pane's title, since neither names anyone.
 */
import { teamsOf, type Pane, type Project } from "../../domain/deck";
import { seatOf } from "../../domain/mail";
import type { AddressBook } from "../../ipc/generated/roles/AddressBook";
import type { Sender } from "../../ipc/generated/roles/Sender";

/** Every project's teams by id, and the seat each of its panes holds on
 * its team. */
export function addressBook(projects: readonly Project[]): AddressBook {
  return {
    projects: projects.map((project) => ({
      id: project.id,
      teams: teamsOf(project).map((team) => team.id),
      members: project.panes.map((pane) => ({ pane: pane.id, team: pane.team.teamId, seat: seatOf(pane) })),
    })),
  };
}

/** `pane`, in `project`, as the sender an address is read for. */
export function addressSender(project: Project, pane: Pane): Sender {
  return { pane: pane.id, team: pane.team.teamId, project: project.id };
}
