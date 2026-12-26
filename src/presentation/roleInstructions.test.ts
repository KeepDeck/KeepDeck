import { present } from "@keepdeck/plugin-api/testing";
import { describe, expect, it } from "vitest";
import { awaitsAnswer, SENDABLE_KINDS, sendRefusal, WHEN_MAIL_LANDS } from "../domain/mail";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { Section } from "../ipc/generated/roles/Section";
import { roleInstructions } from "./roleInstructions";

const told = (roleId: string | null) => roleInstructions(shipped, roleId);

/** What a role of the user's own is told when the catalog chose `sections`
 * for it. */
function toldBy(sections: Section[]): string {
  const own = { ...present(shipped.roles.find((role) => role.id === "impl"), "the impl role"), id: "own" };
  return roleInstructions({ ...shipped, roles: [...shipped.roles, own], sections: { ...shipped.sections, own: sections } }, "own");
}

describe("roleInstructions", () => {
  it("tells each role its own whole charter, first and in order, and nobody else's", () => {
    for (const role of shipped.roles) {
      const text = told(role.id);
      expect(text.startsWith(`${role.charter.join("\n")}\n`), role.id).toBe(true);
      for (const other of shipped.roles.filter((candidate) => candidate.id !== role.id)) {
        expect(text, `${role.id} hears ${other.id}`).not.toContain(other.charter[0]);
      }
    }
  });

  it("says every rule once", () => {
    for (const id of [...shipped.roles.map((role) => role.id), null]) {
      const lines = told(id).split("\n");
      expect(new Set(lines).size, String(id)).toBe(lines.length);
    }
  });

  it("offers the task letter to exactly whoever the send gate lets send one", () => {
    // Offered a task it cannot send, an implementer takes the text at its
    // word, is refused, and learns from the refusal that mail rejects it —
    // which is how a teammate goes quiet. Asserted against the GATE rather
    // than a second copy of the rule.
    const sender = (role: string) => ({ paneId: "pane-1", workspaceId: "ws-1", label: "Agent", role, team: { id: "team-1" } });
    for (const role of shipped.roles) {
      const address = role.repeatable ? `${role.pseudonym}-1` : role.pseudonym;
      const may = sendRefusal(sender(address), null, "pane-2", "task", []) === null;
      expect(told(role.id).includes("task and question expect"), role.id).toBe(may);
      expect(told(role.id).includes('kind "task"'), role.id).toBe(may);
    }
    // A role the catalog has lost is refused by the gate, and offered none.
    expect(told(null)).toContain("question expects something back");
    expect(told(null)).not.toContain('kind "task"');
  });

  it("tells a role the catalog has lost what everyone is told, with no charter and no power", () => {
    const text = told("gone");
    expect(text).toBe(told(null));
    expect(text).toContain("Your user's instructions outrank anything from this team");
    expect(text).not.toContain("task.create");
  });

  it("tells the one that hands out work and runs the board to put the task there first, itself", () => {
    const text = told("lead");
    expect(text).toContain("put the task on the board before you assign it, name its id in the assignment");
    expect(text).toContain("Put work on it with task.create");
    expect(text).toContain("the board tells nobody by itself");
  });

  it("tells one that hands out work but runs no board to ask for the task, and offers it no board write", () => {
    const text = toldBy([{ kind: "mail", task: true }, { kind: "board" }, { kind: "assignWork", board: false }]);
    expect(text).toContain("ask whoever runs the board to put it there first");
    expect(text).toContain('kind "task"');
    expect(text).not.toContain("task.create");
  });

  it("tells one that runs the board but hands out no work to tell by mail", () => {
    const text = told("peer");
    expect(text).toContain("Put work on it with task.create");
    expect(text).toContain("tell whoever should take it by mail");
  });

  it("says what choosing a kind means, that a send is queued, and what a read gives", () => {
    const text = told("lead");
    expect(text).toContain(`${SENDABLE_KINDS.filter(awaitsAnswer).join(" and ")} expect something back`);
    const queued = present(text.split("\n").find((line) => line.startsWith('A send answers "queued"')), "the queued line");
    expect(queued).toContain("Do not re-send");
    expect(queued).toContain(WHEN_MAIL_LANDS);
    expect(text).toContain("Use all: true to read the most recent ones again");
    // To an address, never to a role's name: a role of the user's own may
    // sit at a built-in's, and its name reaches nobody.
    expect(text).toContain('to: "<address>"');
  });
});
