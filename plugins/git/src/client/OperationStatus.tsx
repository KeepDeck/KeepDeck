import { Choices, type ActionControls } from "./ConflictActions";
import { operationOptions } from "./resolutionOptions";
import type { GitOperation, GitSnapshot } from "@keepdeck/plugin-api";

function commit(oid: string | null) {
  return oid ? <code title={oid}>{oid.slice(0, 10)}</code> : "unknown";
}

function description(operation: Exclude<GitOperation, { kind: "none" }>) {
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

export function OperationStatus({ snapshot, conflicts, controls, drafts }: {
  snapshot: GitSnapshot; conflicts: number; controls: ActionControls; drafts: boolean;
}) {
  const operation = snapshot.repository?.operation;
  if (!operation || operation.kind === "none") return null;
  const options = operationOptions(snapshot, conflicts);
  return (
    <div role="status" className="kdg-operation kd-selectable">
      {description(operation)}
      {(operation.kind === "merge" || operation.kind === "rebase") && (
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
