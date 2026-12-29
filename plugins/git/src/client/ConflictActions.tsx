import { useState } from "react";
import type { GitChange, GitConflictAction } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";
import { fileOptions, version, type Option } from "./resolutionOptions";
import { gitName } from "./names";

export interface ActionControls {
  busy: boolean;
  apply(action: GitConflictAction, click: MouseEvent): void;
}

export function Choices({ options, controls, blocked }: {
  options: Option[]; controls: ActionControls; blocked?: string;
}) {
  const [picked, setPicked] = useState<string>();
  if (!options.length) return null;
  if (blocked) return <span>{blocked}</span>;
  const selected = options.find(option => option.label === picked && !option.disabled);
  if (!selected) return (
    <div className="kdg-choices">
      {options.map(option => <Button key={option.label} size="sm" title={option.effect} label={option.label}
        disabled={controls.busy || option.disabled} onClick={() => setPicked(option.label)}>{option.label}</Button>)}
    </div>
  );
  const { action, effect, label } = selected;
  return (
    <div className="kdg-choices" onKeyDown={event => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setPicked(undefined);
      }
    }}>
      <span>{effect}</span>
      <button type="button" className="kd-btn kd-btn--sm kd-btn--primary" disabled={controls.busy}
        data-git-conflict={action.kind === "resolve" ? action.choice + "-" + action.index : action.kind}
        onClick={event => {
          controls.apply(action, event.nativeEvent);
          setPicked(undefined);
        }}>Confirm {label.toLowerCase()}</button>
      <Button size="sm" onClick={() => setPicked(undefined)}>Cancel</Button>
    </div>
  );
}

export function FileResolution({ change, index, controls, dirty, markers, rebase }: {
  change: GitChange; index: number; controls: ActionControls; dirty: boolean; markers: boolean; rebase: boolean;
}) {
  const { detail, path } = change;
  if (detail.kind !== "unmerged") return null;
  const options = fileOptions(index, detail, markers);
  const name = gitName(path);
  return (
    <div className="kdg-resolution" aria-label={"Resolve " + name} role="group">
      <bdi dir="ltr" title={name}>{name}</bdi>
      <span title={detail.base.oid}>Base · {version(detail.base)}</span>
      <span title={detail.ours.oid}>{rebase ? "Ours (rebased)" : "Ours"} · {version(detail.ours)}</span>
      <span title={detail.theirs.oid}>{rebase ? "Theirs (replayed)" : "Theirs"} · {version(detail.theirs)}</span>
      {!options.length && <span>Resolve this file in a terminal.</span>}
      <Choices controls={controls} options={options} blocked={dirty ? "Save or reset the draft first." : undefined} />
    </div>
  );
}
