import { describe, expect, it } from "vitest";
import { shortSession } from "./statsNames";

describe("session names", () => {
  it("keeps the first eight characters of a long id, and a short id whole", () => {
    expect(shortSession("session-123456789")).toBe("session-…");
    expect(shortSession("123456789012")).toBe("123456789012");
    expect(shortSession("1234567890123")).toBe("12345678…");
    expect(shortSession("")).toBe("Unknown session");
  });
});
