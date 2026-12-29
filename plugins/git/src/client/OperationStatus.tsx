import type { GitOperation } from "@keepdeck/plugin-api";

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

export function OperationStatus({ operation, conflicts }: { operation: GitOperation; conflicts: number }) {
  if (operation.kind === "none") return null;
  return (
    <div role="status" className="kdg-operation kd-selectable">
      {description(operation)}
      <span>{conflicts ? conflicts + " unresolved" : "No unresolved files"}</span>
    </div>
  );
}
