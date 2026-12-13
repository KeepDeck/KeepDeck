import { describe, expect, it } from "vitest";
import { frameFaultText, type FrameFaultCode } from "./arrangementWords";
import { hintText } from "./hints";

describe("a hint's words", () => {
  it("say a view's action the frames kept back as the layout's words for its fault", () => {
    const faults: FrameFaultCode[] = [{ kind: "refused", why: { kind: "noChrome" } }, { kind: "unreachable" }];
    for (const fault of faults) {
      expect(hintText({ kind: "stageFailed", fault })).toBe(frameFaultText(fault));
    }
  });
});
