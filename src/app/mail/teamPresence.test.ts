import { describe, expect, it } from "vitest";
import { createTeamPresence, type TeamStanding } from "./teamPresence";

function setup(
  standing: (paneId: string) => TeamStanding | null,
  teamed: () => string[] = () => [],
) {
  const said: { paneId: string; body: string }[] = [];
  const rebriefed: string[] = [];
  const owed: { fingerprint: string | null } = { fingerprint: null };
  const sessions = new Set<(paneId: string) => void>();
  const rebuilds = new Set<(paneId: string) => void>();
  const catalog = new Set<() => void>();
  const roster = new Set<() => void>();
  const moves = new Set<(paneIds: readonly string[]) => void>();
  const board = { on: false };
  const boardListeners = new Set<() => void>();
  const presence = createTeamPresence({
    standingOf: standing,
    announce: (paneId, body) => said.push({ paneId, body }),
    onSessionBegan: (listener) => {
      sessions.add(listener);
      return () => sessions.delete(listener);
    },
    onContextRebuilt: (listener) => {
      rebuilds.add(listener);
      return () => rebuilds.delete(listener);
    },
    onMembershipChanged: (listener) => {
      moves.add(listener);
      return () => moves.delete(listener);
    },
    rebriefOwed: () => owed.fingerprint,
    onCatalog: (listener) => {
      catalog.add(listener);
      return () => catalog.delete(listener);
    },
    rebriefed: (fingerprint) => rebriefed.push(fingerprint),
    boardOn: () => board.on,
    onBoardChanged: (listener) => {
      boardListeners.add(listener);
      return () => boardListeners.delete(listener);
    },
    onRosterChanged: (listener) => {
      roster.add(listener);
      return () => roster.delete(listener);
    },
    teamedPanes: teamed,
  });
  return {
    presence,
    said,
    rebriefed,
    freshSession: (paneId: string) => sessions.forEach((l) => l(paneId)),
    compacted: (paneId: string) => rebuilds.forEach((l) => l(paneId)),
    /** The catalog moved, owing the teams a brief with `fingerprint`, or
     * none. */
    catalogTold: (fingerprint: string | null) => {
      owed.fingerprint = fingerprint;
      catalog.forEach((l) => l());
    },
    rosterChanged: () => roster.forEach((l) => l()),
    membershipMoved: (paneIds: string[]) => moves.forEach((l) => l(paneIds)),
    boardChanged: (on: boolean) => {
      board.on = on;
      boardListeners.forEach((l) => l());
    },
  };
}

const at = (address: string) => ({ address, roleId: null });

const ON_TEAM: TeamStanding = {
  team: "api",
  seat: at("lead"),
  everySeat: [at("lead"), at("impl-1")],
};

describe("createTeamPresence", () => {
  it("re-states every teamed pane when the board comes or goes — with the board's sentence only while it is there", () => {
    const h = setup(() => ON_TEAM, () => ["pane-1"]);
    h.freshSession("pane-1");
    expect(h.said[0].body).not.toContain("This team has a board");
    h.boardChanged(true);
    expect(h.said).toHaveLength(2);
    expect(h.said[1].body).toContain("This team has a board");
    h.boardChanged(false);
    expect(h.said).toHaveLength(3);
    expect(h.said[2].body).not.toContain("This team has a board");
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

  it("stays silent for a pane the deck no longer holds", () => {
    // Its standing reads as none: there is nobody to brief.
    const h = setup(() => null);
    h.freshSession("pane-1");
    h.compacted("pane-1");
    expect(h.said).toEqual([]);
  });

  it("reads the standing fresh each time, never a remembered one", () => {
    // Membership moves under this: a pane briefed as `lead` may be `impl-2`
    // by its next compaction, and re-stating the old role would be worse
    // than saying nothing.
    let role = "lead";
    const h = setup(() => ({ team: "api", seat: at(role), everySeat: [at(role)] }));
    h.compacted("pane-1");
    role = "impl-2";
    h.compacted("pane-1");
    expect(h.said.map((s) => s.body.includes('as "impl-2"'))).toEqual([false, true]);
  });

  it("re-briefs every teamed pane when the catalog owes a brief, and says it reached them", () => {
    // A catalog edit rewrites the charters live briefings were built from,
    // and unlike the other two signals it names no pane — so the presence
    // walks the teamed ones itself. A pane whose standing has meanwhile
    // gone answers null and stays silent, like anywhere else.
    const h = setup(
      (paneId) => (paneId === "pane-3" ? null : ON_TEAM),
      () => ["pane-1", "pane-2", "pane-3"],
    );
    h.catalogTold("f-1");
    expect(h.said.map((s) => s.paneId)).toEqual(["pane-1", "pane-2"]);
    expect(h.rebriefed).toEqual(["f-1"]);
  });

  it("re-briefs nobody when the catalog owes no brief — a launch is no change", () => {
    const h = setup(() => ON_TEAM, () => ["pane-1"]);
    h.catalogTold(null);
    h.rosterChanged();
    expect(h.said).toEqual([]);
    expect(h.rebriefed).toEqual([]);
  });

  it("leaves a brief that found nobody owed, and pays it when the roster lands", () => {
    // At boot a catalog edited while KeepDeck was closed owes a brief
    // before the restored deck has hydrated. Said reached against an empty
    // roster, every restored team would keep briefing from texts the disk
    // no longer holds.
    let teamed: string[] = [];
    const h = setup(() => ON_TEAM, () => teamed);
    h.catalogTold("f-1");
    expect(h.said).toEqual([]);
    // A brief that reached nobody is not said reached.
    expect(h.rebriefed).toEqual([]);
    teamed = ["pane-1"];
    h.rosterChanged();
    expect(h.said).toHaveLength(1);
    expect(h.rebriefed).toEqual(["f-1"]);
  });

  it("briefs once per catalog owed, while the catalog has not yet heard", () => {
    // The word goes to Rust, and the next catalog says it was heard; until
    // then every roster movement would sweep again.
    const h = setup(() => ON_TEAM, () => ["pane-1"]);
    h.catalogTold("f-1");
    h.rosterChanged();
    h.rosterChanged();
    expect(h.said).toHaveLength(1);
    h.catalogTold("f-2");
    expect(h.said).toHaveLength(2);
    expect(h.rebriefed).toEqual(["f-1", "f-2"]);
  });

  it("stops on dispose", () => {
    const h = setup(() => ON_TEAM, () => ["pane-1"]);
    h.presence.dispose();
    h.freshSession("pane-1");
    h.compacted("pane-1");
    h.catalogTold("f-1");
    h.rosterChanged();
    expect(h.said).toEqual([]);
  });
});
