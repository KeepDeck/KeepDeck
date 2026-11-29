import { describe, expect, it } from "vitest";
import { headAddress, holdersOf, leadRole, listed, roleById, seatMay } from "./roles";

// What the built-in roles say and how they stand is the catalog's, tested in
// `keepdeck-roles` (builtin.rs); these tests read the shipped catalog it
// writes, as every reader on the page does. How a seat reads is held to
// Rust's own reading of it (`src/app/roleAddresses.test.ts`).
describe("the role catalog", () => {
  it("answers to a name however it was typed, and refuses one it lacks", () => {
    expect(roleById("  LEAD ")).toBe(leadRole());
    expect(roleById("architect")).toBeUndefined();
    expect(roleById("")).toBeUndefined();
  });

  it("names the head's address it came with", () => {
    expect(headAddress()).toBe("lead");
  });
});

describe("who on a team holds a power", () => {
  const at = (address: string, roleId: string | null = null) => ({ address, roleId });

  it("names, in their order, the seats whose roles grant it, and no seat the catalog cannot account for", () => {
    const team = [at("impl-1"), at("lead"), at("peer-2"), at("lead", "gone"), at("")];
    expect(holdersOf(team, "assignWork")).toEqual(["lead"]);
    expect(holdersOf(team, "manageBoard")).toEqual(["lead", "peer-2"]);
    expect(holdersOf([], "assignWork")).toEqual([]);
    expect(seatMay(at("impl-1"), "manageBoard")).toBe(false);
  });

  it("lists them as a sentence names them", () => {
    expect(listed([], "or")).toBe("");
    expect(listed(["lead"], "or")).toBe("lead");
    expect(listed(["lead", "pm-1"], "or")).toBe("lead or pm-1");
    expect(listed(["lead", "pm-1", "docs-2"], "and")).toBe("lead, pm-1 and docs-2");
  });
});
