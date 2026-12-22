import { readdirSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { readStyles, STYLES_DIR } from "./testSupport";

const sheets = readdirSync(STYLES_DIR).filter((file) => /^stats.*\.css$/.test(file));

/** The `@keyframes` of a sheet, name and body; a body holds one level of
 *  blocks. */
const keyframesOf = (css: string) =>
  [...css.matchAll(/@keyframes\s+([\w-]+)\s*\{((?:[^{}]|\{[^{}]*\})*)\}/g)].map(([, name, body]) => ({ name, body }));

describe("what moves in the stats styles", () => {
  it("never moves a shadow: one that changes is painted anew every frame", () => {
    const all = sheets.flatMap((file) => keyframesOf(readStyles(file)));
    // Read at all, and the two that glow among them.
    expect(all.map(({ name }) => name)).toEqual(expect.arrayContaining(["stats-achievement-breathe", "streak-coal"]));
    expect(all.filter(({ body }) => body.includes("box-shadow")).map(({ name }) => name)).toEqual([]);
  });

  it("never runs backwards: WebKit draws such a motion itself, every frame", () => {
    const animations = sheets.flatMap((file) => [...readStyles(file).matchAll(/animation(?:-direction)?:[^;}]+/g)].map(([said]) => said));
    // Read at all, and the one that used to among them.
    expect(animations.some((said) => said.includes("streak-core 0.72s"))).toBe(true);
    expect(animations.filter((said) => /reverse/.test(said))).toEqual([]);
  });
});
