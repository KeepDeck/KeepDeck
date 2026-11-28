import { describe, expect, it } from "vitest";
import { taggedAs } from "./codes";

describe("a code thrown across IPC", () => {
  const tags = { held: true, failed: true } as const;

  it("is told by its own tag among those its union names, and nothing else is taken for it", () => {
    expect(taggedAs({ kind: "held" }, "kind", tags)).toBe(true);
    expect(taggedAs({ kind: "failed", step: "lock" }, "kind", tags)).toBe(true);
    for (const other of [{ kind: "closing" }, { kind: "toString" }, { kind: "constructor" }, { code: "held" }, { kind: 1 }, "held", null, undefined, new Error("held")]) {
      expect([other, taggedAs(other, "kind", tags)]).toEqual([other, false]);
    }
    expect(taggedAs({ code: "held" }, "code", tags)).toBe(true);
  });
});
