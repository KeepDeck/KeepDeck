import { describe, expect, it } from "vitest";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import { roleFormsOf } from "../../presentation/roleInstructions";
import { createTeamPresence, type TeamStanding } from "./teamPresence";

function setup(standing: (paneId: string) => TeamStanding | null, separateRole = false) {
  const said: { paneId: string; body: string; quiet: boolean }[] = [];
  const sessions = new Set<(paneId: string) => void>();
  const resumes = new Set<(paneId: string) => void>();
  const rebuilds = new Set<(paneId: string) => void>();
  const moves = new Set<(paneIds: readonly string[]) => void>();
  const presence = createTeamPresence({
    standingOf: standing,
    catalog: () => shipped,
    separateRole: () => separateRole,
    announce: (paneId, body, quiet) => said.push({ paneId, body, quiet }),
    onSessionBegan: (listener) => {
      sessions.add(listener);
      return () => sessions.delete(listener);
    },
    onSessionContinued: (listener) => {
      resumes.add(listener);
      return () => resumes.delete(listener);
    },
    onContextRebuilt: (listener) => {
      rebuilds.add(listener);
      return () => rebuilds.delete(listener);
    },
    onMembershipChanged: (listener) => {
      moves.add(listener);
      return () => moves.delete(listener);
    },
  });
  return {
    presence,
    said,
    freshSession: (paneId: string) => sessions.forEach((l) => l(paneId)),
    resumed: (paneId: string) => resumes.forEach((l) => l(paneId)),
    compacted: (paneId: string) => rebuilds.forEach((l) => l(paneId)),
    membershipMoved: (paneIds: string[]) => moves.forEach((l) => l(paneIds)),
  };
}

const at = (address: string) => ({ address, roleId: null });

const ON_TEAM: TeamStanding = {
  team: "api",
  seat: at("lead"),
  everySeat: [at("lead"), at("impl-1")],
  tasks: [],
};

describe("createTeamPresence", () => {
  it("only refreshes the team when the role has its own channel", () => {
    const h = setup(() => ON_TEAM, true);
    h.freshSession("pane-1");
    h.compacted("pane-1");
    h.membershipMoved(["pane-1"]);
    expect(h.said).toHaveLength(3);
    for (const { body } of h.said) {
      expect(body).toContain("impl-1");
      expect(body).not.toContain(roleFormsOf(shipped, "lead").text);
      expect(body).not.toContain("task.create");
    }
  });

  it("says it again when the conversation starts over", () => {
    // A pane restored without its history, or a `/clear`: the agent is
    // still on the team and has no idea, which is worse than never having
    // been told — the deck now believes it knows.
    const h = setup(() => ON_TEAM);
    h.freshSession("pane-1");
    expect(h.said).toHaveLength(1);
    expect(h.said[0].paneId).toBe("pane-1");
    expect(h.said[0].body).toContain('as "lead"');
    expect(h.said[0].body).toContain("impl-1");
    // Its role's instructions with it: whole, since nothing else tells them.
    // Unframed: the briefing stands in a frame of its own.
    expect(h.said[0].body).toContain(roleFormsOf(shipped, "lead").text);
    expect(h.said[0].body).not.toContain("<keepdeck_role>");
  });

  it("tells a head the instructions of the role its seat HOLDS, not of the one its address spells", () => {
    const h = setup(() => ({ team: "api", seat: { address: "lead", roleId: "gone" }, everySeat: [], tasks: [] }));
    h.freshSession("pane-1");
    expect(h.said[0].body).toContain(roleFormsOf(shipped, null).text);
    expect(h.said[0].body).not.toContain("task.create");
  });

  it("says it for every pane a roster change names — the first time it is said at all", () => {
    // A pane lands on a team, a teammate joins or leaves: the deck's one
    // writer of membership moved, and the watch names the whole roster of
    // every team it moved on. Each hears where it stands NOW, read fresh.
    const h = setup(() => ON_TEAM);
    h.membershipMoved(["pane-1", "pane-2"]);
    expect(h.said.map((s) => s.paneId)).toEqual(["pane-1", "pane-2"]);
    expect(h.said[0].body).toContain('as "lead"');
  });

  it("says it again when the context is compacted out from under it", () => {
    // The long-running case: nothing about the pane changed, but what the
    // agent can still see did.
    const h = setup(() => ON_TEAM);
    h.compacted("pane-1");
    expect(h.said).toHaveLength(1);
  });

  it("brings a resumed conversation up to date without starting a turn for it, as nothing else does", () => {
    const h = setup(() => ON_TEAM);
    h.resumed("pane-1");
    h.freshSession("pane-1");
    h.compacted("pane-1");
    h.membershipMoved(["pane-1"]);
    expect(h.said.map((s) => s.quiet)).toEqual([true, false, false, false]);
  });

  it("stays silent for a pane the deck no longer holds", () => {
    // Its standing reads as none: there is nobody to brief.
    const h = setup(() => null);
    h.freshSession("pane-1");
    h.resumed("pane-1");
    h.compacted("pane-1");
    expect(h.said).toEqual([]);
  });

  it("reads the standing fresh each time, never a remembered one", () => {
    // Membership moves under this: a pane briefed as `lead` may be `impl-2`
    // by its next compaction, and re-stating the old role would be worse
    // than saying nothing.
    let role = "lead";
    const h = setup(() => ({ team: "api", seat: at(role), everySeat: [at(role)], tasks: [] }));
    h.compacted("pane-1");
    role = "impl-2";
    h.compacted("pane-1");
    expect(h.said.map((s) => s.body.includes('as "impl-2"'))).toEqual([false, true]);
  });

  it("stops on dispose", () => {
    const h = setup(() => ON_TEAM);
    h.presence.dispose();
    h.freshSession("pane-1");
    h.compacted("pane-1");
    h.membershipMoved(["pane-1"]);
    expect(h.said).toEqual([]);
  });
});
