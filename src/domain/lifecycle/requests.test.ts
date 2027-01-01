import { describe, expect, it } from "vitest";
import type { AgentDialogResult } from "../agents";
import { agentDraftFromRequest, claimingTeams } from "./requests";

const request = (over: Partial<AgentDialogResult> = {}): AgentDialogResult => ({
  agentType: null,
  name: "",
  yolo: false,
  ...over,
});

describe("claimingTeams", () => {
  it("names the teams among a folder's claims, and nothing else", () => {
    expect(claimingTeams([{ kind: "session", session: 1 }, { kind: "team", team: "team-1" }, { kind: "removal", op: 2 }, { kind: "team", team: "team-2" }])).toEqual([
      "team-1",
      "team-2",
    ]);
  });
});

describe("agentDraftFromRequest", () => {
  it("says what the request says — what is written of it is the door's — and a remote agent's endpoint", () => {
    expect(agentDraftFromRequest("claude", request({ name: "  " }))).toEqual({ agentType: "claude", name: "  ", yolo: false });
    expect(agentDraftFromRequest("claude", request({ name: " api ", yolo: true, remoteEndpoint: "wss://vps" }))).toEqual({
      agentType: "claude",
      name: " api ",
      yolo: true,
      location: { kind: "remote", endpoint: "wss://vps" },
    });
  });
});
