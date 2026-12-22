import { describe, expect, it } from "vitest";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import { groupNames, type GroupNaming } from "./groupNames";
import { agentGroup, groupOf, sessionGroup, sumOf, teamGroup, workspaceGroup, workspaceOf } from "./usageReply.testSupport";
import { workspaceNames } from "./workspaceNames";

const A = workspaceOf("A");
const SUM = sumOf({ input: 1 });
const TODAY = "2026-12-22";
/** The deck has A still, under another name, and B no more. */
const naming: GroupNaming = {
  workspaces: workspaceNames([A, workspaceOf("B")], [{ id: "A", name: "Now A", cwd: "/work/A" }], TODAY),
  agents: [{ id: "claude", label: "Claude", titleGlyphs: ["✳", "⠂"] }, { id: "codex", label: "Codex", titleGlyphs: ["⠋"] }],
  today: TODAY,
};
const named = (...groups: UsageGroup[]) => {
  const nameOf = groupNames(groups, naming);
  return groups.map((group) => {
    const { name, source } = nameOf(group);
    return [name, source];
  });
};

describe("what the groups of a table are called", () => {
  it("is a workspace's name in the deck now, else its last one", () => {
    expect(named(workspaceGroup(A, SUM), workspaceGroup(workspaceOf("B"), SUM))).toEqual([["Now A", null], ["B", "closed"]]);
    expect(named(workspaceGroup(workspaceOf("C"), SUM)), "one the menu does not have").toEqual([["C", null]]);
    expect(named(agentGroup("codex", SUM))).toEqual([["codex", null]]);
  });

  it("is a team's name beside its workspace, and how it is known", () => {
    expect(
      named(
        teamGroup("Core", SUM),
        teamGroup("Docs", SUM, { provenance: "inferred", team: { kind: "filled", name: "Docs" } }),
        teamGroup("Mix", SUM, { provenance: "mixed" }),
        teamGroup("none", SUM, { team: { kind: "none" }, name: null }),
        teamGroup("unknown", SUM, { team: { kind: "unknown" }, name: null }),
      ),
    ).toEqual([
      ["Core", "Now A"],
      ["Docs", "Now A · inferred"],
      ["Mix", "Now A · partly inferred"],
      ["No team", "Now A"],
      ["Team unknown", "Now A"],
    ]);
  });

  it("tells two teams of one name in one workspace apart by the days they were used", () => {
    const elsewhere = { workspace: workspaceOf("B").identity, workspaceName: "B" };
    expect(
      named(
        teamGroup("Core", SUM, { team: { kind: "recorded", id: "1" }, first: "2026-12-01", last: "2026-12-05" }),
        teamGroup("Core", SUM, { team: { kind: "filled", name: "Core" }, provenance: "inferred", first: "2025-11-30", last: "2025-12-01" }),
        teamGroup("Core", SUM, elsewhere),
      ),
    ).toEqual([
      ["Core", "Now A · 1 to 5 Dec"],
      ["Core", "Now A · 30 Nov to 1 Dec 2025 · inferred"],
      ["Core", "B · closed"],
    ]);
  });

  it("is a session's pane name without its own agent's decoration, beside where it ran and by which agent", () => {
    const called = (agent: string, name: string | null) => sessionGroup("session-123456789", SUM, { agent, name });
    expect(
      named(called("claude", "✳ Fix the feed"), called("claude", "⠂ Fix the feed"), called("codex", "⠋ Fix the feed"), called("codex", "✳ Fix the feed"), called("kimi", "⠋ Fix the feed")),
    ).toEqual([
      ["Fix the feed", "Now A · claude"],
      ["Fix the feed", "Now A · claude"],
      ["Fix the feed", "Now A · codex"],
      ["✳ Fix the feed", "Now A · codex"],
      ["⠋ Fix the feed", "Now A · kimi"],
    ]);
  });

  it("is the session's id, cut short, where no name is left", () => {
    expect(named(sessionGroup("session-123456789", SUM), sessionGroup("session-987654321", SUM, { name: "✳ " })).map(([name]) => name)).toEqual(["session-…", "session-…"]);
  });

  it("says so where no model was named", () => {
    expect(named(groupOf({ kind: "unknownModel", agent: "kimi" }, SUM))).toEqual([["Unknown model", null]]);
  });
});
