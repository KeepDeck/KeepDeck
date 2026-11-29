import { describe, expect, it } from "vitest";
import { sendRefusalWords } from "./mailWords";

describe("why a message was not sent, in words", () => {
  it("sends a sender refused a task to whoever on its team hands out work, by address", () => {
    expect(sendRefusalWords({ kind: "not-yours-to-assign", sender: "ungranted", assigners: ["lead"] })).toBe(
      "your role hands out no work — send a question or a note instead, or ask lead to assign it",
    );
    expect(sendRefusalWords({ kind: "not-yours-to-assign", sender: "ungranted", assigners: ["lead", "pm-1"] })).toContain("or ask lead or pm-1 to assign it");
  });

  it("sends it to its user when nobody on its team hands out work, or its own role is lost", () => {
    expect(sendRefusalWords({ kind: "not-yours-to-assign", sender: "ungranted", assigners: [] })).toBe(
      "your role hands out no work, and nobody on this team does right now — send a question or a note instead, or ask your user",
    );
    expect(sendRefusalWords({ kind: "not-yours-to-assign", sender: "unknown" })).toBe(
      "your role is not one this deck knows any more, so no work is handed out from it — send a question or a note instead, and ask your user to give you a role",
    );
  });

  it("says a message to oneself is not sent", () => {
    expect(sendRefusalWords({ kind: "self-addressed" })).toBe("a pane cannot send mail to itself");
  });
});
