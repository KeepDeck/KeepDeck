import type { GitOperations, GitRecoveryKind, GitResult, GitScope, GitSnapshot } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { reasons } from "./GitActivity";

export function pointLabeler(points: { id: string }[]) {
  const counts = new Map<string, number>();
  for (const { id } of points) {
    const prefix = id.slice(0, 8);
    counts.set(prefix, (counts.get(prefix) ?? 0) + 1);
  }
  return (id: string) => {
    const prefix = id.slice(0, 8);
    return counts.get(prefix) === 1 ? prefix : id;
  };
}

// The native dialog can return focus before resolving. A locked checkout
// would otherwise be rediscovered and lose the selection during export.
export function useRecoveryExport(git: Pick<GitOperations, "exportRecovery">, scope: GitScope | undefined) {
  const pending = useRef<symbol | undefined>(undefined);
  const [exporting, setExporting] = useState(false);
  useLayoutEffect(() => {
    pending.current = undefined;
    setExporting(false);
  }, [scope]);
  async function save(snapshot: GitSnapshot, kind: GitRecoveryKind, id: string, click: MouseEvent) {
    if (pending.current || snapshot.scope !== scope?.scope) return;
    const token = Symbol();
    pending.current = token;
    setExporting(true);
    let result: GitResult<string | null>;
    try {
      result = await git.exportRecovery(snapshot.scope, snapshot.version, kind, id, click);
    } catch {
      result = { ok: false, error: "unavailable" };
    }
    if (pending.current !== token) return;
    pending.current = undefined;
    setExporting(false);
    return result;
  }
  return { pending, exporting, save, scope };
}

export type ExportControl = Pick<ReturnType<typeof useRecoveryExport>, "exporting" | "save" | "scope">;

export function RecoveryExport({ control, snapshot, kind, id, disabled }: {
  control: ExportControl;
  snapshot: GitSnapshot;
  kind: GitRecoveryKind;
  id: string;
  disabled: boolean;
}) {
  // Receipts belong to this point in this checkout, not to the whole Git panel.
  const [result, receive] = useState<GitResult<string | null>>();
  useLayoutEffect(() => receive(undefined), [control.scope, snapshot.version, kind, id]);
  return <>
    <small>Choose a folder outside Git repositories. KeepDeck saves copies in a new private folder.
      The working tree and index stay untouched.</small>
    <button type="button" className="kd-btn kd-btn--sm kd-btn--secondary" disabled={disabled || control.exporting}
      data-git-recovery={kind + "/" + id} onClick={event => void control.save(snapshot, kind, id, event.nativeEvent).then(receive)}>
      Export copies…
    </button>
    {control.exporting ? <p className="kdg-note" role="status">Exporting copies…</p>
      : result && <div className="kdg-note kd-selectable" role={result.ok ? "status" : "alert"}>
        {!result.ok ? reasons[result.error] : result.value === null ? "Export cancelled."
          : <>Saved in <code>{result.value}</code>. See manifest.tsv for the original paths.</>}{" "}
        <Button size="sm" onClick={() => receive(undefined)}>Dismiss</Button>
      </div>}
  </>;
}
