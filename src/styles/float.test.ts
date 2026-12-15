import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { readStyles, ruleBody, STYLES_DIR, stripComments } from "./testSupport";
import { present } from "@keepdeck/plugin-api/testing";

/** Every host and built-in plugin stylesheet, comments stripped. */
function sheets(): [string, string][] {
  const host = readdirSync(STYLES_DIR)
    .filter((file) => file.endsWith(".css"))
    .map((file): [string, string] => [file, readStyles(file)]);
  const pluginsDir = join(STYLES_DIR, "../../plugins");
  const plugins = readdirSync(pluginsDir).flatMap((plugin) => {
    const dir = join(pluginsDir, plugin, "src");
    try {
      return readdirSync(dir)
        .filter((file) => file.endsWith(".css"))
        .map((file): [string, string] => [
          `${plugin}/${file}`,
          stripComments(readFileSync(join(dir, file), "utf8")),
        ]);
    } catch {
      return [];
    }
  });
  return [...host, ...plugins];
}

/** Things that cast the float shadow on purpose WITHOUT being a floating
 * card: the dock and the strip are docked panels lifted over the stage,
 * and the burn chart's tooltip takes its colours from the chart palette. */
const NOT_SHELLS = [".dock--floating", ".strip--revealed .strip__col", ".usage-burn-tooltip"];

/** The selectors float.css names as the shell's wearers. */
function shellWearers(): string[] {
  const head = present(/([^{}]+)\{[^{}]*box-shadow:\s*var\(--kd-shadow-float\)/.exec(readStyles("float.css")), "the float shell rule");
  return head[1].split(",").map((selector) => selector.trim());
}

describe("the float shell", () => {
  it("is float surface, seam edge and float shadow", () => {
    const shell = ruleBody(readStyles("float.css"), ".pane-drag-ghost");
    expect(shell).toEqual({
      border: "1px solid var(--kd-seam)",
      "background-color": "var(--kd-float)",
      "box-shadow": "var(--kd-shadow-float)",
    });
  });

  it("lives in float.css alone — no other sheet casts the float shadow itself", () => {
    // Thirteen hand copies drifted (two tooltips on tile, two edges on
    // seam-strong). A rule outside float.css that casts the shadow is a
    // shell copied again.
    const copies = sheets()
      .filter(([file]) => file !== "float.css")
      .flatMap(([file, css]) =>
        [...css.matchAll(/([^{}]+)\{[^{}]*box-shadow:\s*var\(--kd-shadow-float\)[^{}]*\}/g)]
          .map(([, selector]) => selector.trim())
          .filter((selector) => !NOT_SHELLS.includes(selector))
          .map((selector) => `${file}: ${selector}`),
      );
    expect(copies).toEqual([]);
  });

  it("is worn by the find bar floating over a terminal", () => {
    expect(shellWearers()).toContain(".find-bar");
  });

  it("is worn by the chip that follows a tile moved by its header", () => {
    expect(shellWearers()).toContain(".deck__move-chip");
  });

  it("is not restated by any of its wearers — surface, edge or shadow", () => {
    // The drift this shell ended was RESTATED parts: tooltips on tile, edges
    // on seam-strong. A rule for a shell selector anywhere else that sets
    // any part of the shell is that drift coming back.
    const wearers = shellWearers();
    const parts = /(?:^|;)\s*(border|border-color|border-width|border-style|background|background-color|box-shadow)\s*:/;
    const restated = sheets()
      .filter(([file]) => file !== "float.css")
      .flatMap(([file, css]) =>
        [...css.matchAll(/([^{}@;]+)\{([^{}]*)\}/g)]
          .filter(([, selectors, body]) =>
            selectors.split(",").some((selector) => wearers.includes(selector.trim())) &&
            parts.test(body),
          )
          .map(([, selectors]) => `${file}: ${selectors.trim()}`),
      );
    expect(restated).toEqual([]);
  });
});
