import { describe, expect, it } from "vitest";
import { stillTaken } from "./teamActs";

describe("stillTaken — what a confirm counts and its door acts on", () => {
  it("keeps the named members the act still takes, in the act's order", () => {
    expect(stillTaken({ take: ["a", "b", "c"] }, ["c", "a", "x"])).toEqual(["a", "c"]);
  });

  it("never adds one it was not asked about, and drops one it no longer takes", () => {
    expect(stillTaken({ take: ["new"] }, ["a"])).toEqual([]);
    expect(stillTaken({ take: [] }, ["a", "b"])).toEqual([]);
  });
});
