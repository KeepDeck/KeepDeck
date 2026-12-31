/**
 * Why a data owner refused a command of the lifecycle machine: a kind and
 * its data, never words. The machine carries it untouched — into the
 * refused intent's answer, into its journal — and the page says it; so one
 * state reads the same on every surface, and no build's English is kept on
 * disk for another to show.
 */
import { isObjectLike, isOneOf } from "../json";

/** Why the role catalog did not take a member, as the machine journals it:
 * none was named, it is held, the catalog has no such role, or the team's
 * shape cannot take it. */
export type RoleRefusal = "missing" | "taken" | "unknown" | "misfit";

/** Why the team with the member on it would be no team, as the machine
 * journals a misfit's cause: the role catalog's roster problem, kept as its
 * code and data. */
export type TeamProblem =
  | { kind: "twoHeads" }
  | { kind: "repeated"; address: string }
  | { kind: "unknown"; name: string }
  | { kind: "mixed" }
  | { kind: "leaderless" };

export type OwnerRefusal =
  /** What the command changes is no longer on the deck. */
  | { kind: "gone"; what: "workspace" | "team" | "agent" }
  /** A draft the command carries could not be read. */
  | { kind: "unreadable"; what: "workspace" | "team" | "agent" }
  /** The deck did not take the change its own way: a write that did not land. */
  | { kind: "notTaken"; what: "team" | "agent" | "move" }
  /** The team already holds as many agents as a team may. */
  | { kind: "teamFull" }
  /** The role rule: the role named for the member, the roles still open on
   * the team when it says them, and a misfit's cause when it says it. */
  | { kind: "role"; why: RoleRefusal; role: string; open?: readonly string[]; problem?: TeamProblem }
  /** The conversation it resumes is open in another agent. */
  | { kind: "sessionHeld" }
  /** The binding being replaced cannot be confirmed on disk. */
  | { kind: "historyUnavailable" }
  /** A team's worktree settles only on its branch. */
  | { kind: "noBranch" }
  /** The owner carries no such command: KeepDeck asked the wrong one. */
  | { kind: "wrongOwner"; command: string }
  /** A continued conversation's plan, with nothing in this run asked to
   * continue that conversation: nothing to build it from. */
  | { kind: "notAsked" }
  /** Carrying it out failed; what failed is in the log. */
  | { kind: "failed" }
  /** None this build knows: an entry another build journaled. */
  | { kind: "unknown" };

/** The role catalog's no, as the owner answers it: the code the machine
 * journals, with the addresses the team is open to and a misfit's cause. */
export function roleRefused(why: RoleRefusal, role: string, open: readonly string[], problem?: TeamProblem): OwnerRefusal {
  return { kind: "role", why, role, open, ...(problem && { problem }) };
}

const WHATS = ["workspace", "team", "agent"] as const;
const ROLE_REFUSALS: readonly RoleRefusal[] = ["missing", "taken", "unknown", "misfit"];
const text = (value: unknown): value is string => typeof value === "string";
const UNKNOWN: OwnerRefusal = { kind: "unknown" };

/** A misfit's cause as it was journaled, or none for one this build cannot
 * read — an entry from before causes were kept says the misfit alone. */
function teamProblemOf(value: unknown): TeamProblem | undefined {
  if (!isObjectLike(value)) return undefined;
  switch (value.kind) {
    case "twoHeads":
    case "mixed":
    case "leaderless":
      return { kind: value.kind };
    case "repeated":
      return text(value.address) ? { kind: "repeated", address: value.address } : undefined;
    case "unknown":
      return text(value.name) ? { kind: "unknown", name: value.name } : undefined;
    default:
      return undefined;
  }
}

/** A refusal as the machine carried it back, read field by field: one this
 * build does not know is `unknown`, never a guess. */
export function ownerRefusalOf(why: unknown): OwnerRefusal {
  if (!isObjectLike(why)) return UNKNOWN;
  switch (why.kind) {
    case "gone":
    case "unreadable":
      return isOneOf(WHATS, why.what) ? { kind: why.kind, what: why.what } : UNKNOWN;
    case "notTaken":
      return isOneOf(["team", "agent", "move"] as const, why.what) ? { kind: "notTaken", what: why.what } : UNKNOWN;
    case "role": {
      if (!isOneOf(ROLE_REFUSALS, why.why) || !text(why.role)) return UNKNOWN;
      const open = why.open;
      const problem = why.why === "misfit" ? teamProblemOf(why.problem) : undefined;
      const said = { kind: "role" as const, why: why.why, role: why.role, ...(problem && { problem }) };
      if (open === undefined) return said;
      return Array.isArray(open) && open.every(text) ? { ...said, open } : UNKNOWN;
    }
    case "wrongOwner":
      return text(why.command) ? { kind: "wrongOwner", command: why.command } : UNKNOWN;
    case "teamFull":
    case "historyUnavailable":
    case "sessionHeld":
    case "noBranch":
    case "notAsked":
    case "failed":
      return { kind: why.kind };
    default:
      return UNKNOWN;
  }
}
