import { describe, expect, it } from "vitest";
import type { RoleRefused } from "../ipc/generated/roles/RoleRefused";
import type { RosterProblem } from "../ipc/generated/roles/RosterProblem";
import { reassignRefusalWords, roleRefusalWords, rosterProblemWords } from "./rosterWords";

const REFUSED: RoleRefused[] = ["missing", "taken", "unknown", "misfit"];

const PROBLEMS: RosterProblem[] = [
  { kind: "repeated", address: "impl-1" },
  { kind: "unknown", address: "wizard-1" },
  { kind: "mixed" },
  { kind: "leaderless" },
];

describe("rosterWords", () => {
  it("words every refusal of a member, each its own sentence, naming the role asked", () => {
    const said = REFUSED.map((why) => roleRefusalWords(why, "impl-1"));
    expect(new Set(said).size).toBe(REFUSED.length);
    for (const why of ["taken", "unknown", "misfit"] as const) expect(roleRefusalWords(why, "impl-1")).toContain('"impl-1"');
  });

  it("says what the team is open to instead, or that nothing can join it", () => {
    expect(roleRefusalWords("taken", "lead", ["impl-1", "reviewer-1"])).toMatch(/; this team is open to impl-1, reviewer-1$/);
    expect(roleRefusalWords("unknown", "x", [])).toMatch(/; no role can join this team as its roster stands$/);
    expect(roleRefusalWords("missing", "")).not.toContain(";");
  });

  it("words every reason a roster is no team, each its own sentence, naming the address it is about", () => {
    const said = PROBLEMS.map(rosterProblemWords);
    expect(new Set(said).size).toBe(PROBLEMS.length);
    expect(rosterProblemWords({ kind: "repeated", address: "impl-1" })).toContain('"impl-1"');
    expect(rosterProblemWords({ kind: "unknown", address: "wizard-1" })).toContain('"wizard-1"');
    expect(rosterProblemWords({ kind: "leaderless" })).toContain("lead");
    expect(rosterProblemWords({ kind: "mixed" })).toContain("peer");
  });

  it("words why a member's role was not changed, naming the member and the teams", () => {
    expect(reassignRefusalWords({ kind: "gone" }, "impl-1", "api")).toBe('impl-1 is no longer on team "api"');
    expect(reassignRefusalWords({ kind: "elsewhere", team: "web", mine: "api" }, "lead@web", "web")).toBe(
      'lead@web is on team "web", not on "api" — a role is changed by the team that holds it',
    );
    expect(reassignRefusalWords({ kind: "roster", problem: { kind: "leaderless" } }, "lead", "api")).toBe(rosterProblemWords({ kind: "leaderless" }));
    expect(reassignRefusalWords({ kind: "notTaken" }, "impl-1", "api")).toContain("impl-1");
  });
});
