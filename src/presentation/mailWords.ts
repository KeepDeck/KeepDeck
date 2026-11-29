/**
 * What the mail gate says to the agent whose message it would not take: the
 * gate hands over a code (`SendRefusal`), and this is the one place each is
 * worded — the honest next step for the sender.
 */
import { listed } from "../domain/listed";
import type { SendRefusal } from "../domain/mail";

export function sendRefusalWords(refusal: SendRefusal): string {
  switch (refusal.kind) {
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
