/**
 * What the mail gate says to the agent whose message it would not take: the
 * gate hands over a code (`SendRefusal`), and this is the one place each is
 * worded — the honest next step for where the sender stands.
 */
import { headAddress, type SendRefusal } from "../domain/mail";

export function sendRefusalWords(refusal: SendRefusal): string {
  switch (refusal.kind) {
    case "self-addressed":
      return "a pane cannot send mail to itself";
    case "not-yours-to-assign":
      // The next step differs by where the sender stands: a peer's team has
      // nobody who assigns at all, a seat whose role the catalog lost has
      // only its user to ask, and a working role has its head.
      switch (refusal.sender) {
        case "peer":
          return "this team is flat: nobody assigns work here — say it as a question or a note";
        case "unknown":
          return "your role is not one this deck knows any more, so no work is handed out from it — send a question or a note instead, and ask your user to give you a role";
        case "reports":
          return `only ${headAddress()} hands out work on a team — send a question or a note instead, or ask ${headAddress()} to assign it`;
      }
  }
}
