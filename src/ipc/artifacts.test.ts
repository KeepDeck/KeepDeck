import { describe, expect, it } from "vitest";
import { isArtifactsEnabling } from "./artifacts";

describe("the artifacts' refusal to go on", () => {
  it("is told by its kind, and nothing else is taken for it", () => {
    const refusals = [
      { kind: "no-root" },
      { kind: "claim", refusal: { kind: "held" } },
      { kind: "listen", step: "bind", detail: "eaddrinuse" },
      { kind: "tick", detail: "eagain" },
    ];
    for (const refused of refusals) {
      expect([refused, isArtifactsEnabling(refused)]).toEqual([refused, true]);
    }
    for (const other of ["artifact store is owned by another KeepDeck process", null, { kind: "closing" }, { code: "busy" }]) {
      expect([other, isArtifactsEnabling(other)]).toEqual([other, false]);
    }
  });
});
