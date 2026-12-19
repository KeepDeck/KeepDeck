/**
 * What mail says to the agent whose message it would not take: the gate
 * hands over a code (`SendRefusal`), the roles domain another for an
 * address that names nobody (`Resolved`), and this is the one place each is
 * worded — the honest next step for the sender.
 */
import { listed } from "../domain/listed";
import type { SendRefusal } from "../domain/mail";
import type { Reachable } from "../ipc/generated/roles/Reachable";
import type { Resolved } from "../ipc/generated/roles/Resolved";

/** An address that names nobody, as the roles domain answers it. */
export type Unresolved = Exclude<Resolved, { kind: "found" }>;

/** The two forms an address takes, said wherever one was not understood. */
const ADDRESS_FORMS = "a teammate's address (impl-1), or another team's member as <address>@<team id> — workspace.list shows every team's id";

/** The seats that would be reached, as the sender types them. */
function reachable(open: readonly Reachable[]): string {
  return open.map((seat) => seat.shown).join(", ");
}

/** Why `to` names nobody, the team named by `teamName` — the page's own
 * reading of the deck, by the id the code carries. */
export function unresolvedWords(resolved: Unresolved, teamName: (id: string) => string): string {
  switch (resolved.kind) {
    case "noRoleHere":
      return resolved.open.length > 0
        ? `no "${resolved.address}" on your team — you can write to: ${reachable(resolved.open)}`
        : `no "${resolved.address}" on your team, and nobody else is on it`;
    case "noRoleOnTeam":
      return `no "${resolved.address}" on team "${teamName(resolved.team)}" — you can write to: ${reachable(resolved.open)}`;
    case "teamEmpty":
      return `nobody is on team "${teamName(resolved.team)}" yet`;
    case "noTeam":
      return `no team has the id "${resolved.given}" — a team is named by its id, never its name: ${ADDRESS_FORMS}`;
    case "notAnAddress":
      return `"${resolved.given}" is no address — write ${ADDRESS_FORMS}`;
    case "heldTwice":
      return `two members of team "${teamName(resolved.team)}" hold "${resolved.address}", so whom you mean cannot be told — ask your user to give one of them another address`;
  }
}

export function sendRefusalWords(refusal: SendRefusal): string {
  switch (refusal.kind) {
    case "mail-disabled":
      return "this terminal cannot receive KeepDeck mail while using a shared server";
    case "self-addressed":
      return "a pane cannot send mail to itself";
    case "not-yours-to-assign":
      // The next step is whoever on the team does hand out work — by its
      // address, as the role's powers decide it, never by a standing — or,
      // with nobody, the user; a seat whose role the catalog lost has only
      // its user to ask for one.
      if (refusal.sender === "unknown") {
        return "your role is not one this deck knows any more, so no work is handed out from it — send a question or a note instead, and ask your user to give you a role";
      }
      return refusal.assigners.length > 0
        ? `your role hands out no work — send a question or a note instead, or ask ${listed(refusal.assigners, "or")} to assign it`
        : "your role hands out no work, and nobody on this team does right now — send a question or a note instead, or ask your user";
  }
}
