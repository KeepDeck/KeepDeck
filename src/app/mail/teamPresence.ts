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
 * A change of the role catalog is not such a moment: a role is given when the
 * pane takes its seat, and editing the files mails nobody. A briefing stated
 * later reads the roles as they stand then.
 */
import { roleOfSeat, type TeamSeat } from "../../domain/mail";
import type { RoleCatalog } from "../../ipc/generated/roles/RoleCatalog";
import { log } from "../../ipc/log";
import { roleFormsOf } from "../../presentation/roleInstructions";
import { teamBriefing } from "../../presentation/teamBriefing";

/** Where a pane stands, as the briefing needs it. */
export interface TeamStanding {
  team: string;
  seat: TeamSeat;
  /** Every seat on the team, this one included — the briefing drops it. */
  everySeat: TeamSeat[];
}

export interface TeamPresenceDeps {
  /** This pane's standing right now, or null for a pane the deck no longer
   * holds. Read per call: membership changes under us. */
  standingOf(paneId: string): TeamStanding | null;
  /** The role catalog as it stands, read per call. Null only before the
   * first one is in, which the app waits for before it starts any of this. */
  catalog(): RoleCatalog | null;
  separateRole?(pane: string): boolean;
  /** Say it, as the deck. Absent manager (feature off) is the caller's to
   * swallow. */
  announce(paneId: string, body: string): void;
  /** A pane whose agent started a conversation remembering nothing. */
  onSessionBegan(listener: (paneId: string) => void): () => void;
  /** A pane whose context was rebuilt under it. */
  onContextRebuilt(listener: (paneId: string) => void): () => void;
  /** Panes whose team's roster MOVED — one landed, left or changed role —
   * named as the whole roster of every team it happened to. This is how a
   * pane hears where it stands in the first place: read off the deck, the
   * one writer of membership, rather than called by whichever door wrote
   * it. See `membershipWatch`. */
  onMembershipChanged(listener: (paneIds: readonly string[]) => void): () => void;
}

export function createTeamPresence(deps: TeamPresenceDeps): { dispose(): void } {
  const restate = (why: string) => (paneId: string) => {
    const standing = deps.standingOf(paneId);
    // Logged either way: "nothing was re-stated" — the pane is gone from the
    // deck — is indistinguishable from a signal that never arrived without
    // the line.
    log.info(
      "web:mail",
      `${paneId} ${why}: ${standing ? `re-stating ${standing.seat.address} on ${standing.team}` : "no longer on the deck"}`,
    );
    if (!standing) return;
    // Where it stands first, then what its role is told: the second is one
    // piece, the same for as long as the role is.
    const parts = [teamBriefing(standing.team, standing.seat, standing.everySeat)];
    const catalog = deps.catalog();
    if (catalog && !deps.separateRole?.(paneId)) parts.push(roleFormsOf(catalog, roleOfSeat(standing.seat)?.role.id ?? null).text);
    deps.announce(paneId, parts.join("\n"));
  };

  const unsubscribes = [
    deps.onSessionBegan(restate("began a fresh session")),
    deps.onContextRebuilt(restate("had its context rebuilt")),
    // The briefing's FIRST statement, and every re-statement a roster change
    // owes: the newcomer hears where it stands, and everyone already there
    // hears the roster that now names it. Standing context supersedes itself
    // in the queue, so a pane touched twice holds one briefing.
    deps.onMembershipChanged((paneIds) => {
      for (const paneId of paneIds) restate("moved on its team's roster")(paneId);
    }),
  ];

  return {
    dispose() {
      for (const unsubscribe of unsubscribes) unsubscribe();
    },
  };
}
