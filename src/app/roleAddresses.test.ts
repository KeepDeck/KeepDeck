/**
 * The page still reads an address itself — mail, the briefing, the board's
 * caller — while the rules that judge a team are Rust's. Its reading is
 * held to Rust's on the examples Rust writes beside its exported types, so
 * the two cannot drift apart unseen.
 */
import { afterEach, describe, expect, it } from "vitest";
import { configureRoleCatalog, isLeadAddress, parseRoleAddress } from "../domain/mail";
import { addressCatalog, addressExamples } from "../ipc/generated/roles/addressExamples";
import { shipped } from "../ipc/generated/roles/catalogExamples";

describe("the page's reading of an address", () => {
  afterEach(() => configureRoleCatalog(shipped.roles));

  it("is the one Rust reads, address by address", () => {
    configureRoleCatalog(addressCatalog);
    for (const example of addressExamples) {
      const parsed = parseRoleAddress(example.address);
      const read = {
        address: example.address,
        role: parsed?.role.id ?? null,
        ordinal: parsed?.ordinal ?? null,
        leads: isLeadAddress(example.address),
      };
      expect(read).toEqual(example);
    }
  });
});
