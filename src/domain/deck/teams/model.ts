/**
 * The team model: a piece of work in progress, named once, and — from
 * stage C on — the ONE directory every agent on it runs in.
 *
 * A team used to be nothing but a name written on each of its panes: the
 * workspace held panes, and "the team" was whichever panes happened to spell
 * the same name. That made the name the key to membership, so renaming a
 * team meant rewriting every member, and nothing could own anything on the
 * team's behalf — a directory, a create in flight, a roster with nobody on
 * it yet. A team is an object now. Panes hold its ID and their role; the
 * name lives here and is an ADDRESS people type, not a join key.
 *
 * Kept beside [`../panes/model`], not inside it, for the same reason the
 * pane model sits apart from its barrel: `Team` is a value the workspace
 * carries, and a workspace importing a barrel that re-exports the workspace
 * is a cycle waiting for an import order to decide whether the app boots.
 */
import type { WorktreeIntent } from "../panes/model";

/**
 * Where a team runs — ONE answer, and the only owner of a directory.
 *
 * Two placements name a directory: one the team is attached to (a worktree
 * the deck created, a project folder, or any other directory — the team does
 * not care which), or one still being created. A
 * team is never remote: that is a pane's own placement, until remote teams
 * are a decision of their own. A union cannot hold a directory beside a
 * create in flight, so neither the transitions nor the readers have to keep
 * them apart.
 */
export type TeamLocation =
  /** A directory the team owns or was attached to. `branch` is the worktree
   * branch when one was created or named; a team attached to a detached
   * checkout, or made for a session that recorded only a directory, has
   * none — and no consumer tells those two apart. Durable: worktree
   * ownership and cleanup key off it; the header's branch badge is runtime
   * state read from the directory, not this. */
  | { kind: "attached"; cwd: string; branch?: string }
  /** The worktree is still being created, or the create failed and waits for
   * Retry. No member's terminal mounts until it resolves. The intent is what
   * the create is (re)issued from; beside it sits the status of this
   * attempt, which never reaches disk — hydration stamps its own. */
  | {
      kind: "provisioning";
      intent: WorktreeIntent;
      /** Why the create failed; set flips the card from creating to failed. */
      error?: string;
      /** This card originates from a journal FORK — its store surgery runs as
       * a post-provision step held only in memory. Runtime-only, NEVER
       * persisted: a fork whose provisioning is interrupted by a restart is
       * dropped rather than restored as a plain retryable card (which would
       * Retry into a NON-fork team, silently losing the fork) — the user
       * re-forks from the journal. */
      fork?: true;
    };

/** The provisioning placement on its own — the card a team wears while its
 * worktree is created, in the shape the surfaces that draw it take. */
export type TeamProvisioning = Extract<TeamLocation, { kind: "provisioning" }>;

/** Which project folder a team's directory was verified through: the folder
 * itself, or a checkout registered in its repository. Evidence for later
 * checks, not a choice of place: the directory is the team's location. */
export interface TeamSource {
  folderId: string;
  /** Absent: the directory is the folder itself. */
  registration?: { checkout: string; admin: string };
}

export interface Team {
  /** Null for a directory nothing ties to a project folder: the team keeps
   * it, and nothing is granted on its account. Absent while the directory
   * is being made, and until the lifecycle has placed an older deck's teams. */
  source?: TeamSource | null;
  /** The join key every member holds, and what a mail address names —
   * `team-` and a random token, minted once by [`mintTeamId`] and kept
   * for the team's life. Never handed to another team: a disbanded team's
   * id frees nothing a later team could inherit (its task board, the
   * replies addressed to it). Older decks hold `team-N`; those stay valid. */
  id: string;
  /** The name people address the team by. Compared through [`teamNameKey`];
   * stored as it was written. Always present: a team the person did not
   * name gets [`autoTeamName`], the way a pane gets "Agent N". */
  name: string;
  /** The directory the team's agents run in, or the create heading for
   * one. Every team is born with it — a team without one is not a team, and
   * the deck reader takes a document holding one as damaged. */
  location: TeamLocation;
  /** Persisted keys this build doesn't know (written by a newer revision) —
   * carried verbatim so a save round-trip never strips them, as on a pane. */
  extras?: Record<string, unknown>;
}

/** The name a team is born with when the person leaves the field blank —
 * "Team N", by the "Agent N" precedent. A NAME only: the number says
 * nothing about the team's id, which is minted apart ([`mintTeamId`]) and
 * never read back out of a name. */
export function autoTeamName(n: number): string {
  return `Team ${n}`;
}

/**
 * The key two team names are compared by: trimmed, lower-cased.
 *
 * A name is a badge, stored as the person wrote it; the KEY is how every
 * question about it — "is this name taken", "which team did they mean" — is
 * answered, and it is answered here once. Comparison and storage are
 * different questions: the sites that spelled the comparison inline had
 * already drifted (one trimmed, one did not) by the time this was named, and
 * a hand-edited document with " api " beside "api" read as two teams to one
 * of them and one team to the other.
 */
export function teamNameKey(name: string): string {
  return name.trim().toLowerCase();
}
