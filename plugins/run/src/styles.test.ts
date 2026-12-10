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
const CHAIN = [".run", ".run__logbox", ".run__logbox--interactive", ".run__log"];

describe("the log over the run's terminal", () => {
  it("paints nothing from the tab down to the terminal view: a painted box would hide the terminal", () => {
    for (const selector of CHAIN) {
      const painted = Object.keys(ruleBody(css, selector)).filter((property) => property.startsWith("background"));
      expect([selector, painted]).toEqual([selector, []]);
    }
  });
});
