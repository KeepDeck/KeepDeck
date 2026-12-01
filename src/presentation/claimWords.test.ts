import { describe, expect, it } from "vitest";
import type { ClaimRefused } from "../ipc/generated/shell/ClaimRefused";
import { claimRefusalWords } from "./claimWords";

describe("a store root's claim refused", () => {
  it("is said of the store it names, each refusal in words of its own, the place and the system's words after a failed step", () => {
    const refusals: ClaimRefused[] = [
      { kind: "held" },
      { kind: "failed", step: "make-root", detail: "/home/x: denied" },
      { kind: "failed", step: "open-lock", detail: "/home/x/lock: denied" },
      { kind: "failed", step: "lock", detail: "/home/x/lock: denied" },
    ];
    const words = refusals.map((refusal) => claimRefusalWords("the artifact store", refusal));
    expect(new Set(words).size).toBe(refusals.length);
    expect(words.every((said) => said.includes("the artifact store"))).toBe(true);
    expect(words[0]).toBe("the artifact store is owned by another KeepDeck process");
    expect(words[2]).toBe("opening the artifact store's lock failed: /home/x/lock: denied");
  });
});
