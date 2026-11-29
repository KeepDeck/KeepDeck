/**
 * What the role catalog's judges of a team say, in words: why a member was
 * not taken, why a roster is no team, and why a role was not changed. The
 * judges — `keepdeck-roles`'s roster functions — hand over codes and
 * addresses; every door that meets one says it through these, so a refusal
 * reads the same whichever door it came through.
 */
import { leadRole, peerRole, type ReassignRefusal } from "../domain/mail";
import type { RoleRefused } from "../ipc/generated/roles/RoleRefused";
import type { RosterProblem } from "../ipc/generated/roles/RosterProblem";

function refusedWords(why: RoleRefused, role: string): string {
  switch (why) {
    case "missing":
      return "a member joins a team under a role somebody names";
    case "taken":
      return `role "${role}" is taken on that team — a role is an address, so it has to be unique`;
    case "unknown":
      return `"${role}" is not a role this deck knows`;
    case "misfit":
      return `role "${role}" does not fit that team — a team is led (one lead, the working roles under it) or flat (peers only)`;
  }
}

/** Why a member was not taken under `role` and, given the addresses the
 * team is `open` to, what it would take instead. */
export function roleRefusalWords(why: RoleRefused, role: string, open?: readonly string[]): string {
  const base = refusedWords(why, role);
  if (open === undefined) return base;
  return open.length > 0
    ? `${base}; this team is open to ${open.join(", ")}`
    : `${base}; no role can join this team as its roster stands`;
}

/** Why a team's addresses make no team. */
export function rosterProblemWords(problem: RosterProblem): string {
  switch (problem.kind) {
    case "repeated":
      return `two members share the role "${problem.address}" — a role is an address, so it has to be unique`;
    case "unknown":
      return refusedWords("unknown", problem.address);
    case "mixed":
      return `a team is either led or flat: ${peerRole().id}s stand only with ${peerRole().id}s`;
    case "leaderless":
      return `a team needs one ${leadRole().id} — it is the member that hands out the work`;
  }
}

/** Why `ref`, of team `teamName`, was not given its role. */
export function reassignRefusalWords(refusal: ReassignRefusal<RosterProblem>, ref: string, teamName: string): string {
  switch (refusal.kind) {
    case "gone":
      return `${ref} is no longer on team "${teamName}"`;
    case "elsewhere":
      return `${ref} is on team "${refusal.team}", not on "${refusal.mine}" — a role is changed by the team that holds it`;
    case "roster":
      return rosterProblemWords(refusal.problem);
    case "notTaken":
      return `the deck did not take ${ref}'s new role — nothing was changed`;
  }
}
