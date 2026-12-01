import { describe, expect, it } from "vitest";
import type { ArtifactsEnabling } from "../../ipc/generated/artifacts/ArtifactsEnabling";
import { claimRefusalWords } from "../claimWords";
import { artifactsEnablingWords, deleteQuestion } from "./words";

describe("deleteQuestion", () => {
  it("names the artifact and everything that goes with it", () => {
    expect(deleteQuestion("The auth flow")).toBe(
      'Delete "The auth flow"? Every version goes, its open pages say goodbye, and the id stops resolving',
    );
  });
});

describe("why the artifacts did not go on", () => {
  it("says each code in words of its own, a claim's as every store's, the system's words after", () => {
    const refusals: ArtifactsEnabling[] = [
      { kind: "no-root" },
      { kind: "claim", refusal: { kind: "held" } },
      { kind: "listen", step: "bind", detail: "eaddrinuse" },
      { kind: "listen", step: "nonblocking", detail: "eaddrinuse" },
      { kind: "listen", step: "wake", detail: "eaddrinuse" },
      { kind: "listen", step: "accept", detail: "eaddrinuse" },
      { kind: "tick", detail: "eagain" },
    ];
    expect(new Set(refusals.map(artifactsEnablingWords)).size).toBe(refusals.length);
    expect(artifactsEnablingWords({ kind: "claim", refusal: { kind: "held" } })).toBe(claimRefusalWords("the artifact store", { kind: "held" }));
    expect(artifactsEnablingWords({ kind: "listen", step: "bind", detail: "eaddrinuse" })).toBe("the artifacts display server could not take a port: eaddrinuse");
    expect(artifactsEnablingWords({ kind: "no-root" })).toBe("there is no KeepDeck home to keep the artifact store in");
    expect(artifactsEnablingWords({ kind: "tick", detail: "eagain" })).toBe("the artifacts display server's keepalive did not start: eagain");
  });
});
