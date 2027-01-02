/**
 * What closing will actually do, in the dialog's own words — the copy, and
 * nothing else: the close sentence, the background-carrier note, and what a
 * close's cleanup that left a worktree behind says.
 *
 * Kept apart from the flow that shows it because the sentence has its own
 * history of being wrong (see [`closeMessageFor`]) and its own reason to
 * change; here it is addressable without a workspace and a render. It reads
 * the slice of a pending close it needs ([`CloseWordsTarget`]) — the flow's
 * `ClosingTarget` is one — and never reaches into the app.
 */

/** The late-painted carrier line: set only when the registry's answer
 * WARNS ("background" proven, or the ask failed = "unknown"). A "none"
 * answer never sets it — the ordinary close's text stays untouched to the
 * character and the dialog does not even re-render. */
export type CarrierNote = { kind: "background" } | { kind: "unknown" };

/** The facts of a pending close the sentence reads. */
export type CloseWordsTarget =
  | {
      kind: "agent";
      pane: { provisioning: boolean; stopped: boolean; canSuspend: boolean; rising: boolean };
      /** The team this pane is the last member of, with the folders its
       * disband would offer; null otherwise. */
      last: { name: string; folders: readonly { stays?: boolean }[] } | null;
    }
  | { kind: "team"; count: number }
  | { kind: "workspace"; count: number };

/** The heading for the target whose close the person is confirming. */
export type CloseTitleTarget =
  | { kind: "agent"; label: string }
  | { kind: "team"; name: string }
  | { kind: "workspace"; name: string };

export function closeTitleFor(closing: CloseTitleTarget): string {
  switch (closing.kind) {
    case "agent":
      return `Close agent "${closing.label}"?`;
    case "team":
      return `Disband team "${closing.name}"?`;
    case "workspace":
      return `Close project "${closing.name}"?`;
  }
}

/** What closing a project erases, whether or not it has agents. Worktrees
 * are not named here: the dialog's checkbox decides about them. */
const PROJECT_ERASED =
  "Closing permanently deletes this project’s KeepDeck data, including its teams, task board, artifacts and project MCP servers. Shared resources stay; only their links to this project are removed.";

/** The sentence about the sessions a close of `count` agents ends, of
 * which `running` still hold one. Only the agents that actually HOLD a
 * session are counted as losing one. "Stopped" is not the word for all of
 * the rest — a pane on its way up has no session YET, and one mid-create
 * has never had one — so the none-running case says what is true of every
 * way of having none, rather than branching on a distinction this sentence
 * does not need. */
function sessionsEnded(count: number, running: number, removes: string): string {
  if (running === 0) {
    return count === 1
      ? `This ends no session; ${removes} removes 1 agent.`
      : `This ends no sessions; ${removes} removes ${count} agents.`;
  }
  return running === 1
    ? "This ends 1 agent and its session."
    : `This ends ${running} agents and their sessions.`;
}

/**
 * What closing will actually do, in the dialog's own words.
 *
 * A pure function rather than a hook-body expression: the sentence has been
 * wrong three times — it promised to delete a worktree the default path
 * keeps, to end sessions of agents that were already stopped, and to end one
 * a pane had never opened — and every correction was verified only by driving
 * the whole hook. Here the table is addressable on its own, so a case can be
 * pinned without a workspace, a probe and a render.
 */
export function closeMessageFor(
  closing: CloseWordsTarget | null,
  /** For a team or workspace close: how many of its agents still hold a
   * session. The only fact this cannot take from the snapshot, because
   * such a close is about panes it does not name individually. */
  runningAgents: number,
  /** The late-arriving carrier line, painted when the registry answers —
   * null until then (and forever, on an ordinary "none"). */
  carrier: CarrierNote | null = null,
): string {
  if (!closing) return "";
  // The carrier note's text, per branch: one conversation vs at least one.
  // An unreachable registry warns too — skipping the warning on a failed
  // question returns the harm whole.
  const note =
    carrier === null
      ? ""
      : carrier.kind === "background"
        ? closing.kind === "agent"
          ? "\nIts conversation is carried by a background agent — closing removes the pane, not the work. To stop the work, use the CLI's own agents screen."
          : "\nAt least one conversation is carried by a background agent — closing removes the panes, not the work. To stop it, use the CLI's own agents screen."
        : closing.kind === "agent"
          ? "\nIts conversation may still be carried by a background agent (the live registry could not be reached) — closing removes the pane, not any work in progress."
          : "\nAt least one conversation may still be carried by a background agent (the live registry could not be reached) — closing removes the panes, not any work in progress.";
  if (closing.kind === "workspace") {
    const agents =
      closing.count === 0
        ? "This project has no agents."
        : sessionsEnded(closing.count, runningAgents, "closing");
    return `${PROJECT_ERASED}\n${agents}${note}`;
  }
  if (closing.kind === "team") {
    if (closing.count === 0) {
      return "This team has no agents; disbanding removes the team." + note;
    }
    return (
      sessionsEnded(closing.count, runningAgents, "disbanding") +
      " The team is removed." +
      note
    );
  }
  const facts = closing.pane;
  // The last member's dialog says what each verb does to the team — once,
  // ahead of the pane's own sentence, whatever state the pane is in.
  const verbs = closing.last
    ? `It is the last agent on “${closing.last.name}”. Disbanding removes the team as well; closing the agent alone keeps the team and its directory.\n`
    : "";
  // Never ran: no session to end, and nothing to suspend.
  if (facts.provisioning) return verbs + "Its worktree is still being created.";
  // A stopped pane has no session to end, and saying so would contradict the
  // card the user is looking at. Whether the worktree survives is the
  // checkbox's business, not this sentence's.
  if (facts.stopped) return verbs + "It is stopped; closing removes the pane." + note;
  const alternative = facts.canSuspend
    ? closing.last?.folders.some((folder) => !folder.stays)
      ? "\nSuspending stops the agent instead, keeping the pane, its worktree and its session."
      : "\nSuspending stops the agent instead, keeping the pane and its session."
    : "";
  // A pane on its way up has no session YET — promising to end one, while the
  // line below offers to keep "its session", described a pane that does not
  // exist in either direction.
  const opening = facts.rising
    ? "It is starting up; closing removes the pane."
    : "Its terminal session will be ended.";
  return verbs + opening + alternative + note;
}

/** A worktree left in place, in one line: what names it, and why. */
function leftLine(name: string, why: string): string {
  return `${name}: ${why}`;
}

/** The notice the lifecycle leaves when a close's cleanup could not delete a
 * worktree: the folder, and the reason the cleanup was given. */
export function worktreeNotDeletedNotice(path: string, reason: string): { title: string; body: string } {
  const why = reason === "git_worktree_changed"
    ? "KeepDeck couldn’t verify that this was the same worktree. Check the folder before trying again."
    : reason;
  return { title: "Failed to delete worktree", body: leftLine(path, why) };
}

export function worktreeRecoveryNotice(path: string, partial: boolean): { title: string; body: string } {
  return {
    title: partial ? "Worktree operation partially completed" : "Worktree result unknown",
    body: `KeepDeck did not repeat the operation after restart. Check ${path} before trying again.`,
  };
}
