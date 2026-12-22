import { describe, expect, it } from "vitest";
import { contextLevel, formatShare, formatPct, modelLabel, formatUsd, formatTokens } from "./format";

describe("contextLevel", () => {
  it("goes amber at 75 and red at 90", () => {
    expect(contextLevel(74)).toBe("ok");
    expect(contextLevel(75)).toBe("warn");
    expect(contextLevel(90)).toBe("critical");
  });
});

describe("formatShare", () => {
  it("rounds a share to a whole percent", () => {
    expect([formatShare(0), formatShare(0.2189), formatShare(0.685), formatShare(1)]).toEqual(["0%", "22%", "69%", "100%"]);
  });

  it("never rounds a sliver to nothing or a near-whole to everything", () => {
    expect([formatShare(0.0017), formatShare(0.0049), formatShare(0.005)]).toEqual(["<1%", "<1%", "1%"]);
    expect([formatShare(0.9949), formatShare(0.995), formatShare(0.9999)]).toEqual(["99%", ">99%", ">99%"]);
  });
});

describe("formatPct", () => {
  it("runs in the direction the user picked", () => {
    expect(formatPct(41.6, "used")).toBe("42%");
    expect(formatPct(41.6, "left")).toBe("58% left");
  });

  it("ceils used like the CLIs' own panels — never understates", () => {
    expect(formatPct(4.2, "used")).toBe("5%");
    expect(formatPct(4.2, "left")).toBe("95% left");
    expect(formatPct(100, "used")).toBe("100%");
  });
});

describe("formatUsd", () => {
  it("rounds before choosing the format, so the grouping boundary holds", () => {
    expect(formatUsd(999.99)).toBe("$999.99");
    expect(formatUsd(999.995)).toBe("$1,000"); // toFixed would say "1000.00"
    expect(formatUsd(1_000)).toBe("$1,000");
    expect(formatUsd(5258.27)).toBe("$5,258");
  });

  it("never renders a positive amount as free", () => {
    expect(formatUsd(0)).toBe("$0.00");
    expect(formatUsd(0.00004)).toBe("<$0.0001"); // toFixed(4) would say $0.0000
    expect(formatUsd(0.0004)).toBe("$0.0004");
    expect(formatUsd(0.25, { approx: true })).toBe("≈$0.25");
  });
});

describe("modelLabel", () => {
  it("names a model by the catalogue, else by its key, else as unknown", () => {
    expect(modelLabel("anthropic/claude-opus-5-5", "Claude Opus 5.5")).toBe("Claude Opus 5.5");
    expect(modelLabel("kimi/k3")).toBe("kimi/k3");
    expect(modelLabel("", "")).toBe("Unknown model");
    expect(modelLabel(undefined)).toBe("Unknown model");
  });
});

describe("formatTokens", () => {
  it("keeps sub-thousand counts exact", () => {
    expect(formatTokens(0)).toBe("0");
    expect(formatTokens(812)).toBe("812");
    expect(formatTokens(999)).toBe("999");
    expect(formatTokens(1499.6)).toBe("1.5k"); // rounds at the thousands scale
  });

  it("abbreviates thousands and millions, dropping a whole-number decimal", () => {
    expect(formatTokens(1000)).toBe("1k");
    expect(formatTokens(1500)).toBe("1.5k");
    expect(formatTokens(15_500)).toBe("15.5k");
    expect(formatTokens(262_144)).toBe("262.1k");
    expect(formatTokens(1_200_000)).toBe("1.2M");
    expect(formatTokens(1_048_576)).toBe("1M");
  });

  it("promotes k→M at the boundary so nothing renders as 1000k", () => {
    expect(formatTokens(999_000)).toBe("999k");
    expect(formatTokens(999_999)).toBe("1M");
  });

  it("abbreviates billions past the M boundary", () => {
    expect(formatTokens(1_200_000_000)).toBe("1.2B");
    expect(formatTokens(5_044_500_000)).toBe("5B");
    expect(formatTokens(123_456_000_000)).toBe("123.5B");
  });

  it("promotes M→B at the boundary so nothing renders as 1000M", () => {
    expect(formatTokens(999_000_000)).toBe("999M");
    expect(formatTokens(999_949_999)).toBe("999.9M");
    expect(formatTokens(999_950_000)).toBe("1B");
  });

  it("promotes B→T at the boundary — the ladder names a trillion", () => {
    expect(formatTokens(999_000_000_000)).toBe("999B");
    expect(formatTokens(999_950_000_000)).toBe("1T");
    expect(formatTokens(1e12)).toBe("1T");
    expect(formatTokens(2_340_000_000_000)).toBe("2.3T");
  });

  it("is 0 for non-finite or negative input", () => {
    expect(formatTokens(-5)).toBe("0");
    expect(formatTokens(Number.NaN)).toBe("0");
    expect(formatTokens(Number.POSITIVE_INFINITY)).toBe("0");
  });
});
