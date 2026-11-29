import { describe, expect, it } from "vitest";
import type { Asked } from "../ipc/generated/roles/Asked";
import type { Fault } from "../ipc/generated/roles/Fault";
import type { Refusal } from "../ipc/generated/roles/Refusal";
import { idProblemWords, roleAskedWords, roleProblemWords, roleRefusalWords, textProblemWords } from "./roleCatalogWords";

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
  { kind: "badTexts", code: "noLabel" },
  { kind: "badTexts", code: "noSummary" },
  { kind: "badTexts", code: "blankCharter" },
];

const REFUSALS: Refusal[] = [
  { kind: "folderUnreadable" },
  { kind: "badId", code: "numberedTail" },
  { kind: "taken" },
  { kind: "noSuchRole" },
  { kind: "otherSpelling", code: { file: "Lead" } },
  { kind: "builtInShape" },
  { kind: "badTexts", code: "noLabel" },
  { kind: "writeFailed", code: { detail: "disk full" } },
];

describe("roleCatalogWords", () => {
  it("words every fault of a file, each its own sentence, naming the file", () => {
    const said = FAULTS.map((fault) => roleProblemWords({ kind: "unreadable", id: "docs", fault }, () => false));
    expect(new Set(said).size).toBe(FAULTS.length);
    for (const line of said) expect(line).toMatch(/^docs: \S/);
  });

  it("says a built-in's file that briefs nobody leaves the shipped texts", () => {
    const fault: Fault = { kind: "unparsed", code: "notJson" };
    expect(roleProblemWords({ kind: "unreadable", id: "lead", fault }, (id) => id === "lead")).toBe(
      "lead: the file is not valid JSON — using the built-in texts",
    );
    expect(roleProblemWords({ kind: "unreadable", id: "docs", fault }, (id) => id === "lead")).not.toContain("built-in");
  });

  it("words what the folder could not do, with what it said", () => {
    expect(roleProblemWords({ kind: "folderUnreadable", detail: "denied" }, () => false)).toContain("could not be read (denied)");
    expect(roleProblemWords({ kind: "notReadBack" }, () => false)).toContain("could not be re-read");
    expect(roleProblemWords({ kind: "shapeIgnored", id: "lead" }, () => true)).toMatch(/^lead: repeatable and standing/);
  });

  it("words every refusal, each its own sentence, with its data", () => {
    const said = REFUSALS.map(roleRefusalWords);
    expect(new Set(said).size).toBe(REFUSALS.length);
    expect(roleRefusalWords({ kind: "otherSpelling", code: { file: "Lead" } })).toContain('"Lead"');
    expect(roleRefusalWords({ kind: "writeFailed", code: { detail: "disk full" } })).toContain("disk full");
  });

  it("words a refused id and texts as the file would be", () => {
    expect(roleRefusalWords({ kind: "badId", code: "reserved" })).toBe(idProblemWords("reserved"));
    expect(roleRefusalWords({ kind: "badTexts", code: "blankCharter" })).toBe(textProblemWords("blankCharter"));
  });

  it("says nothing for a change that was done, and something for every other answer", () => {
    expect(roleAskedWords({ kind: "done" })).toBeNull();
    const others: Asked[] = [{ kind: "refused", refusal: { kind: "taken" } }, { kind: "notSent" }, { kind: "unanswered" }];
    const said = others.map(roleAskedWords);
    expect(said.every((line) => typeof line === "string" && line.length > 0)).toBe(true);
    expect(new Set(said).size).toBe(others.length);
  });
});
