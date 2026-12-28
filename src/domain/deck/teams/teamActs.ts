/** The lifecycle's team decisions, as read by menus and confirmation. */
import type { PaneSuspendRefusal, ResumeRequest } from "../panes";
import type { TeamGates } from "../../lifecycle";

/** A team act's verdict on the team's members, in member order. */
export interface TeamCohort<Skip> {
  /** The members the act takes. */
  take: string[];
  /** Why it leaves each of the others — what its refusal is made from. */
  skip: Skip[];
}

/** Both acts' verdicts on one team at once — what its menu offers, and
 * so what its doors will take — beside what the machine says the team's
 * own actions would meet (null before it has said). */
export interface TeamActs {
  suspend: TeamCohort<TeamSuspendSkip>;
  resume: TeamCohort<TeamResumeSkip>;
  gates: TeamGates | null;
}

export type TeamSuspendSkip = PaneSuspendRefusal | "settling";
export type TeamResumeSkip = Exclude<ResumeRequest, "resuming" | "gone"> | "waking" | "remote" | "blocked" | "settling";

/** Whom an act asked about `named` members takes now: those of them it
 * would still take — never one it was not asked about. What a confirm
 * counts and what its door then acts on, so the two cannot differ. */
export function stillTaken(cohort: Pick<TeamCohort<unknown>, "take">, named: readonly string[]): string[] {
  return cohort.take.filter((paneId) => named.includes(paneId));
}
