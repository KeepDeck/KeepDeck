/**
 * The page still reads a member's seat itself — mail, the briefing, the
 * board's caller — while the rules that judge a team are Rust's. Its reading
 * is held to Rust's on the examples Rust writes beside its exported types,
 * so the two cannot drift apart unseen.
 */
import { afterEach, describe, expect, expectTypeOf, it } from "vitest";
import { configureRoleCatalog, grantsOfSeat, roleOfSeat, seatLeads, type RolePower } from "../domain/mail";
import type { Capability } from "../ipc/generated/roles/Capability";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import { seatCatalog, seatExamples, seatHead } from "../ipc/generated/roles/seatExamples";

describe("the page's reading of a seat", () => {
  afterEach(() => configureRoleCatalog(shipped.roles, shipped.head));

  it("is the one Rust reads, seat by seat", () => {
    configureRoleCatalog(seatCatalog, seatHead);
    for (const example of seatExamples) {
      const read = { seat: example.seat, role: roleOfSeat(example.seat)?.role.id ?? null, leads: seatLeads(example.seat), grants: grantsOfSeat(example.seat) };
      expect(read).toEqual(example);
    }
  });

  it("names the powers Rust grants, every one and no other", () => {
    // Both ways, at compile time: a power Rust adds breaks the install as
    // well, but one Rust drops would linger here, accepted, unread.
    expectTypeOf<RolePower>().toEqualTypeOf<Capability>();
  });

  it("reads the head at the address the catalog it came with names", () => {
    expect(shipped.head).toBe(seatHead);
    // Read off what the catalog said, never spelled on the page.
    configureRoleCatalog(shipped.roles, "top");
    expect(roleOfSeat({ address: "top", roleId: "lead" })?.role.id).toBe("lead");
    expect(roleOfSeat({ address: "lead", roleId: null })).toBeNull();
  });
});
