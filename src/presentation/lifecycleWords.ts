/**
 * What the lifecycle says when it does not do what was asked: one sentence
 * per refusal kind, and one for each way the waiting door comes back with no
 * answer. Rust hands over kinds and data, never English; every surface that
 * sends an intent says these words, so the same state reads the same
 * everywhere. Each kind has its own sentence — none is borrowed from a
 * neighbour that merely sounds close.
 */
import { TEAM_FULL_MESSAGE } from "../domain/deck";
import type { AgentRestartMode } from "../domain/agents";
import { ownerRefusalOf, type IntentOutcome, type NoAnswer, type OwnerRefusal, type Refusal, type Standing } from "../domain/lifecycle";
import { sessionHeldText } from "./resumeWords";
import { roleRefusalWords } from "./rosterWords";
import type { WakeFailure } from "../ipc/generated/lifecycle/WakeFailure";

export function provisioningFailureText(reason: string): string {
  switch (reason) {
    case "git_base_replaced":
      return "A Git replacement changes the selected base. Review the repository’s replacement refs or choose another base.";
    case "git_base_unavailable":
      return "Git could not verify the selected base. Check that the commit and its files are available locally, then retry.";
    default:
      return reason;
  }
}

export const worktreesUnavailable = "KeepDeck could not verify the project’s worktrees. Check its folders and try again.";

export function refusalText(refusal: Refusal): string {
  switch (refusal.kind) {
    case "alreadyClosing":
      return "It is already being closed.";
    case "busy":
      return "Something else is being done to it right now — try again once that has finished.";
    case "notFound":
      return "It is no longer there.";
    case "barrierUp":
      return "KeepDeck is still finishing what its last run left undone — try again in a moment.";
    case "journalUnavailable":
      return "KeepDeck could not write this down before starting it, so nothing was done.";
    case "journalStuck":
      return "KeepDeck could not write this down, nor take back what it wrote — it may still be done when KeepDeck next starts.";
    case "locationHeld":
      return "That place is taken — by a team, a creation, a cleanup not yet finished, or something already on disk.";
    case "targetLeaving":
      return "It is on its way out.";
    case "archived":
      return "Its project is archived.";
    case "projectNameRequired":
      return "Enter a project name.";
    case "folderUnavailable":
      return `KeepDeck could not verify ${refusal.path}. Check the folder and try again.`;
    case "duplicateFolder":
      return `${refusal.path} is already in this project.`;
    case "linkedFolder":
      return `${refusal.path} is a linked worktree. Choose a folder in the main checkout.`;
    case "workspaceChanged":
      return "The project changed while you were editing it. Check its settings and try again.";
    case "blankCwd":
      return "A project folder path cannot be blank.";
    case "relativeCwd":
      return "The working directory must be a full path.";
    case "directoryRequired":
      return "Choose a working directory using the full path of a project folder or an existing linked worktree.";
    case "ambiguousDirectory":
      return `More than one project folder matches ${refusal.path}. Choose a directory with a single matching folder.`;
    case "markTooLong":
      return "A mark holds at most two characters.";
    case "worktreeNotCreated":
      return `The worktree at ${refusal.path} was not created, and the team stays where it was. ${provisioningFailureText(refusal.reason)}`;
    case "teamNotMoved":
      return `KeepDeck could not finish the change, and the team stays where it was. A new worktree may be at ${refusal.path}. Check it before you use that path again.`;
    case "alreadyUp":
      return "It is already running.";
    case "cannotStop":
      return "This agent cannot be stopped in its current state.";
    case "cannotSuspend":
      return "This agent cannot be suspended in its current state.";
    case "agentUnavailable":
      return "No installed agent can start it.";
    case "provisioning":
      return "Its team's folder is not made yet.";
    case "sessionsDown":
      return "KeepDeck lost control of its sessions — nothing starts until it restarts.";
    case "forkStepExpired":
      return "The agent did not prepare the fork in time; nothing of it was kept.";
    case "planExpired":
      return "The agent did not prepare the resume in time, so the conversation was not resumed.";
    case "forkUnfinished":
      return "The fork did not finish, so nothing of it was kept.";
    case "changed":
      return "It changed while you were deciding — an agent joined it, or there is more to delete. Nothing was closed; look at it again.";
    case "rejected":
      return ownerRefusalText(ownerRefusalOf(refusal.why));
  }
}

/** What a person calls the thing an owner's refusal names. */
const OWNED_NOUN = { workspace: "project", team: "team", agent: "agent" } as const;

/** An owner's refusal, said by its kind. */
export function ownerRefusalText(refusal: OwnerRefusal): string {
  switch (refusal.kind) {
    case "gone":
      return `That ${OWNED_NOUN[refusal.what]} is gone.`;
    case "unreadable":
      return `The new ${OWNED_NOUN[refusal.what]}'s details could not be read, so nothing was added.`;
    case "notTaken":
      return refusal.what === "move" ? "The deck did not take the move." : `The deck did not take the new ${refusal.what}.`;
    case "teamFull":
      return TEAM_FULL_MESSAGE;
    case "role":
      return roleRefusalWords(refusal.why, refusal.role, refusal.open, refusal.problem);
    case "historyUnavailable":
      return "KeepDeck couldn’t verify the saved conversation in history. Try again after it’s saved.";
    case "sessionHeld":
      return sessionHeldText();
    case "noBranch":
      return "A team's worktree settles only on its own branch, and none was named.";
    case "wrongOwner":
      return "KeepDeck sent this to the wrong place, so nothing was done.";
    case "notAsked":
      return "Nothing in this run of KeepDeck asked to continue that conversation, so it was not carried on.";
    case "failed":
      return "It could not be done — KeepDeck's log says why.";
    case "unknown":
      return "It was refused.";
  }
}

/** The waiting door's word when the machine gave no answer. */
export function noAnswerText(reply: NoAnswer): string {
  switch (reply.kind) {
    case "unavailable":
      return "KeepDeck's lifecycle is not running, so nothing was done.";
    case "unknown":
      return "KeepDeck's lifecycle stopped before it answered — whether this was done shows once KeepDeck restarts.";
  }
}

/** Why an intent did not go ahead, in the words every surface says — null
 * for one the machine took on. */
export function intentOutcomeText(outcome: IntentOutcome): string | null {
  switch (outcome.kind) {
    case "accepted":
      return null;
    case "refused":
      return refusalText(outcome.refusal);
    case "unanswered":
      return noAnswerText(outcome.reply);
  }
}

export function restartOutcomeText(outcome: IntentOutcome, mode: AgentRestartMode): string | null {
  if (outcome.kind === "refused") {
    switch (outcome.refusal.kind) {
      case "agentUnavailable":
        return mode === "resume"
          ? "This agent cannot resume the selected conversation."
          : "This agent is unavailable to start a new session.";
      case "changed":
        return "The agent or conversation changed. Check the pane before trying again.";
      case "provisioning":
        return "KeepDeck couldn’t verify the team folder. Check that the folder exists and is accessible.";
    }
  }
  return intentOutcomeText(outcome);
}

export function agentIntentOutcomeText(outcome: IntentOutcome, label: string): string | null {
  const reason = intentOutcomeText(outcome);
  return reason === null ? null : `${label} — ${reason}`;
}

/** Why an agent did not start, for a person: a code in its sentence, any
 * other text as it came. */
export function startFailureText(why: string): string {
  switch (why) {
    case "model-choice-not-carried":
    case "model-command-refused":
      return "This agent did not accept the chosen model. Try again or start a new agent with another model.";
    default:
      return why;
  }
}

/** What the card of a wake by request that failed says, by what of it
 * failed: for its plan, its attempt's own why when the build gave one that
 * says anything — a blank one is no why. */
export function wakeFailedText(failed: WakeFailure, why: string | null): string {
  switch (failed) {
    case "plan":
      if (why === "resume-command-refused") return "The plugin cannot run its resume command. Your conversation is still saved.";
      return why !== null && why.trim() !== "" ? startFailureText(why) : "Its resume plan could not be prepared.";
    case "folder":
      return "Its folder could not be looked at.";
    case "folderGone":
      return "Its folder is gone.";
  }
}

/** What the lifecycle says once about KeepDeck's work as a whole. */
export function standingNotice(standing: Standing): { title: string; body: string } {
  switch (standing) {
    case "sessionsDown":
      return {
        title: "KeepDeck lost control of its sessions",
        body: "Nothing starts or closes here — not even a terminal — until KeepDeck restarts.",
      };
    case "stopped":
      return {
        title: "KeepDeck's lifecycle stopped",
        body: "Agents, teams and projects can no longer start or close — not even a terminal — until KeepDeck restarts.",
      };
  }
}

export const terminalWorkspaceChanged =
  "The active project changed before launch. Return to the original project and try again.";
