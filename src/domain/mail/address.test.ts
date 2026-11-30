import { describe, expect, it } from "vitest";
import { formatAddress } from "./address";

describe("mail address grammar", () => {
  it("writes the team's id, never its name", () => {
    // A name changes on a rename; the id is what a reply can rely on.
    expect(formatAddress("impl-1", { id: "team-3f9a1c20" })).toBe("impl-1@team-3f9a1c20");
  });
});
