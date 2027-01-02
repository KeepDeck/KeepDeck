import type { ResumeIssue } from "../ipc/generated/lifecycle/ResumeIssue";
import { formatAge } from "./format";

/** The lifecycle answer, or a request still pending on the page. */
export type ResumeBlock = ResumeIssue | "checking" | null;

const ISSUE_WORDS: Record<ResumeIssue, string> = {
  unavailable: "resume is unavailable for this team",
  "no-cwd": "no recorded directory — fork instead",
  claimed: "already in a pane",
  "busy-outside": "running in the background — fork a copy to continue here",
  "dir-gone": "directory is gone — fork instead",
  elsewhere: "recorded in another directory — fork a copy into this team",
};

/** Why a session cannot be resumed here, in the words every surface that
 * offers a resume uses — null when it can. */
export function resumeBlockReason(block: ResumeBlock): string | null {
  if (block === null) return null;
  return block === "checking" ? "checking whether this session can resume…" : ISSUE_WORDS[block];
}

const PICK_CHECKING = "Checking whether this session can resume…";
const pickRefused = (reason: string) => `Can't resume: ${reason}`;

/** In the member dialog, about the picked session: the check, then what it
 * answered. */
export interface ResumePickView {
  kind: "checking" | "ready" | "refused";
  text: string;
  /** What else may stand on a line of its own: it is as tall as the tallest of
   * them. A ready line stays one line, whatever its path. */
  alternatives: readonly string[];
}

export function resumePickView(block: ResumeBlock, cwd: string): ResumePickView {
  const alternatives = [PICK_CHECKING, ...Object.values(ISSUE_WORDS).map(pickRefused)];
  if (block === null) return { kind: "ready", text: `✓ Resumes in ${cwd}`, alternatives };
  if (block === "checking") return { kind: "checking", text: PICK_CHECKING, alternatives };
  return { kind: "refused", text: pickRefused(ISSUE_WORDS[block]), alternatives };
}

/** The picked session's second line in the list. The answer comes first: it is
 * the age that a narrow row cuts. */
export function resumePickLine(view: ResumePickView, mtime: number, now: number): string {
  return `${view.text} · ${formatAge(mtime, now)}`;
}

export interface ResumeActionView {
  disabled: boolean;
  title: string;
}

/** A session row's Resume button: held back with its reason, or saying
 * where the session resumes. */
export function resumeActionView(block: ResumeBlock, cwd: string): ResumeActionView {
  const reason = resumeBlockReason(block);
  return reason === null ? { disabled: false, title: `Resume in ${cwd}` } : { disabled: true, title: reason };
}

/** Under a fork's list: which session the copy is made of — the picked one
 * may be off the page, as a card's own session opened here is. */
export function forkPickLine(handle: { title?: string; sessionId: string }): string {
  return `✓ Forks ${handle.title ?? handle.sessionId} into this team`;
}

/** A session row's actions — which it offers, and how each reads. */
export interface SessionRowActionsView {
  /** Null when the row offers no Resume at all. */
  resume: (ResumeActionView & { label: string }) | null;
  /** Null when the row offers no Fork. */
  fork: { label: string; title: string } | null;
}

interface SessionOffer {
  resume: { block: ResumeBlock } | null;
  fork: boolean;
}

export function sessionOffer(
  capabilities: { resume: boolean; fork: boolean },
  wrongOwner: boolean,
  block: ResumeBlock,
): SessionOffer {
  if (wrongOwner) return { resume: null, fork: false };
  return { resume: capabilities.resume ? { block } : null, fork: capabilities.fork };
}

export function sessionRowActionsView(offer: SessionOffer, cwd: string): SessionRowActionsView {
  return {
    resume: offer.resume ? { label: "Resume", ...resumeActionView(offer.resume.block, cwd) } : null,
    fork: offer.fork ? { label: "Fork", title: "Fork — a new conversation continuing from this session" } : null,
  };
}
