import { describe, expect, it } from "vitest";
import { formatAddress } from "../../domain/mail";
import { mailAddressExamples } from "../../ipc/generated/roles/mailAddressExamples";

// The grammar is the roles domain's; mail's delivery still formats a sender
// on the page, and is held here to what Rust shows and reads.
describe("a mail address as the page shows it", () => {
  it("is the one Rust shows for a seat on a team — the address Rust reads", () => {
    expect(mailAddressExamples.length).toBeGreaterThan(0);
    for (const { address, team, formatted } of mailAddressExamples) expect(formatAddress(address, { id: team })).toBe(formatted);
  });
});
