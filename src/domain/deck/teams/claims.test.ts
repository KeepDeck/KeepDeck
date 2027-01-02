import { describe, expect, it } from "vitest";
import { normalizePath, sameDirectory, teamHeldPath, teamWorkingIn } from "./claims";

describe("a team's directory as a path", () => {
  it("is the folder a team runs in, or the one its create is heading for", () => {
    expect(teamHeldPath({ location: { kind: "attached", cwd: "/wt/a" } })).toBe("/wt/a");
    expect(
      teamHeldPath({ location: { kind: "provisioning", intent: { repo: "/repo", path: "/wt/b", index: 1 } } }),
    ).toBe("/wt/b");
  });

  it("names one folder however its edges are spelled, and never empties a root", () => {
    expect(normalizePath(" /wt/a// ")).toBe("/wt/a");
    expect(normalizePath("/")).toBe("/");
    expect(sameDirectory("/repo/", "/repo")).toBe(true);
    expect(sameDirectory("/repo", "/repo2")).toBe(false);
  });
});

describe("teamWorkingIn", () => {
  it("finds this project's team attached at a folder, however the folder is spelled, and no team still being made there", () => {
    const project = {
      teams: [
        { id: "team-p", name: "p", location: { kind: "provisioning" as const, intent: { repo: "/repo", path: "/wt/a", index: 1 } } },
        { id: "team-a", name: "a", location: { kind: "attached" as const, cwd: "/wt/a" } },
      ],
    };
    expect(teamWorkingIn(project, "/wt/a/")?.id).toBe("team-a");
    expect(teamWorkingIn(project, "/wt/b")).toBeUndefined();
    expect(teamWorkingIn({}, "/wt/a")).toBeUndefined();
  });
});
