import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { ruleBody, stripComments } from "../../../src/styles/testSupport";

/** The plugin's own stylesheet, comments gone. */
const css = stripComments(readFileSync(join(dirname(fileURLToPath(import.meta.url)), "styles.css"), "utf8"));

/**
 * The log's boxes, from the tab's root down to the host's terminal view: the
 * host draws the run's terminal below the page, seen through them.
 */
const CHAIN = [".run", ".run__logbox", ".run__config[hidden] + .run__logbox", ".run__log"];

describe("the log over the run's terminal", () => {
  it("paints nothing from the tab down to the terminal view: a painted box would hide the terminal", () => {
    for (const selector of CHAIN) {
      const painted = Object.keys(ruleBody(css, selector)).filter((property) => property.startsWith("background"));
      expect([selector, painted]).toEqual([selector, []]);
    }
  });

  it("clips the log without making it scrollable, so the terminal's hole never moves off the terminal", () => {
    // `hidden` clips too, but leaves a scroll container: the terminal's
    // input stands at its caret, and typing there past an edge would scroll
    // the box, and the hole with it. Only `clip` clips without scrolling.
    expect(ruleBody(css, ".run__logbox").overflow).toBe("clip");
    expect(ruleBody(css, ".run__log").overflow).toBe("clip");
  });
});
