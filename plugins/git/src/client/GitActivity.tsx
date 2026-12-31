import type { GitFailure } from "@keepdeck/plugin-api";
import { Button, ChevronDownIcon, ChevronUpIcon } from "@keepdeck/ui-kit";
import { useId, useRef, useState } from "react";
import { branchLabels, indexRefusals, remoteLabels, sharedProblems, stashLabels, worktreeLabels, type Entry } from "./activity";
import { gitName } from "./names";
import type { SessionState } from "./session";
import "./activity.css";

export const reasons = {
  ...sharedProblems,
  busy: "The index is busy. Wait for Git to finish, then refresh.",
  changed: "The checkout changed. Refresh before trying again.",
  stale: "Changes are out of date. Check the refreshed file list.",
  revoked: "The working directory is no longer available.",
  notCheckout: "Open the root of the working tree.",
  unavailable: "Git couldn’t update this selection. Check the files and repository settings.",
  unknown: "Result unknown. Check the index before trying again.",
} satisfies Record<GitFailure | "unknown", string>;

export const pushJournalFailure = "Couldn’t save the recovery record. Nothing was pushed.";

const recoveryText = {
  before: "The index matched its original state on open.",
  after: "The index matched the prepared changes on open.",
  diverged: "The index or checkout differed on open.",
  unknown: "Couldn’t verify the index on open.",
};

function indexObservation(status: "same" | "changed" | "unknown" | undefined) {
  return status === "same" ? "index unchanged" : status === "changed" ? "index changed" : "index unverified";
}

function observationText({ observed, index }: NonNullable<Extract<Entry, { action: "operation" }>["observation"]>) {
  const head = {
    original: "HEAD matched the previous commit", target: "HEAD matched the target",
    other: "HEAD pointed elsewhere", unknown: "HEAD unverified",
  }[observed] ?? "HEAD unverified";
  return "On open, " + head + ", " + indexObservation(index) + ". Check the working tree before retrying.";
}

function describe(entry: Entry) {
  if (entry.action === "operation") {
    const name = { ...stashLabels, ...remoteLabels, renameRemote: remoteLabels.rename, ...branchLabels,
      "worktree.create": worktreeLabels.create, "worktree.detach": worktreeLabels.detach,
      "worktree.move": worktreeLabels.move, "worktree.remove": worktreeLabels.remove,
      "worktree.lock": worktreeLabels.lock, "worktree.unlock": worktreeLabels.unlock,
      resolve: "Resolve file", continue: "Continue", skip: "Skip", abort: "Abort",
      initSubmodule: "Initialize submodule", updateSubmodule: "Update submodule",
      initRepository: "Init in the original folder", cloneRepository: "Clone into the original folder",
      discard: "Discard changes", restoreDiscard: "Restore discarded changes",
      reset: "Reset", restoreReset: "Restore reset point",
      createTag: "Create tag", deleteTag: "Delete local tag",
      publishBranch: "Push branch", forceBranch: "Force push with lease", publishTag: "Publish tag", deleteRemoteTag: "Delete remote tag", deleteRemoteBranch: "Delete remote branch",
      clearRewrite: "Clear interrupted rebase",
      pull: "Pull",
      fetch: entry.fetchRemote ? "Fetch · " + gitName(entry.fetchRemote) : "Fetch",
      merge: "Merge", rebase: "Rebase", cherryPick: "Cherry-pick", revert: "Revert" }[entry.command];
    if (entry.sync) {
      const { fetched, updated, failure } = entry.sync;
      const sources = fetched.length ? " · " + fetched.map(item => gitName(item)).join(", ") : "";
      if (entry.outcome === "empty") return name + sources + " · Already up to date.";
      if (entry.outcome === "partial") {
        return name + " · Fetched " + fetched.map(item => gitName(item)).join(", ") +
          (entry.command === "pull" ? ". Integration incomplete." : ". Batch incomplete.") +
          (failure ? " " + reasons[failure] : "") +
          (entry.observation ? " " + observationText(entry.observation) : "");
      }
      if (entry.outcome === "completed" && entry.command === "fetch") {
        return name + sources + " · Updated " + updated + (updated === 1 ? " ref." : " refs.");
      }
    }
    if (entry.recovered && entry.outcome === "partial") {
      return entry.command === "pull" ? "Pull · Tracking refs updated. Integration not confirmed."
        : "Fetch all · Some tracking refs updated. Batch completion not confirmed.";
    }
    if (entry.command === "clearRewrite" && entry.outcome === "completed") {
      return "Interruption cleared. The rebase outcome remains unknown.";
    }
    if (entry.outcome === "completed" && entry.command === "applyStash") {
      return entry.recovered ? "Stash previously applied and kept" : "Stash applied and kept";
    }
    if (entry.command === "publishBranch" || entry.command === "forceBranch" || entry.command === "publishTag" ||
        entry.command === "deleteRemoteTag" || entry.command === "deleteRemoteBranch") {
      if (entry.outcome === "completed") {
        if (entry.recovered) return name + " · Previously accepted by the server";
        return name + " · Accepted by the server" +
          (entry.sync ? ". Fetch from the upstream remote to refresh the outgoing count." : "");
      }
      if (entry.command === "publishBranch" && entry.outcome === "remoteMissing") {
        return name + " · The server didn’t list the destination branch. Nothing was pushed. Choose Review outgoing commits under the Push arrow to check before creating it.";
      }
      if (entry.outcome === "indexJournal") return name + " · " + pushJournalFailure;
      if (entry.outcome === "unknown") return name + " · Server update not confirmed. Inspect the push destination before trying again.";
    }
    // Older receipts recorded acceptance even when Git stopped at a conflict.
    if (entry.outcome === "completed" && entry.recovered &&
        (entry.command === "merge" || entry.command === "rebase" || entry.command === "continue" || entry.command === "skip")) {
      return name + " · Git accepted the command.";
    }
    if (entry.outcome === "completed") return name + (entry.recovered ? " · Previously applied" : " · Applied");
    if (entry.outcome === "empty") return name + " · No changes to apply. No commit was created.";
    if (entry.outcome === "paused") return name + " · Interactive rebase paused.";
    if (entry.outcome === "conflict") return name + " · Git stopped at a conflict.";
    if ((entry.command === "initRepository" || entry.command === "cloneRepository")
        && (entry.outcome === "partial" || entry.outcome === "unknown")) {
      return name + (entry.outcome === "partial" ? " · Partially installed." : " · Installation unconfirmed.")
        + " Inspect the folder before trying again.";
    }
    if (entry.outcome === "partial") return name + " · Partially applied. Check the directory and branch before retrying.";
    if ((entry.command === "initSubmodule" || entry.command === "updateSubmodule") && entry.outcome === "unknown") {
      return name + " · Unconfirmed. Open Activity for the target commit. Check the checkout and registration before trying again.";
    }
    if ((entry.command === "discard" || entry.command === "restoreDiscard") && entry.outcome === "unknown") {
      return name + " · Unconfirmed. Check working files and saved copies before trying again.";
    }
    if ((entry.command === "dropStash" || entry.command === "popStash") && entry.outcome === "unknown") {
      return name + " · Unconfirmed. Do not retry. Check refs/stash, its reflog and working files. Open Activity for recovery.";
    }
    if (entry.command in stashLabels && entry.outcome === "unknown") {
      return name + " · Update unconfirmed. Check the stash list, index and working tree before trying again.";
    }
    if (entry.command === "fetch" && entry.outcome === "unknown") {
      if (entry.recovered === "before") return name + " · Tracking refs matched their previous values on open.";
      if (entry.recovered === "after") return name + " · Tracking refs matched the approved changes on open.";
      if (entry.recovered === "diverged") return name + " · Tracking refs changed again. Check the graph.";
      return name + " · Update not confirmed. Check the tracking refs.";
    }
    if (entry.observation) return name + " unconfirmed. " + observationText(entry.observation);
    if (entry.outcome === "unknown") return name + " · Not confirmed. Check the files and operation before retrying.";
    if (entry.outcome === "failed") return name + " · Previous attempt failed.";
    if (entry.outcome === "resolutionUnsupported") return "This choice can’t be applied safely. Resolve the file in a terminal.";
    return name + " · " + reasons[entry.outcome];
  }
  if (entry.action === "commit") {
    const oid = entry.oid?.slice(0, 10);
    if (entry.outcome === "applied") return (entry.recovered ? "Previous commit " : "Committed ") + oid;
    if (entry.outcome === "failed") return "Previous commit failed. Check the staged changes.";
    if (entry.outcome === "unknown") {
      if (!entry.recovered) return "Commit result unknown. Check history before trying again.";
      const head = entry.recovered === "after" ? "HEAD matched " + oid
        : entry.recovered === "before" ? "HEAD matched its previous state"
        : entry.recovered === "diverged" ? "checkout differed from both states"
        : "HEAD unverified";
      const index = indexObservation(entry.index);
      return "Commit unconfirmed. On open, " + head + ", " + index + ". Check history before retrying.";
    }
    if (entry.outcome === "indexJournal") return "Couldn’t save the recovery record. No commit was published.";
    if (entry.outcome === "unavailable") return "Couldn’t create the commit. Check your Git settings.";
    return "Commit · " + reasons[entry.outcome];
  }
  const { action, count, unit, outcome, recovered } = entry;
  const amount = count + (unit === "lines" ? " line" : " file") + (count === 1 ? "" : "s");
  if (outcome === "applied") return (recovered ? "Previous operation · " : "") + (action === "stage" ? "Staged " : "Unstaged ") + amount;
  const name = (action === "stage" ? "Stage " : "Unstage ") + amount;
  if (outcome === "failed") return name + " · Previous operation failed.";
  if (recovered && recovered !== "applied" && recovered !== "failed") {
    return name + " · Result unknown. " + recoveryText[recovered];
  }
  if (outcome === "indexUnsupported" && unit === "lines") {
    const hint = action === "stage" ? "Check the diff, Git attributes and free disk space."
      : "Check the selected lines and line endings.";
    return name + " · Verification failed. " + hint;
  }
  if (outcome === "indexTooLarge" && (count === 1 || unit === "lines")) return name + " · File or index too large. Use Git in a terminal.";
  return name + " · " + (outcome === "cancelled" ? "Cancelled" : reasons[outcome]);
}

const time = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit", second: "2-digit" });

export function GitActivity({ index, recent = [], cancel, refresh, loading, showCommit, previous }: Pick<SessionState, "index" | "recent" | "loading"> & {
  cancel(): void;
  refresh(): void;
  showCommit?: () => void;
  previous?(oid: string): (() => void) | undefined;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const toggle = useRef<HTMLButtonElement>(null);
  const last = recent[0];
  if (!index && !last) return null;
  const text = !index ? describe(last)
    : index.kind === "cancelling" ? "Cancelling…"
    : index.kind === "publishing" ? "Updating the index…"
    : index.action === "stage" ? "Preparing to stage…" : "Preparing to unstage…";
  const expanded = open && !!last;
  function previousHead(oid: string) {
    const show = previous?.(oid);
    return <> · Previous HEAD <code className="kd-selectable">{oid}</code>
      {show && <Button size="sm" onClick={() => {
        show();
        setOpen(false);
        toggle.current?.focus({ preventScroll: true });
      }}>Show previous HEAD</Button>}</>;
  }
  return (
    <footer className="kdg-activity" onKeyDown={event => {
      if (event.key !== "Escape" || !expanded || event.defaultPrevented) return;
      event.stopPropagation();
      setOpen(false);
      toggle.current?.focus();
    }}>
      {expanded && (
        <ol id={id} className="kdg-receipts" aria-label="Recent Git operations" tabIndex={0}>
          {recent.map(entry => (
            <li key={entry.id} data-result={entry.outcome}>
              <time dateTime={new Date(entry.at).toISOString()} title={new Date(entry.at).toLocaleString()}>{time.format(entry.at)}</time>
              <span>{describe(entry)}{entry.action === "operation" && entry.previousHead && previousHead(entry.previousHead)}
                {entry.action === "operation" && entry.submodule &&
                  <> · {entry.submodule.path === undefined ? "Submodule path unavailable"
                    : <bdi dir="ltr" className="kd-selectable">{gitName(entry.submodule.path)}</bdi>}
                    {" · Target "}<code className="kd-selectable">{entry.submodule.oid}</code></>}
                {entry.action === "operation" && entry.outcome === "unknown" && entry.stashOid &&
                  (entry.command === "dropStash" || entry.command === "popStash") &&
                  /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/i.test(entry.stashOid) &&
                  <> Keep any existing lock. To preserve the saved commit, use a new branch name.
                    {" "}<code className="kd-selectable">git branch rescue-stash {entry.stashOid}</code></>}</span>
            </li>
          ))}
        </ol>
      )}
      <div className="kdg-activity-bar">
        <Button size="sm" variant="ghost" label="Activity" ref={toggle} disabled={!last}
          expanded={expanded} controls={expanded ? id : undefined} onClick={() => setOpen(!expanded)}>
          Activity {recent.length || null} {expanded ? <ChevronDownIcon /> : <ChevronUpIcon />}
        </Button>
        <span role="status" title={text} data-result={index ? undefined : last.outcome}>{text}</span>
        {index?.kind === "preparing" && <Button size="sm" onClick={cancel}>Cancel</Button>}
        {!index && showCommit && <Button size="sm" onClick={showCommit}>Show commit</Button>}
        {!index && (last.outcome === "partial" || last.outcome in reasons && !(last.outcome in indexRefusals)) && (
          <Button size="sm" disabled={loading} onClick={refresh}>Refresh</Button>
        )}
      </div>
    </footer>
  );
}
