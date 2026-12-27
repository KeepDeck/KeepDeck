/**
 * Keeping an agent's own standing true for it, rather than saying it once.
 *
 * A briefing given at assignment is only true for as long as the agent
 * remembers it, and there are two ordinary ways it stops: the conversation
 * starts over (a fresh session, a `/clear`, a pane restored without its
 * history), and the context is compacted out from under a long-running one.
 * Either way the agent is still ON the team and has no idea — which is
 * worse than never being told, because the deck now believes it knows.
 *
 * So the briefing is a standing fact the deck STATES when a pane's standing
 * is written — it lands on a team, a teammate joins or leaves — and
 * RE-STATES whenever the memory of it may have gone. Not on a timer and not
 * per turn: only on the moments that make it true or erase it, all of which
 * the deck already observes.
 *
 * A conversation carried on by a new process remembers its briefing, but one
 * from before: the team and its tasks moved while no process was there to be
 * told. It is re-stated too, quietly — resuming a pane is no reason to start
 * a turn in it, let alone in every pane a launch brings back. A compaction is
 * no reason either: the agent needs its standing in its next turn, and the
 * hook that opens that turn, or reports the compaction, brings it.
 *
 * A change of the role catalog or of the board is not such a moment: a role
 * is given when the pane takes its seat, a task is told by mail, and editing
 * either briefs nobody. A briefing reads both as they stand when it is handed
 * over (`statement`).
 */
import { roleOfSeat, type TeamSeat } from "../../domain/mail";
import type { RoleCatalog } from "../../ipc/generated/roles/RoleCatalog";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import { log } from "../../ipc/log";
import { roleFormsOf } from "../../presentation/roleInstructions";
import { tasksBriefing, teamBriefing } from "../../presentation/teamBriefing";

/** Where a pane stands, as the briefing needs it. */
export interface TeamStanding {
  team: string;
  seat: TeamSeat;
  /** Every seat on the team, this one included — the briefing drops it. */
  everySeat: TeamSeat[];
  /** The open tasks this seat holds, most pressing first; null when the
   * team's board is not at hand. */
  tasks: readonly TaskHead[] | null;
}

export interface TeamPresenceDeps {
  /** This pane's standing right now, or null for a pane the deck no longer
   * holds. Read per call: membership changes under us. */
  standingOf(paneId: string): TeamStanding | null;
  /** The role catalog as it stands, read per call. Null only before the
   * first one is in, which the app waits for before it starts any of this. */
  catalog(): RoleCatalog | null;
  separateRole?(pane: string): boolean;
  /** Say it, as the deck — `quiet`, without starting a turn for it. Absent
   * manager (feature off) is the caller's to swallow. */
  announce(paneId: string, body: string, quiet: boolean): void;
  /** A pane whose agent started a conversation remembering nothing. */
  onSessionBegan(listener: (paneId: string) => void): () => void;
  /** A new process about to open, with or without a conversation. */
  onProcessStarting(listener: (paneId: string) => void): () => void;
  /** A pane whose context was rebuilt under it. */
  onContextRebuilt(listener: (paneId: string) => void): () => void;
  /** Panes whose team's roster MOVED — one landed, left or changed role —
   * named as the whole roster of every team it happened to. This is how a
   * pane hears where it stands in the first place: read off the deck, the
   * one writer of membership, rather than called by whichever door wrote
   * it. See `membershipWatch`. */
  onMembershipChanged(listener: (paneIds: readonly string[]) => void): () => void;
}

export interface TeamPresence {
  /** What this pane is told of its standing as it is now, or null for a pane
   * the deck no longer holds. */
  statement(paneId: string): string | null;
  dispose(): void;
}

export function createTeamPresence(deps: TeamPresenceDeps): TeamPresence {
  const stated = (paneId: string, { team, seat, everySeat, tasks }: TeamStanding): string => {
    // Where it stands first, then what its role is told: the second is one
    // piece, the same for as long as the role is. Its tasks last, so that a
    // charter long enough to be cut by the frame loses nothing to them.
    const parts = [teamBriefing(team, seat, everySeat)];
    const catalog = deps.catalog();
    if (catalog && !deps.separateRole?.(paneId)) parts.push(roleFormsOf(catalog, roleOfSeat(seat)?.role.id ?? null).text);
    parts.push(tasksBriefing(seat.address, tasks));
    return parts.join("\n");
  };

  const restate = (why: string, quiet = false) => (paneId: string) => {
    const standing = deps.standingOf(paneId);
    // Logged either way: "nothing was re-stated" — the pane is gone from the
    // deck — is indistinguishable from a signal that never arrived without
    // the line.
    log.info(
      "web:mail",
      `${paneId} ${why}: ${standing ? `re-stating ${standing.seat.address} on ${standing.team}` : "no longer on the deck"}`,
    );
    if (standing) deps.announce(paneId, stated(paneId, standing), quiet);
  };

  const unsubscribes = [
    deps.onSessionBegan(restate("began a fresh session")),
    deps.onProcessStarting(restate("is starting", true)),
    deps.onContextRebuilt(restate("had its context rebuilt", true)),
    // The briefing's FIRST statement, and every re-statement a roster change
    // owes: the newcomer hears where it stands, and everyone already there
    // hears the roster that now names it. Standing context supersedes itself
    // in the queue, so a pane touched twice holds one briefing.
    deps.onMembershipChanged((paneIds) => {
      for (const paneId of paneIds) restate("moved on its team's roster")(paneId);
    }),
  ];

  return {
    statement(paneId) {
      const standing = deps.standingOf(paneId);
      return standing && stated(paneId, standing);
    },
    dispose() {
      for (const unsubscribe of unsubscribes) unsubscribe();
    },
  };
}
