/**
 * What the role catalog's judges of a team say, in words: why a member was
 * not taken, why a roster is no team, why a role was not changed, and why
 * an agent may not start another, or control one. The
 * judges — `keepdeck-roles`'s roster functions — hand over codes and
 * addresses; every door that meets one says it through these, so a refusal
 * reads the same whichever door it came through.
 */
import { headAddress, peerRole, type ReassignRefusal } from "../domain/mail";
import type { ControlRefusal } from "../ipc/generated/roles/ControlRefusal";
import type { PowerRefusal } from "../ipc/generated/roles/PowerRefusal";
import type { RoleRefusal } from "../ipc/generated/roles/RoleRefusal";
import type { RoleRefused } from "../ipc/generated/roles/RoleRefused";
import type { RosterProblem } from "../ipc/generated/roles/RosterProblem";
import type { SpawnRefusal } from "../ipc/generated/roles/SpawnRefusal";
import { powerRefusalWords } from "./roleCatalogWords";
import { STANDING_WORDS } from "./rolePlaceView";

function refusedWords(why: RoleRefused["kind"], role: string, problem?: RosterProblem): string {
  switch (why) {
    case "missing":
      return "a member joins a team under a role somebody names";
    case "taken":
      return `"${role}" is taken on that team — an address is one member, so it has to be unique`;
    case "unknown":
      return `"${role}" is not a role this deck knows`;
    case "misfit":
      return problem
        ? `role "${role}" does not fit that team — ${rosterProblemWords(problem)}`
        : `role "${role}" does not fit that team — a team is led (one head, the working roles under it) or flat (peers only)`;
  }
}

/** Why a member was not taken under `role` — a misfit with its cause when
 * that is known — and, given the addresses the team is `open` to, what it
 * would take instead. */
export function roleRefusalWords(why: RoleRefused["kind"], role: string, open?: readonly string[], problem?: RosterProblem): string {
  const base = refusedWords(why, role, problem);
  if (open === undefined) return base;
  return open.length > 0
    ? `${base}; this team is open to ${open.join(", ")}`
    : `${base}; no role can join this team as its roster stands`;
}

/** Why a team's seats make no team. */
export function rosterProblemWords(problem: RosterProblem): string {
  switch (problem.kind) {
    case "twoHeads":
      return `a team has one head, at ${headAddress()} — two members would sit there`;
    case "repeated":
      return `two members share the address "${problem.address}" — an address is one member, so it has to be unique`;
    case "unknown":
      return refusedWords("unknown", problem.name);
    case "mixed":
      return `a team is either led or flat: ${peerRole().pseudonym}s stand only with ${peerRole().pseudonym}s`;
    case "leaderless":
      return `a team needs one ${headAddress()} — it is the member that hands out the work`;
  }
}

/** Why the catalog did not take a member, with what the team would take
 * instead. */
export function roleRefusalOf(refusal: RoleRefusal): string {
  const problem = refusal.why.kind === "misfit" ? refusal.why.problem : undefined;
  return roleRefusalWords(refusal.why.kind, refusal.address, refusal.open.map((open) => open.address), problem);
}

/** Why an agent may not start the one it asked for: what its role does not
 * grant or would hand on beyond its own, a team that is not its own, or a
 * role standing elsewhere than its own does not lead to. */
export function spawnRefusalWords(refusal: SpawnRefusal): string {
  switch (refusal.kind) {
    case "power":
      return powerRefusalWords(refusal.refusal);
    case "otherTeam":
      return "an agent adds agents to its own team only";
    case "refused":
      return roleRefusalOf(refusal.refusal);
    case "otherStanding":
      return `a role that does not lead starts only roles that stand as it does — yours ${STANDING_WORDS[refusal.own]}, and the one asked ${STANDING_WORDS[refusal.asked]}`;
  }
}

/** Why an agent may not control the agent or the team it named. */
export function controlRefusalWords(refusal: ControlRefusal): string {
  switch (refusal.kind) {
    case "power":
      return powerRefusalWords(refusal.refusal);
    case "otherTeam":
      return "an agent controls its own team only";
  }
}

/** Why `ref`, of team `teamName`, was not given its role. */
export function reassignRefusalWords(refusal: ReassignRefusal<RoleRefusal, PowerRefusal>, ref: string, teamName: string): string {
  switch (refusal.kind) {
    case "gone":
      return `${ref} is no longer on team "${teamName}"`;
    case "elsewhere":
      return `${ref} is on team "${refusal.team}", not on "${refusal.mine}" — a role is changed by the team that holds it`;
    case "refused":
      return roleRefusalOf(refusal.refusal);
    case "power":
      return powerRefusalWords(refusal.refusal);
    case "launchFailed":
      return `The new role for ${ref} was saved, but the replacement session failed. Check the pane before retrying.`;
    case "selfBusy":
      return "Changing your own role would interrupt this turn. Ask the user or another authorized teammate to change it while you are idle.";
    case "busy":
      return `${ref} is busy or has no confirmed idle state. Wait for the turn to finish before changing roles.`;
    case "unknown":
      return `Could not confirm the role change for ${ref}. Check the team before retrying.`;
    case "notTaken":
      return `The deck could not apply the new role for ${ref}. Check the pane before retrying.`;
  }
}
