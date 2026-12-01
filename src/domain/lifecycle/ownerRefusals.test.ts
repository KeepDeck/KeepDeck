import { describe, expect, it } from "vitest";
import { ownerRefusalOf, roleRefused, type OwnerRefusal } from "./ownerRefusals";

const EVERY: OwnerRefusal[] = [
  { kind: "gone", what: "workspace" },
  { kind: "unreadable", what: "team" },
  { kind: "notTaken", what: "move" },
  { kind: "teamFull" },
  { kind: "role", why: "misfit", role: "lead", open: ["impl-1"] },
  { kind: "role", why: "misfit", role: "impl-1", open: [], problem: { kind: "twoHeads" } },
  { kind: "role", why: "misfit", role: "impl-1", problem: { kind: "repeated", address: "impl-1" } },
  { kind: "role", why: "misfit", role: "impl-1", problem: { kind: "unknown", name: "chief" } },
  { kind: "role", why: "misfit", role: "impl-1", problem: { kind: "mixed" } },
  { kind: "role", why: "misfit", role: "impl-1", problem: { kind: "leaderless" } },
  { kind: "role", why: "missing", role: "" },
  { kind: "sessionHeld" },
  { kind: "noBranch" },
  { kind: "wrongOwner", command: "addTeam" },
  { kind: "notAsked" },
  { kind: "failed" },
  { kind: "unknown" },
];

describe("ownerRefusalOf", () => {
  it("reads back every kind an owner gives, as the machine carried it", () => {
    for (const refusal of EVERY) {
      expect(ownerRefusalOf(JSON.parse(JSON.stringify(refusal)))).toEqual(refusal);
    }
  });

  it("reads anything else as unknown, never as a guess", () => {
    const malformed: unknown[] = [
      "the role lead is taken",
      null,
      42,
      {},
      { kind: "gone", what: "pane" },
      { kind: "notTaken", what: "workspace" },
      { kind: "role", why: "rude", role: "lead" },
      { kind: "role", why: "taken" },
      { kind: "role", why: "taken", role: "lead", open: "impl-1" },
      { kind: "role", why: "taken", role: "lead", open: [1] },
      { kind: "wrongOwner" },
      { kind: "someday" },
    ];
    for (const why of malformed) expect(ownerRefusalOf(why)).toEqual({ kind: "unknown" });
  });

  it("reads a misfit's cause only for a misfit, and keeps the misfit when its cause is one it cannot read", () => {
    // An entry journaled before causes were kept, or by a build that knows
    // another cause, still says the misfit — only without why.
    const misfit = { kind: "role", why: "misfit", role: "impl-1" } as const;
    for (const problem of [undefined, { kind: "someday" }, { kind: "unknown" }, { kind: "repeated", address: 1 }, "mixed"]) {
      expect(ownerRefusalOf({ ...misfit, problem }), JSON.stringify(problem)).toEqual(misfit);
    }
    expect(ownerRefusalOf({ kind: "role", why: "taken", role: "lead", problem: { kind: "mixed" } })).toEqual({ kind: "role", why: "taken", role: "lead" });
  });
});

describe("roleRefused", () => {
  it("carries the role rule's no whole: why, the role, and the roles still open", () => {
    expect(roleRefused("taken", "lead", ["impl-1", "impl-2"])).toEqual({
      kind: "role",
      why: "taken",
      role: "lead",
      open: ["impl-1", "impl-2"],
    });
    expect(roleRefused("misfit", "impl-1", [], { kind: "leaderless" })).toEqual({ kind: "role", why: "misfit", role: "impl-1", open: [], problem: { kind: "leaderless" } });
  });
});
