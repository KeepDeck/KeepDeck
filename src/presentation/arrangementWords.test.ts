import { describe, expect, it } from "vitest";
import { frameFaultText, type FrameFaultCode } from "./arrangementWords";

const refused: FrameFaultCode = { kind: "refused", why: { kind: "noChrome" } };
const unreachable: FrameFaultCode = { kind: "unreachable" };

describe("the stage's layout words", () => {
  it("say each way the frames do not come in a sentence of its own", () => {
    const said = [refused, unreachable].map(frameFaultText);
    expect(said.every((text) => text.trim().length > 0)).toBe(true);
    expect(new Set(said).size).toBe(said.length);
  });

  it("say no code: the code goes to the log, and no answer points there", () => {
    for (const fault of [refused, unreachable]) {
      expect(frameFaultText(fault)).not.toMatch(/noChrome|unreachable|refused|undefined/);
    }
    expect(frameFaultText(unreachable)).toMatch(/log/);
  });
});
