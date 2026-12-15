import { describe, expect, it } from "vitest";
import { personAsked } from "./landing";

describe("personAsked", () => {
  it("is the person's ask only when the person asked — not an agent's, nor a landing or a caller with none", () => {
    expect(personAsked("user")).toBe(true);
    for (const other of ["agent", null, undefined] as const) expect(personAsked(other)).toBe(false);
  });
});
