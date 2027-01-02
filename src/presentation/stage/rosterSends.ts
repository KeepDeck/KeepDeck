/**
 * The deck's teams as the arrangement's machine is told them, and which of
 * them it is told again.
 *
 * The machine keeps a shape for every team of the deck — one not on the
 * stage, in an archived project, too — and reconciles it with the members
 * the page says the team has, in the deck's order, each with the seat it
 * holds (the door reads the lead off it). The page tells it the whole deck
 * once, then a team again whenever its members part from those it was told
 * last — as the surface sends a layout only when it differs from the one
 * sent (`sends()`, `terminal/surfaceLayout.ts`). A team told again with
 * nothing changed changes nothing: the machine's reconciling is idempotent.
 */
import { membersOf, teamsOf, type DeckState } from "../../domain/deck";
import { seatOf } from "../../domain/mail";
import type { PageMember } from "../../ipc/generated/arrangement/PageMember";
import type { PageRoster } from "../../ipc/generated/arrangement/PageRoster";

/** Every team of the deck — of every project, an archived one's too — with
 * its members in the deck's order, each with its seat. */
export function rostersOf(deck: Pick<DeckState, "projects">): PageRoster[] {
  return deck.projects.flatMap((project) =>
    teamsOf(project).map((team) => ({
      team: team.id,
      members: membersOf(project, team.id).map((pane) => ({ pane: pane.id, seat: seatOf(pane) })),
    })),
  );
}

/** `members` as one value: the same for the same members, seats and order. */
function membersKey(members: readonly PageMember[]): string {
  return JSON.stringify(members.map(({ pane, seat }) => [pane, seat.address, seat.roleId]));
}

/**
 * What the machine is told of `rosters`, those `sent` told last: each team
 * whose members part from the ones sent — a team not sent yet always does —
 * and each team sent that the deck no longer holds, with no members. Nothing
 * when nothing parted.
 */
export function rosterSends(rosters: readonly PageRoster[], sent: readonly PageRoster[]): PageRoster[] {
  const told = new Map(sent.map((roster) => [roster.team, membersKey(roster.members)]));
  const held = new Set(rosters.map((roster) => roster.team));
  const parted = rosters.filter((roster) => told.get(roster.team) !== membersKey(roster.members));
  const gone = sent.filter((roster) => !held.has(roster.team) && roster.members.length > 0).map(({ team }) => ({ team, members: [] }));
  return [...parted, ...gone];
}
