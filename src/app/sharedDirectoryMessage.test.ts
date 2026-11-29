import { describe, expect, it } from "vitest";
import { sharedDirectoryAsk, sharedDirectoryRefusal } from "./sharedDirectoryMessage";

const here = { teamId: "team-1", teamName: "api" };
const abroad = { ...here, workspace: "site" };

describe("sharedDirectoryAsk", () => {
  it("names who is there, where, and what saying yes means", () => {
    const { title, message } = sharedDirectoryAsk(here, "/wt/api");
    expect(title).toBe("That directory is already a team's");
    expect(message).toContain("api");
    expect(message).toContain("/wt/api");
    // The promise a close keeps: the lifecycle machine never offers a
    // folder another team still works in, so it is pinned with it.
    expect(message).toContain("Neither team's worktree is deleted");
  });

  it("says which workspace, when the holder is in another one", () => {
    expect(sharedDirectoryAsk(abroad, "/wt/api").message).toContain("workspace “site”");
  });
});

describe("sharedDirectoryRefusal", () => {
  it("names the holder and how to mean it, and sends the agent to no other team", () => {
    // An agent puts members on its own team only: joining the holder is not
    // a step it can take, here or in another workspace.
    for (const holder of [here, abroad]) {
      const said = sharedDirectoryRefusal(holder);
      expect(said).toContain("shared: true");
      expect(said).not.toContain("team.add");
    }
    expect(sharedDirectoryRefusal(abroad)).toContain("workspace “site”");
  });
});
