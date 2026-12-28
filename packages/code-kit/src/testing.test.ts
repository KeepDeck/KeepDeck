import { describe, expect, it } from "vitest";
import { highlightForTest, installTokenWorker, STAND_IN_COMMENT } from "./testing";

/** The surface tests that color through the stand-in trust it to keep every
 * character where the text had it — the alignment the real engine keeps. */
describe("installTokenWorker", () => {
  it("answers through the real client with each line's own text, in runs of more than one color", async () => {
    const asked = installTokenWorker();
    const before = asked.length;
    const text = 'const s = "hi"\n\n  indented\tline ';

    const lines = await highlightForTest(text, "typescript");

    expect(Array.from({ length: lines?.lineCount ?? 0 }, (_, i) => lines?.line(i).map((run) => run.text).join(""))).toEqual(text.split("\n"));
    expect(lines?.line(1)).toEqual([]);
    expect(new Set(lines?.line(0).map((run) => run.color)).size).toBeGreaterThan(1);
    expect(asked.slice(before)).toEqual([{ text, lang: "typescript" }]);
  });

  it("keeps one record across installs, as the client keeps the worker it spawned", async () => {
    const before = installTokenWorker().length;
    await highlightForTest("after", "rust");

    expect(installTokenWorker().slice(before)).toEqual([{ text: "after", lang: "rust" }]);
  });

  it("carries a block comment from line to line of one text, and only of one", async () => {
    installTokenWorker();
    const text = "a /* b\nc\nd */ e";

    const lines = await highlightForTest(text, "typescript");
    await highlightForTest("left /* open", "typescript");
    const next = await highlightForTest("c", "typescript");

    expect(Array.from({ length: lines?.lineCount ?? 0 }, (_, i) => lines?.line(i).map((run) => run.text).join(""))).toEqual(text.split("\n"));
    expect(lines?.line(0)[0].color).not.toBe(STAND_IN_COMMENT);
    expect(lines?.line(1)).toEqual([{ text: "c", color: STAND_IN_COMMENT }]);
    expect(lines?.line(2).find((run) => run.text === "e")?.color).not.toBe(STAND_IN_COMMENT);
    expect(next?.line(0)[0].color).not.toBe(STAND_IN_COMMENT);
  });
});
