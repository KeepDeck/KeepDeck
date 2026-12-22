import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { AWARD_NAMES, awardIcon, awardName, awardTitle } from "./awardNames";
import { awardOf } from "./awards.testSupport";

/** The ids of all awards there are, as the core's own test has them. */
function idsOfTheCore(): string[] {
  const source = readFileSync(join(__dirname, "../../../crates/usage/impl/src/domain/awards/catalogue.rs"), "utf8");
  const list = present(/let on_disk = \[([^\]]*)\]/.exec(source), "the core's list of ids")[1];
  return [...list.matchAll(/"([a-zA-Z]+-\d+)"/g)].map(([, id]) => id);
}

describe("what an award is called", () => {
  it("is known of each one there is, and of no other", () => {
    const named = Object.entries(AWARD_NAMES).flatMap(([metric, steps]) => Object.keys(steps).map((threshold) => `${metric}-${threshold}`));
    expect(named.sort()).toEqual(idsOfTheCore().sort());
    expect(named).toHaveLength(59);
  });

  it("is a title and an icon, and says which time a top is won", () => {
    const top = awardOf("tokens", 2e10, { repeat: 2 });
    expect([awardTitle(top), awardName(top), awardIcon(top)]).toEqual(["Token Tycoon II", "Token Tycoon", "🏆"]);
    expect(awardTitle(awardOf("sessions", 1))).toBe("Hello, Agent");
  });
});
