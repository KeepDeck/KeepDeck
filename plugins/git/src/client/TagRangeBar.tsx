import { useId, useMemo, useRef, useState } from "react";
import type { GitTagFrom, GitTagRange, GitTagRef } from "@keepdeck/plugin-api";
import { BackIcon, Button, ChevronDownIcon } from "@keepdeck/ui-kit";
import { HistoryPicker } from "./HistoryPicker";
import type { Entry } from "./navigationModel";
import { startLabel, tagChoices, tagLabel, type TagChoice } from "./tagComparison";
import "./tagRange.css";

interface Props {
  tags: readonly Entry[];
  to: GitTagRef;
  from: GitTagFrom;
  range?: GitTagRange;
  status?: string;
  loading: boolean;
  selected: boolean;
  onFrom(value: GitTagFrom): void;
  onBack(): void;
  onTip?(): void;
  onSummary(): void;
}

function tagDetail({ value }: TagChoice) {
  return value.kind === "tag" ? value.tag.oid.slice(0, 8) : undefined;
}

export function TagRangeBar({ tags, to, from, range, loading, status, selected, onFrom, onBack, onTip, onSummary }: Props) {
  const anchor = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const id = useId();
  const choices = useMemo(() => open ? tagChoices(tags, to, from) : [], [open, tags, to, from]);
  const start = startLabel(to, from, range);
  const end = tagLabel(to);
  return <div className="kdg-tag-range" role="group" aria-label="Tag comparison" aria-busy={loading}>
    <Button size="sm" variant="ghost" title="Back to history" onClick={onBack}><BackIcon /></Button>
    <div className="kdg-tag-ends">
      <Button size="sm" ref={anchor} expanded={open} controls={open ? id : undefined}
        label={"From " + start} title={start} onClick={() => setOpen(!open)}>
        <bdi dir="ltr">{start}</bdi><ChevronDownIcon />
      </Button>
      <span aria-hidden="true">{loading ? "…" : "→"}</span>
      <bdi dir="ltr" title={end}>{end}</bdi>
    </div>
    <div className="kdg-tag-actions">
      <span role="status" title={status}>{status}</span>
      {selected && <Button size="sm" onClick={onSummary}>All changes</Button>}
      <Button size="sm" disabled={!onTip} onClick={() => onTip?.()}>View commit</Button>
    </div>
    {open && <HistoryPicker id={id} anchor={anchor} choices={choices} pick={option => onFrom(option.value)}
      name="Starting tags" prompt="Find a starting tag" placeholder="Find a tag" empty="No matching tags"
      detail={tagDetail} close={() => setOpen(false)} />}
  </div>;
}
