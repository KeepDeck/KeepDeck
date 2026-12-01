import { describe, expect, it } from "vitest";
import { headingAt } from "./listHeading";

const heads = (item: string) => item.startsWith("#");

describe("headingAt", () => {
  const items = ["row", "#a", "a1", "a2", "#b", "b1"];

  it("is the nearest heading at or before the index", () => {
    expect([1, 2, 3, 4, 5].map((index) => headingAt(items, index, heads))).toEqual(["#a", "#a", "#a", "#b", "#b"]);
  });

  it("is nothing before the first heading, nor in an empty list", () => {
    expect(headingAt(items, 0, heads)).toBeNull();
    expect(headingAt([], 0, heads)).toBeNull();
  });

  it("reads an index past the end as the last item", () => {
    expect(headingAt(items, 99, heads)).toBe("#b");
  });
});
