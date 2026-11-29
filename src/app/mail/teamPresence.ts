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
 */
import { teamBriefing, type TeamSeat } from "../../domain/mail";
import { log } from "../../ipc/log";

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
  /** The brief the teams are owed: the fingerprint of the catalog they were
   * not yet briefed with, or null — the role catalog's own fact, kept in
   * Rust, read per call. */
  rebriefOwed(): string | null;
  /** The role catalog moved — the fact above may have. */
  onCatalog(listener: () => void): () => void;
  /** A brief with the catalog of `fingerprint` reached someone. */
  rebriefed(fingerprint: string): void;
  /** Whether the team has a task board right now — a sentence of every
   * briefing, said only while it is true. Read per call. */
  boardOn(): boolean;
  /** The board came or went — every live briefing gained or lost a
   * sentence. */
  onBoardChanged(listener: () => void): () => void;
  /** Every pane the deck holds — every one is on a team, so these are the
   * panes whose briefing that change may have rewritten. Read per call:
   * membership moves. */
  teamedPanes(): string[];
  /** The deck's roster moved — a pane appeared, joined or left. What an
   * owed brief that found nobody to reach is tried again on. */
  onRosterChanged(listener: () => void): () => void;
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
    deps.announce(
      paneId,
      teamBriefing(standing.team, standing.seat, standing.everySeat, { board: deps.boardOn() }),
    );
  };

  const sweep = (why: string): number => {
    const panes = deps.teamedPanes();
    for (const paneId of panes) restate(why)(paneId);
    return panes.length;
  };

  // The brief the teams are owed is the catalog's fact, held until a brief
  // reaches someone — so one owed before the restored deck hydrated (files
  // edited while KeepDeck was closed) waits for the first roster that has
  // anyone on it. Said reached only when it was; the word sent once per
  // catalog, as the next catalog, not this owner, says it was heard.
  let told: string | null = null;
  const briefOwed = () => {
    const owed = deps.rebriefOwed();
    if (owed === null || owed === told) return;
    if (sweep("the role catalog changed") === 0) return;
    told = owed;
    deps.rebriefed(owed);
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
    // One event, many panes: unlike the two signals above this one names
    // nobody, so the walk over the teamed panes lives here. `restate`
    // re-reads each standing, and standing context supersedes itself in
    // the queue — a pane that collects nothing meanwhile holds ONE
    // briefing, not a pile.
    deps.onCatalog(briefOwed),
    deps.onBoardChanged(() => {
      sweep("the board came or went");
    }),
    deps.onRosterChanged(briefOwed),
  ];

  return {
    dispose() {
      for (const unsubscribe of unsubscribes) unsubscribe();
    },
  };
}
