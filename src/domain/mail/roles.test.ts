import { describe, expect, it } from "vitest";
import {
  isLeadAddress,
  leadRole,
  mintRoleAddress,
  parseRoleAddress,
  roleAddress,
  roleById,
} from "./roles";
import { present } from "@keepdeck/plugin-api/testing";

// What the built-in roles say and how they stand is the catalog's, tested in
// `keepdeck-roles` (builtin.rs); these tests read the shipped catalog it
// writes, as every reader on the page does.
describe("the role catalog", () => {
  it("answers to a name however it was typed, and refuses one it lacks", () => {
    expect(roleById("  LEAD ")).toBe(leadRole());
    expect(roleById("architect")).toBeUndefined();
    expect(roleById("")).toBeUndefined();
  });
});

describe("addresses", () => {
  const impl = present(roleById("impl"), "the impl role");

  it("numbers a repeatable role and leaves a singleton alone", () => {
    expect(roleAddress(leadRole(), 1)).toBe("lead");
    expect(roleAddress(impl, 2)).toBe("impl-2");
  });

  it("reads a role back out of the address, which is all that is stored", () => {
    expect(parseRoleAddress("lead")).toEqual({ role: leadRole(), ordinal: 1 });
    expect(parseRoleAddress("impl-2")).toEqual({ role: impl, ordinal: 2 });
    expect(parseRoleAddress(" IMPL-2 ")).toEqual({ role: impl, ordinal: 2 });
  });

  it("refuses an address the catalog cannot account for", () => {
    // A role that was removed, or a name typed before the catalog existed.
    expect(parseRoleAddress("architect-1")).toBeNull();
    expect(parseRoleAddress("impl-")).toBeNull();
    expect(parseRoleAddress("")).toBeNull();
    // A singleton takes no number: `lead-2` is not a second lead, it is
    // nothing, and reading it as one would put two answers on a team.
    expect(parseRoleAddress("lead-2")).toBeNull();
    // And a repeatable role always carries one. `reviewer` as a synonym for
    // `reviewer-1` would give one member two spellings, and addressing
    // compares strings — a teammate told the other one writes to nobody.
    expect(parseRoleAddress("impl")).toBeNull();
  });

  it("only counts a TRAILING number, so a role id may hold a dash of its own", () => {
    // The catalog has none today; a custom `code-reviewer` will, and the
    // parse must not split it into `code` holding `reviewer-2`.
    expect(parseRoleAddress("impl-2-3")).toBeNull();
  });
});

describe("mintRoleAddress", () => {
  const impl = present(roleById("impl"), "the impl role");

  it("takes the first free number, not the next one after the highest", () => {
    // impl-1 left; the team is impl-2 alone. Reusing the gap keeps the
    // addresses a person reads short and predictable.
    expect(mintRoleAddress(impl, ["impl-2"])).toBe("impl-1");
    expect(mintRoleAddress(impl, ["impl-1", "impl-2"])).toBe("impl-3");
    expect(mintRoleAddress(impl, [])).toBe("impl-1");
  });

  it("ignores case and stray spacing in what is already held", () => {
    expect(mintRoleAddress(impl, [" IMPL-1 "])).toBe("impl-2");
  });

  it("refuses a second holder of a singleton rather than minting lead-2", () => {
    expect(mintRoleAddress(leadRole(), [])).toBe("lead");
    expect(mintRoleAddress(leadRole(), ["lead"])).toBeNull();
  });
});

describe("isLeadAddress", () => {
  it("answers for the address alone, so no rule has to spell the name", () => {
    expect(isLeadAddress("lead")).toBe(true);
    expect(isLeadAddress("impl-1")).toBe(false);
    expect(isLeadAddress("architect")).toBe(false);
    expect(isLeadAddress(undefined)).toBe(false);
  });
});
