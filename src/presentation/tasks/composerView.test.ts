import { describe, expect, it } from "vitest";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import { canCreateMeasured, canSendMeasured } from "./composerView";

describe("composer and form validity as the board measured the text", () => {
  const fine: Measure = { kept: 3, cap: 4000, problem: null };
  const blank: Measure = { kept: 0, cap: 4000, problem: { kind: "blank", field: "comment" } };

  it("a comment may be sent once measured with no problem, and nothing is in flight", () => {
    expect(canSendMeasured(fine, false)).toBe(true);
    expect(canSendMeasured(fine, true)).toBe(false);
    expect(canSendMeasured(blank, false)).toBe(false);
    expect(canSendMeasured(null, false)).toBe(false);
  });

  it("a task may be made once its title and brief are both measured with no problem", () => {
    expect(canCreateMeasured(fine, fine)).toBe(true);
    expect(canCreateMeasured(blank, fine)).toBe(false);
    expect(canCreateMeasured(fine, blank)).toBe(false);
    expect(canCreateMeasured(null, fine)).toBe(false);
    expect(canCreateMeasured(fine, null)).toBe(false);
  });
});
