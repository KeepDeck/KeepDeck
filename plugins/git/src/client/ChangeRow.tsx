const statuses: Record<string, string> = {
  M: "Modified", T: "Type changed", A: "Added", D: "Deleted", R: "Renamed", C: "Copied", "?": "Untracked",
  DD: "Both deleted", AU: "Added by us", UD: "Deleted by them", UA: "Added by them",
  DU: "Deleted by us", AA: "Both added", UU: "Both modified",
};

interface ChangeRowProps {
  group?: string;
  label?: string;
  index: number;
  code: string;
  path: string;
  tabIndex?: number;
  current?: boolean;
  onOpen(): void;
}

export function ChangeRow({ group, label, index, code, path, tabIndex, current, onOpen }: ChangeRowProps) {
  const status = statuses[code] ?? code;
  return (
    <button type="button"
      className="kdg-change"
      data-group={group}
      data-change-index={index}
      aria-current={current || undefined}
      onClick={event => {
        event.currentTarget.focus({ preventScroll: true });
        onOpen();
      }}
      aria-label={[label, status, path].filter(Boolean).join(", ")}
      tabIndex={tabIndex ?? -1}
    >
      <span className="kdg-status" data-code={code} title={status} aria-hidden="true">{code}</span>
      <bdi className="kdg-path" dir="ltr" title={path}>{path}</bdi>
    </button>
  );
}
