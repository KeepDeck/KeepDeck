import { describe, expect, it } from "vitest";
import { configureRoleCatalog } from "../domain/mail";
import type { Asked } from "../ipc/generated/roles/Asked";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { Capability } from "../ipc/generated/roles/Capability";
import type { Fault } from "../ipc/generated/roles/Fault";
import type { FormFault } from "../ipc/generated/roles/FormFault";
import type { Refusal } from "../ipc/generated/roles/Refusal";
import type { IdProblem } from "../ipc/generated/roles/IdProblem";
import {
  CAPABILITY_WORDS,
  formFaultWords,
  idProblemWords,
  NEW_ROLE_LABEL_HINT,
  powerRefusalWords,
  roleAskedWords,
  roleProblemWords,
  roleRefusalWords,
  textProblemWords,
} from "./roleCatalogWords";

const FAULTS: Fault[] = [
  { kind: "unparsed", code: "notText" },
  { kind: "unparsed", code: "notJson" },
  { kind: "unparsed", code: "notObject" },
  { kind: "badId", code: "notAnAddress" },
  { kind: "badId", code: "tooLong" },
  { kind: "badId", code: "numberedTail" },
  { kind: "badId", code: "reserved" },
  { kind: "badRepeatable" },
  { kind: "badStanding" },
  { kind: "repeatableHead" },
  { kind: "badImplements" },
  { kind: "unknownPseudonym" },
  { kind: "implementsWithShape" },
  { kind: "badGrants" },
  { kind: "badTexts", code: "noLabel" },
  { kind: "badTexts", code: "noSummary" },
  { kind: "badTexts", code: "blankCharter" },
];

const REFUSALS: Refusal[] = [
  { kind: "folderUnreadable" },
  { kind: "badLabel" },
  { kind: "badId", code: "numberedTail" },
  { kind: "taken" },
  { kind: "noSuchRole" },
  { kind: "otherSpelling", code: { file: "Lead" } },
  { kind: "builtInShape" },
  { kind: "unknownPseudonym" },
  { kind: "badTexts", code: "noLabel" },
  { kind: "badSummary" },
  { kind: "writeFailed", code: { fault: { kind: "failed", detail: "disk full" } } },
  { kind: "power", code: { kind: "mayNot", power: "createRoles" } },
  { kind: "power", code: { kind: "beyondOwn", excess: ["spawnAgents"] } },
  { kind: "held" },
  { kind: "personOnly" },
];

describe("roleCatalogWords", () => {
  it("words every fault of a file, each its own sentence, naming the file", () => {
    const said = FAULTS.map((fault) => roleProblemWords({ kind: "unreadable", id: "docs", fault }));
    expect(new Set(said).size).toBe(FAULTS.length);
    for (const line of said) expect(line).toMatch(/^docs: \S/);
  });

  it("says a built-in's file that briefs nobody leaves the shipped texts, and no other file does", () => {
    const fault: Fault = { kind: "unparsed", code: "notJson" };
    expect(roleProblemWords({ kind: "builtInUnreadable", id: "lead", fault })).toBe("lead: the file is not valid JSON — using the built-in texts");
    expect(roleProblemWords({ kind: "unreadable", id: "docs", fault })).toBe("docs: the file is not valid JSON");
  });

  it("words what the folder could not do, with what the system said or that it gave no answer", () => {
    expect(roleProblemWords({ kind: "folderUnreadable", fault: { kind: "failed", detail: "denied" } })).toContain("could not be read (the system said: denied)");
    expect(roleProblemWords({ kind: "folderUnreadable", fault: { kind: "noAnswer" } })).toContain("could not be read (it gave no answer)");
    expect(roleProblemWords({ kind: "catalogStopped" })).toContain("the role catalog stopped");
    expect(roleProblemWords({ kind: "notReadBack" })).toContain("could not be re-read");
    expect(roleProblemWords({ kind: "shapeIgnored", id: "lead" })).toMatch(/^lead: implements, repeatable, standing and grants/);
    expect(roleProblemWords({ kind: "coreIgnored", id: "docs" })).toMatch(/^docs: coreLines must be a whole number/);
  });

  it("words every refusal, each its own sentence, with its data", () => {
    const said = REFUSALS.map(roleRefusalWords);
    expect(new Set(said).size).toBe(REFUSALS.length);
    expect(roleRefusalWords({ kind: "otherSpelling", code: { file: "Lead" } })).toContain('"Lead"');
    expect(roleRefusalWords({ kind: "writeFailed", code: { fault: { kind: "failed", detail: "disk full" } } })).toContain("disk full");
    expect(roleRefusalWords({ kind: "writeFailed", code: { fault: { kind: "noAnswer" } } })).toContain("no answer");
  });

  it("names every power a file may grant, as the file spells it", () => {
    const said = roleProblemWords({ kind: "unreadable", id: "pm", fault: { kind: "badGrants" } });
    const every: Capability[] = ["assignWork", "manageRoster", "createRoles", "spawnAgents", "manageBoard"];
    for (const name of every) expect(said).toContain(`"${name}"`);
  });

  it("says a pseudonym no built-in has as one rule, for a file and for a form alike", () => {
    const said = roleRefusalWords({ kind: "unknownPseudonym" });
    expect(said).toBe("implements must name a built-in role — only a built-in's pseudonym is implemented, and a role of yours declares its own");
    expect(roleProblemWords({ kind: "unreadable", id: "stray", fault: { kind: "unknownPseudonym" } })).toBe(`stray: ${said}`);
  });

  it("says a power the asker's role does not grant by name, and what to drop when it asked for more than its own", () => {
    expect(powerRefusalWords({ kind: "mayNot", power: "createRoles" })).toBe("that takes a role that makes new roles, and yours does not");
    expect(powerRefusalWords({ kind: "beyondOwn", excess: ["spawnAgents"] })).toBe(
      "that would hand on more than your own role grants — a role that starts agents onto a team",
    );
    expect(powerRefusalWords({ kind: "beyondOwn", excess: ["assignWork", "spawnAgents", "manageBoard"] })).toBe(
      "that would hand on more than your own role grants — a role that hands out work as mail tasks, starts agents onto a team and manages the team's tasks",
    );
    // Every power is said as a file's hint says it: one table of words.
    const every: Capability[] = ["assignWork", "manageRoster", "createRoles", "spawnAgents", "manageBoard"];
    for (const power of every) expect(powerRefusalWords({ kind: "mayNot", power })).toContain(CAPABILITY_WORDS[power]);
    expect(new Set(every.map((power) => powerRefusalWords({ kind: "mayNot", power }))).size).toBe(every.length);
    expect(roleRefusalWords({ kind: "power", code: { kind: "mayNot", power: "createRoles" } })).toBe(powerRefusalWords({ kind: "mayNot", power: "createRoles" }));
  });

  it("words refused texts as the file would be, and a refused id as what the label made", () => {
    expect(roleRefusalWords({ kind: "badTexts", code: "blankCharter" })).toBe(textProblemWords("blankCharter"));
    // The person typed a label, never an id: each problem is said of the
    // label, and in other words than a file's name gets.
    const problems: IdProblem[] = ["notAnAddress", "tooLong", "numberedTail", "reserved"];
    const said = problems.map((code) => roleRefusalWords({ kind: "badId", code }));
    expect(new Set(said).size).toBe(problems.length);
    for (const [index, line] of said.entries()) {
      expect(line).toMatch(/label/);
      expect(line).not.toBe(idProblemWords(problems[index]));
    }
  });

  it("calls what a label makes the role's name, never its address — that is its pseudonym's", () => {
    // A head of one's own made under "Chief" is `chief` in the catalog and
    // sits at `lead`: every sentence about what the label makes says name.
    const problems: IdProblem[] = ["notAnAddress", "tooLong", "numberedTail", "reserved"];
    const said = [NEW_ROLE_LABEL_HINT, ...problems.map((code) => roleRefusalWords({ kind: "badId", code })), roleRefusalWords({ kind: "taken" }), roleRefusalWords({ kind: "held" })];
    for (const line of said) expect(line).not.toMatch(/address/i);
  });

  it("says the label grammar the same under the field and in a refusal", () => {
    const grammar = roleRefusalWords({ kind: "badLabel" });
    expect(grammar).toBe("a label is written in Latin letters, digits, spaces and hyphens");
    expect(NEW_ROLE_LABEL_HINT).toContain(grammar);
  });

  it("names no reserved word: the catalog's list is its own", () => {
    expect(idProblemWords("reserved")).not.toMatch(/\bpool\b|\buser\b|\bpane\b|\bkeepdeck\b/i);
    expect(roleRefusalWords({ kind: "badId", code: "reserved" })).not.toMatch(/\bpool\b|\buser\b|\bpane\b|\bkeepdeck\b/i);
  });

  it("words each fault of a command's arguments in the arguments' own names, with what was given", () => {
    const faults: FormFault[] = [{ kind: "bothPlaces" }, { kind: "unknownStanding", given: "leads" }, { kind: "unknownPower", name: "fly" }];
    const said = faults.map(formFaultWords);
    expect(new Set(said).size).toBe(faults.length);
    expect(formFaultWords({ kind: "bothPlaces" })).toMatch(/implements.*standing and repeatable/);
    // A head is made by implementing the head's pseudonym, not by a standing
    // — the head's address as the catalog says it.
    expect(formFaultWords({ kind: "unknownStanding", given: "leads" })).toMatch(/"leads".*"reports" \(.*\) or "peer" \(.*\).*implements "lead"/);
    configureRoleCatalog(shipped.roles, "top");
    try {
      expect(formFaultWords({ kind: "unknownStanding", given: "leads" })).toContain('implements "top"');
    } finally {
      configureRoleCatalog(shipped.roles, shipped.head);
    }
    const unknown = formFaultWords({ kind: "unknownPower", name: "fly" });
    expect(unknown).toContain('"fly"');
    const every: Capability[] = ["assignWork", "manageRoster", "createRoles", "spawnAgents", "manageBoard"];
    for (const name of every) expect(unknown).toContain(`"${name}"`);
  });

  it("says nothing for a change that was done, and something for every other answer", () => {
    expect(roleAskedWords({ kind: "done", id: "docs" })).toBeNull();
    const others: Asked[] = [{ kind: "refused", refusal: { kind: "taken" } }, { kind: "notSent" }, { kind: "unanswered" }];
    const said = others.map(roleAskedWords);
    expect(said.every((line) => typeof line === "string" && line.length > 0)).toBe(true);
    expect(new Set(said).size).toBe(others.length);
    // A wait that ran out is not a catalog that stopped.
    expect(roleAskedWords({ kind: "unanswered" })).toMatch(/not answered in time, or stopped/);
  });
});
