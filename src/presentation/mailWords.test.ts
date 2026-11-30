import { describe, expect, it } from "vitest";
import { sendRefusalWords, unresolvedWords } from "./mailWords";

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

describe("why an address names nobody, in words", () => {
  const names: Record<string, string> = { "team-a": "api", "team-b": "web" };
  const teamName = (id: string) => names[id] ?? id;
  const seat = (address: string, team: string, shown: string) => ({ address, team, shown });

  it("lists the addresses that would reach the team, as the sender types them", () => {
    expect(unresolvedWords({ kind: "noRoleHere", address: "impl-9", team: "team-a", open: [seat("impl-1", "team-a", "impl-1")] }, teamName)).toBe(
      'no "impl-9" on your team — you can write to: impl-1',
    );
    expect(unresolvedWords({ kind: "noRoleHere", address: "impl-9", team: "team-a", open: [] }, teamName)).toBe('no "impl-9" on your team, and nobody else is on it');
    expect(unresolvedWords({ kind: "noRoleOnTeam", address: "impl-1", team: "team-b", open: [seat("lead", "team-b", "lead@team-b")] }, teamName)).toBe(
      'no "impl-1" on team "web" — you can write to: lead@team-b',
    );
    expect(unresolvedWords({ kind: "teamEmpty", team: "team-b" }, teamName)).toBe('nobody is on team "web" yet');
  });

  it("sends an agent that named a team by its name, or wrote no address, to the two forms and workspace.list", () => {
    const named = unresolvedWords({ kind: "noTeam", given: "web" }, teamName);
    expect(named).toContain('no team has the id "web"');
    expect(named).toContain("never its name");
    expect(named).toContain("workspace.list");
    const blank = unresolvedWords({ kind: "notAnAddress", given: "@web" }, teamName);
    expect(blank).toContain('"@web" is no address');
    expect(blank).toContain("<address>@<team id>");
  });

  it("refuses to guess between two members on one address, naming the team", () => {
    expect(unresolvedWords({ kind: "heldTwice", address: "impl-1", team: "team-a" }, teamName)).toContain('two members of team "api" hold "impl-1"');
  });
});
