import { describe, expect, it } from "vitest";
import { TASK_CAPS } from "../../domain/tasks";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import { canCreateMeasured, canCreateTask, canSendComment, canSendMeasured } from "./composerView";

describe("composer and form validity come from the domain", () => {
  it("a comment may be sent when the domain would accept it and nothing is in flight", () => {
    expect(canSendComment("  ", false)).toBe(false);
    expect(canSendComment("x", true)).toBe(false);
    expect(canSendComment("x", false)).toBe(true);
    expect(canSendComment("x".repeat(TASK_CAPS.commentMax + 1), false)).toBe(false);
  });

  it("a task may be created when the domain would accept its title and its brief", () => {
    expect(canCreateTask("", "")).toBe(false);
    expect(canCreateTask("  ", "")).toBe(false);
    expect(canCreateTask("x".repeat(TASK_CAPS.titleMax + 1), "")).toBe(false);
    expect(canCreateTask("Draft the skill", "")).toBe(true);
    // The brief has its own cap: past it, nothing is sent.
    expect(canCreateTask("Draft the skill", "x".repeat(TASK_CAPS.bodyMax + 1))).toBe(false);
    // Spaces round a title are not kept, so they do not count.
    expect(canCreateTask(`  ${"x".repeat(TASK_CAPS.titleMax)}  `, "")).toBe(true);
  });
});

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
