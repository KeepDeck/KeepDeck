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
}

export function ChangeRow({ group, label, index, code, path, tabIndex }: ChangeRowProps) {
  const status = statuses[code] ?? code;
  return (
    <div
      className="kdg-change"
      data-group={group}
      data-change-index={index}
      role="group"
      aria-label={[label, status, path].filter(Boolean).join(", ")}
      tabIndex={tabIndex}
    >
      <span className="kdg-status" data-code={code} title={status} aria-hidden="true">{code}</span>
      <bdi className="kdg-path" dir="ltr" title={path}>{path}</bdi>
    </div>
  );
}
