import { describe, expect, it } from "vitest";
import { sameWorkspace, type WorkspaceIdentity } from "./workspaceIdentity";

describe("sameWorkspace", () => {
  it("tells workspaces apart by every part of what the core says of them", () => {
    const all: WorkspaceIdentity[] = [
      { kind: "token", id: "ws-3" },
      { kind: "number", id: "ws-3", folder: "/a" },
      { kind: "number", id: "ws-3", folder: "/b" },
      { kind: "number", id: "ws-4", folder: "/a" },
      { kind: "earlier", id: "ws-3", folder: "/a", name: "One" },
      { kind: "earlier", id: "ws-3", folder: "/a", name: "Two" },
    ];
    for (const one of all) {
      expect(all.filter((other) => sameWorkspace(one, { ...other }))).toEqual([one]);
    }
  });
});
