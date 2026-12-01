import { describe, expect, it } from "vitest";
import { listed } from "./listed";

describe("listed", () => {
  it("names none, one, two and more as a sentence names them", () => {
    expect(listed([], "or")).toBe("");
    expect(listed(["lead"], "or")).toBe("lead");
    expect(listed(["lead", "pm-1"], "or")).toBe("lead or pm-1");
    expect(listed(["lead", "pm-1", "docs-2"], "and")).toBe("lead, pm-1 and docs-2");
  });
});
