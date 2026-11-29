import { describe, expect, it } from "vitest";
import { headAddress, leadRole, roleById, seatLeads } from "./roles";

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

describe("seatLeads", () => {
  it("is false for a seat with no address", () => {
    expect(seatLeads({ address: "", roleId: null })).toBe(false);
  });
});
