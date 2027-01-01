import { expect, it } from "vitest";
import { directoryUsers } from "./sharedDirectoryMessage";

it("keeps a closed session and its project visible even when the team no longer exists", () => {
  const users = directoryUsers([], [
    { workspace: "ws-2", team: null, user: { kind: "session", path: "/wt/api", conversation: { agent: "claude", session: "saved" } } },
    { workspace: "ws-1", team: "team-1", user: { kind: "team", team: "team-1", path: "/wt/api" } },
  ], "project");
  expect(users).toEqual([expect.stringMatching(/ws-2.*claude.*saved/), expect.stringContaining("team-1")]);
});
