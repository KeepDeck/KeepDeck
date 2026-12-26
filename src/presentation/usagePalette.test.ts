import { describe, expect, it } from "vitest";
import { catalogSeriesColors, OVERFLOW_COLOR, SPARE_SLOTS, seriesColorFor, type PaletteAgent } from "./usagePalette";

/** The built-in five, as their plugins declare them. */
const BUILT_INS: PaletteAgent[] = [
  { id: "claude", chartColor: "#3987e5" },
  { id: "codex", chartColor: "#d95926" },
  { id: "kimi", chartColor: "#199e70" },
  { id: "opencode", chartColor: "#c98500" },
  { id: "opencode-native", chartColor: "#d55181" },
];

describe("the series colours", () => {
  it("give each installed agent the colour its plugin declares", () => {
    expect(Object.fromEntries(catalogSeriesColors(BUILT_INS))).toEqual({
      claude: "#3987e5",
      codex: "#d95926",
      kimi: "#199e70",
      opencode: "#c98500",
      "opencode-native": "#d55181",
    });
  });

  it("give an installed agent with no declared colour a spare slot by its rank in the catalog", () => {
    const colors = catalogSeriesColors([...BUILT_INS, { id: "zeta" }, { id: "alpha" }]);
    expect([colors.get("alpha"), colors.get("zeta")]).toEqual([SPARE_SLOTS[0], SPARE_SLOTS[1]]);
  });

  it("fold unhinted agents past the spare slots into gray", () => {
    const catalog = ["a1", "a2", "a3", "a4"].map((id) => ({ id }));
    expect(catalogSeriesColors(catalog).get("a4")).toBe(OVERFLOW_COLOR);
  });

  it("are gray for an agent whose plugin is disabled — its history stands, its colour does not", () => {
    const colors = catalogSeriesColors(BUILT_INS.filter((agent) => agent.id !== "kimi"));
    expect([seriesColorFor(colors, "kimi"), seriesColorFor(colors, "claude"), seriesColorFor(colors, "toString")]).toEqual([OVERFLOW_COLOR, "#3987e5", OVERFLOW_COLOR]);
  });
});
