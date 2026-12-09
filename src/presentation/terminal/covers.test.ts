import { describe, expect, it } from "vitest";
import { blurOf } from "./covers";

describe("blurOf — the blur the terminals show under the scrims", () => {
  it("is sharp while no scrim shows", () => {
    expect(blurOf([])).toBe(0);
  });

  it("is the radius the one scrim shown blurs the page by", () => {
    // Each scrim computes both its declarations, the same.
    expect(blurOf(["blur(2px)", "blur(2px)"])).toBe(2);
    expect(blurOf(["blur(0.5px)"])).toBe(0.5);
    // Among other filters, and in a WebKit that computes no standard one.
    expect(blurOf(["saturate(1.2) blur(3px)", ""])).toBe(3);
  });

  it("is the largest radius of two scrims shown: one radius for every terminal", () => {
    expect(blurOf(["blur(2px)", "blur(6px)"])).toBe(6);
    expect(blurOf(["blur(6px)", "blur(2px)"])).toBe(6);
  });

  it("reads a scrim that blurs by no length as no blur", () => {
    expect(blurOf(["none"])).toBe(0);
    expect(blurOf([""])).toBe(0);
    expect(blurOf(["blur(var(--kd-scrim-blur))"])).toBe(0);
    expect(blurOf(["saturate(2)"])).toBe(0);
    expect(blurOf(["none", "blur(3px)"])).toBe(3);
  });
});
