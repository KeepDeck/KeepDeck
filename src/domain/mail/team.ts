/**
 * Teams, as far as mail is concerned: how a pane's team reads.
 *
 * Who an address names is the roles domain's, in Rust (`address.rs`): an
 * address is a seat — `impl-1` on the sender's own team, `impl-1@<team id>`
 * on any — and nothing else names anyone. The page hands it the deck as
 * facts and words its answer; it reads no address itself.
 *
 * The team itself is the deck's object (`domain/deck/teams`): a pane holds
 * its id, the name lives on the team.
 */
import { teamOfPane, type Pane, type Workspace } from "../deck";

export { teamNameKey } from "../deck";

/** How a pane's team reads in the roster: the team's id and name, and the
 * pane's role. The id is what a caller hands back to `team.add`; the name
 * is what it says out loud. */
export function teamOf(workspace: Workspace, pane: Pane): { id: string; name: string; role: string } {
  const team = teamOfPane(workspace, pane);
  return { id: team.id, name: team.name, role: pane.team.role };
}
