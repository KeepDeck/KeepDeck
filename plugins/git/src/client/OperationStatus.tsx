import { Button } from "@keepdeck/ui-kit";
import type { PlanTarget } from "./objectMenu";
import { Choices, type ActionControls } from "./ConflictActions";
import { operationOptions } from "./resolutionOptions";
import type { GitOperation, GitSnapshot } from "@keepdeck/plugin-api";

function commit(oid: string | null) {
  return oid ? <code title={oid}>{oid.slice(0, 10)}</code> : "unknown";
}

function description(operation: Exclude<GitOperation, { kind: "none" | "rewrite" }>) {
  switch (operation.kind) {
    case "rebase":
      return <>
        <strong>Rebase · {operation.step} of {operation.total}</strong>
        <span>New base {commit(operation.onto)}</span>
        <span>Replaying {commit(operation.head)}</span>
      </>;
    case "merge":
      return <strong>Merge · {commit(operation.heads[0])}{operation.heads.length > 1 && " +" + (operation.heads.length - 1)}</strong>;
    case "am": return <strong>Apply patches · {operation.step} of {operation.total}</strong>;
    case "cherryPick": return <strong>Cherry-pick · {commit(operation.head)}</strong>;
    case "revert": return <strong>Revert · {commit(operation.head)}</strong>;
    case "incomplete": return <strong>Git operation data is incomplete</strong>;
    case "ambiguous": return <strong>Multiple Git operations detected</strong>;
  }
}

export function OperationStatus({ snapshot, conflicts, controls, drafts, review }: {
  review?(target: PlanTarget): void;
  snapshot: GitSnapshot; conflicts: number; controls: ActionControls; drafts: boolean;
}) {
  const operation = snapshot.repository?.operation;
  if (!operation || operation.kind === "none") return null;
  if (operation.kind === "rewrite") {
    const stop = operation.status;
    if (stop.kind === "unknown") return <div className="kdg-operation" role="alert">
      Interactive rebase state could not be verified. Inspect HEAD, the index and your original branch.
      After manual recovery, return to a clean branch and refresh.
    </div>;
    if (stop.kind === "recoverable") {
      const head = snapshot.head;
      return <div className="kdg-operation" role="alert">
        <strong>Interactive rebase interrupted</strong>
        <span>Check the branch and its history before clearing the interruption. The rebase outcome is unknown.</span>
        {head.kind === "branch" && <Button size="sm" disabled={controls.busy || drafts || !review}
          onClick={() => review?.({ kind: "rebase", oid: head.oid, reference: null,
            rewrite: { kind: "acknowledge", id: stop.id } })}>Review recovery</Button>}
      </div>;
    }
    const open = (abort: boolean) => review?.({ kind: "rebase", oid: stop.target, reference: null,
      rewrite: { kind: "resume", id: stop.id, abort, message: null } });
    return <div role="status" className="kdg-operation kd-selectable">
      <strong>Interactive rebase · {stop.group} of {stop.total}</strong>
      <span>{stop.blocked ? "Blocked" : stop.conflict ? "Conflict" : "Edit"} · {commit(stop.oid)} on <bdi>{stop.branch}</bdi></span>
      {stop.blocked ? <span>Git could not apply this change. Review abort to restore your original branch.</span>
        : <>
          <span>{conflicts ? conflicts + " unresolved" : "Stage your changes before continuing."}</span>
          <Button size="sm" disabled={controls.busy || drafts || !review || !stop.canContinue}
            onClick={() => open(false)}>Review continuation</Button>
        </>}
      <Button size="sm" disabled={controls.busy || drafts || !review || !stop.canAbort}
        onClick={() => open(true)}>Review abort</Button>
      {!stop.canAbort && <span>Abort is unavailable because the paused files or index could not be verified.</span>}
    </div>;
  }
  const options = operationOptions(snapshot, conflicts);
  return (
    <div role="status" className="kdg-operation kd-selectable">
      {description(operation)}
      {operation.kind === "cherryPick" && options.length > 0 && (
        <strong role="alert">Continue removes commit message lines starting with #, including the subject.
          To keep those lines, finish in a terminal with message cleanup disabled.</strong>
      )}
      {(operation.kind === "merge" || operation.kind === "rebase" || operation.kind === "cherryPick" || operation.kind === "revert") && (
        <span>{snapshot.repository?.stopMatch === "start" ? "Matches the conflict recorded when KeepDeck started the operation."
          : snapshot.repository?.stopMatch === "step" ? "Matches the last step recorded by KeepDeck."
          : "No matching stop recorded in KeepDeck."}</span>
      )}
      <span>{conflicts ? conflicts + " unresolved" : "No unresolved files"}</span>
      {(!options.length || (!conflicts && !snapshot.repository?.resolved.length)) &&
        <span>Finish this operation in a terminal.</span>}
      <Choices options={options} controls={controls}
        blocked={drafts ? "Save or discard your drafts first." : undefined} />
    </div>
  );
}
