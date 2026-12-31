import { describe, expect, it } from "vitest";
import type { RoleRefused } from "../ipc/generated/roles/RoleRefused";
import type { RosterProblem } from "../ipc/generated/roles/RosterProblem";
import type { SpawnRefusal } from "../ipc/generated/roles/SpawnRefusal";
import { powerRefusalWords } from "./roleCatalogWords";
import { reassignRefusalWords, roleRefusalOf, roleRefusalWords, rosterProblemWords, spawnRefusalWords } from "./rosterWords";

const REFUSED: RoleRefused["kind"][] = ["missing", "taken", "unknown", "misfit"];

const PROBLEMS: RosterProblem[] = [
  { kind: "twoHeads" },
  { kind: "repeated", address: "impl-1" },
  { kind: "unknown", name: "wizard-1" },
  { kind: "mixed" },
  { kind: "leaderless" },
];

describe("rosterWords", () => {
  it("words every refusal of a member, each its own sentence, naming the role asked", () => {
    const said = REFUSED.map((why) => roleRefusalWords(why, "impl-1"));
    expect(new Set(said).size).toBe(REFUSED.length);
    for (const why of ["taken", "unknown", "misfit"] as const) expect(roleRefusalWords(why, "impl-1")).toContain('"impl-1"');
  });

  it("says a misfit's cause when it is known, and the shape of a team when it is not", () => {
    const lost: RosterProblem = { kind: "unknown", name: "chief" };
    expect(roleRefusalWords("misfit", "impl-1", undefined, lost)).toBe(`role "impl-1" does not fit that team — ${rosterProblemWords(lost)}`);
    // A head, not the built-in: the role on the head's place may be the
    // person's own.
    expect(roleRefusalWords("misfit", "impl-1")).toContain("a team is led (one head, the working roles under it) or flat (peers only)");
  });

  it("says what the team is open to instead, or that nothing can join it", () => {
    expect(roleRefusalWords("taken", "lead", ["impl-1", "reviewer-1"])).toMatch(/; this team is open to impl-1, reviewer-1$/);
    expect(roleRefusalWords("unknown", "x", [])).toMatch(/; no role can join this team as its roster stands$/);
    expect(roleRefusalWords("missing", "")).not.toContain(";");
  });

  it("words the catalog's refusal as it comes: its code, its cause, and what the team is open to", () => {
    const problem: RosterProblem = { kind: "leaderless" };
    const said = roleRefusalOf({ why: { kind: "misfit", problem }, address: "impl-1", open: [{ role: "lead", address: "lead" }] });
    expect(said).toBe(roleRefusalWords("misfit", "impl-1", ["lead"], problem));
  });

  it("words every reason a roster is no team, each its own sentence, naming what it is about", () => {
    const said = PROBLEMS.map(rosterProblemWords);
    expect(new Set(said).size).toBe(PROBLEMS.length);
    expect(rosterProblemWords({ kind: "twoHeads" })).toContain("one head");
    expect(rosterProblemWords({ kind: "repeated", address: "impl-1" })).toContain('"impl-1"');
    expect(rosterProblemWords({ kind: "unknown", name: "wizard-1" })).toContain('"wizard-1"');
    expect(rosterProblemWords({ kind: "leaderless" })).toContain("lead");
    expect(rosterProblemWords({ kind: "mixed" })).toContain("peer");
  });

  it("words why a member's role was not changed, naming the member and the teams", () => {
    expect(reassignRefusalWords({ kind: "gone" }, "impl-1", "api")).toBe('impl-1 is no longer on team "api"');
    expect(reassignRefusalWords({ kind: "elsewhere", team: "web", mine: "api" }, "lead@web", "web")).toBe(
      'lead@web is on team "web", not on "api" — a role is changed by the team that holds it',
    );
    const refusal = { why: { kind: "taken" as const }, address: "lead", open: [] };
    expect(reassignRefusalWords({ kind: "refused", refusal }, "impl-1", "api")).toBe(roleRefusalOf(refusal));
    expect(reassignRefusalWords({ kind: "notTaken" }, "impl-1", "api")).toContain("impl-1");
    // The caller's powers, in their own words.
    const power = { kind: "mayNot", power: "manageRoster" } as const;
    expect(reassignRefusalWords({ kind: "power", refusal: power }, "impl-1", "api")).toBe(powerRefusalWords(power));
  });

  it("says why an agent may not start one: its powers in their own words, a team not its own, a role standing elsewhere", () => {
    const power = { kind: "mayNot", power: "manageAgents" } as const;
    expect(spawnRefusalWords({ kind: "power", refusal: power })).toBe(powerRefusalWords(power));
    expect(spawnRefusalWords({ kind: "otherTeam" })).toBe("an agent adds agents to its own team only");
    expect(spawnRefusalWords({ kind: "otherStanding", own: "reports", asked: "leads" })).toBe(
      "a role that does not lead starts only roles that stand as it does — yours works under the lead, and the one asked heads the team",
    );
    expect(spawnRefusalWords({ kind: "otherStanding", own: "peer", asked: "reports" })).toBe(
      "a role that does not lead starts only roles that stand as it does — yours works as a peer, and the one asked works under the lead",
    );
    const unknown = { why: { kind: "unknown" as const }, address: "wizard", open: [{ role: "impl", address: "impl-1" }] };
    expect(spawnRefusalWords({ kind: "refused", refusal: unknown })).toBe(roleRefusalOf(unknown));
    const every: SpawnRefusal[] = [
      { kind: "power", refusal: power },
      { kind: "power", refusal: { kind: "beyondOwn", excess: ["manageBoard"] } },
      { kind: "otherTeam" },
      { kind: "refused", refusal: unknown },
      { kind: "otherStanding", own: "reports", asked: "peer" },
      { kind: "otherStanding", own: "peer", asked: "leads" },
    ];
    expect(new Set(every.map(spawnRefusalWords)).size).toBe(every.length);
  });
});
