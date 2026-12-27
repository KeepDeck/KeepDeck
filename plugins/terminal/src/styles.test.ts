import { readFileSync } from "node:fs";
import { expect, it } from "vitest";
import { ruleBody, stripComments } from "../../../src/styles/testSupport";

it("keeps the native terminal visible and clips without scrolling the hole", () => {
  const css = stripComments(readFileSync(new URL("./styles.css", import.meta.url), "utf8"));
  for (const selector of [".shells,\n.shells__session", ".shells__session"]) {
    const rule = ruleBody(css, selector);
    expect(Object.keys(rule).filter((name) => name.startsWith("background"))).toEqual([]);
  }
  expect(ruleBody(css, ".shells,\n.shells__session").overflow).toBe("clip");
});
