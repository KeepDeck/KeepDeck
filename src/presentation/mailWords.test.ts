import { describe, expect, it } from "vitest";
import { sendRefusalWords } from "./mailWords";

describe("why a message was not sent, in words", () => {
  it("says the next step for where the sender stands: under the head, on a flat team, in a role the deck lost", () => {
    expect(sendRefusalWords({ kind: "not-yours-to-assign", sender: "reports" })).toBe(
      "only lead hands out work on a team — send a question or a note instead, or ask lead to assign it",
    );
    expect(sendRefusalWords({ kind: "not-yours-to-assign", sender: "peer" })).toBe("this team is flat: nobody assigns work here — say it as a question or a note");
    expect(sendRefusalWords({ kind: "not-yours-to-assign", sender: "unknown" })).toBe(
      "your role is not one this deck knows any more, so no work is handed out from it — send a question or a note instead, and ask your user to give you a role",
    );
  });

  it("says a message to oneself is not sent", () => {
    expect(sendRefusalWords({ kind: "self-addressed" })).toBe("a pane cannot send mail to itself");
  });
});
