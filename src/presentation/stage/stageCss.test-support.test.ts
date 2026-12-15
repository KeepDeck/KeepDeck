import { describe, expect, it } from "vitest";
import { cssPx } from "./stageCss.test-support";

/** The grid's properties the values read. */
const LINES: Record<string, string> = {
  "--kd-y2": "calc(0.5 * 100% + -6px)",
  "--kd-y4": "calc(0.25 * 100% + -6px + 0.5 * (var(--kd-y5) - calc(0.5 * 100% + -6px)))",
  "--kd-y5": "calc(0.5 * 100% + 34px)",
};
const line = (name: string) => LINES[name];

describe("cssPx — the stage's CSS as a browser resolves it", () => {
  it("reads a line as its share of the box and its px", () => {
    expect(cssPx("calc(0.5 * 100% + -6px)", line, 470)).toBe(229);
  });

  it("reads a side off the lines it names, less another line and its px", () => {
    expect(cssPx("calc(var(--kd-y2) + 6px)", line, 470)).toBe(235);
    expect(cssPx("calc(var(--kd-y2) + 0px - var(--kd-y2) - -6px)", line, 470)).toBe(6);
  });

  it("reads a line riding another by a share of how far that one went", () => {
    // y5 is 40 px past where y2 stood: y4, half way, 20 px past its own.
    expect(cssPx("calc(var(--kd-y4) + 0px)", line, 470)).toBe(131.5);
  });

  it("reads no CSS a browser would not: a length times a length, a sign with no space, a number for a length, a line it has not", () => {
    expect(() => cssPx("calc(2px * 3px)", line, 470)).toThrow();
    expect(() => cssPx("calc(1px +2px)", line, 470)).toThrow();
    expect(() => cssPx("calc(1px+ 2px)", line, 470)).toThrow();
    expect(() => cssPx("calc(2 * 3)", line, 470)).toThrow();
    expect(() => cssPx("calc(var(--kd-y9) + 0px)", line, 470)).toThrow();
    expect(() => cssPx("calc(1px + 2px", line, 470)).toThrow();
  });
});
