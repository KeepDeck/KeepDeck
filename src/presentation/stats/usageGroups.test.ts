import { describe, expect, it } from "vitest";
import type { UsageGroupOf } from "../../ipc/generated/usage/UsageGroupOf";
import { groupId } from "./usageGroups";
import { workspaceOf } from "./usageReply.testSupport";

describe("groupId", () => {
  const team = (over: Partial<Extract<UsageGroupOf, { kind: "team" }>> = {}): UsageGroupOf => ({
    kind: "team",
    workspace: workspaceOf("A").identity,
    workspaceName: "A",
    team: { kind: "recorded", id: "team-1" },
    name: "Core",
    first: "2026-12-01",
    last: "2026-12-22",
    provenance: "recorded",
    ...over,
  });
  const session = (agent: string, id: string): UsageGroupOf => ({ kind: "session", agent, id, workspace: workspaceOf("A").identity, workspaceName: "A", name: null });
  const model = (provider: string | null, id: string): UsageGroupOf => ({ kind: "model", identity: { provider, id }, name: "Opus", agent: "claude" });

  it("is another for each of one name", () => {
    const groups: UsageGroupOf[][] = [
      [team(), team({ team: { kind: "recorded", id: "team-2" } }), team({ team: { kind: "filled", name: "Core" } }), team({ workspace: workspaceOf("B").identity }), team({ team: { kind: "none" } }), team({ team: { kind: "unknown" } })],
      [model("a", "opus"), model("b", "opus"), model(null, "opus"), { kind: "unknownModel", agent: "claude" }],
      [session("claude", "s"), session("codex", "s"), session("claude", "t")],
    ];
    for (const list of groups) expect(new Set(list.map(groupId)).size).toBe(list.length);
  });

  it("stays when a group is renamed or used again", () => {
    expect(groupId(team({ name: "New", last: "2026-12-23", provenance: "mixed" }))).toBe(groupId(team()));
  });
});
