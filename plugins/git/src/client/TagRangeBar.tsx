import { useId, useMemo, useRef, useState, type RefObject } from "react";
import type { GitTagFrom, GitTagRange, GitTagRef } from "@keepdeck/plugin-api";
import { BackIcon, Button, CheckIcon, ChevronDownIcon, noAutoCorrect } from "@keepdeck/ui-kit";
import { FloatingPanel } from "@keepdeck/ui-kit/FloatingListbox";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { listStep } from "@keepdeck/ui-kit/listCursor";
import { useAwayClose } from "@keepdeck/ui-kit/useAwayClose";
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

const choiceKey = (choice: TagChoice) => choice.key;

function StartPicker({ id, anchor, tags, to, from, onFrom, close }: Pick<Props, "tags" | "to" | "from" | "onFrom"> & {
  id: string;
  anchor: RefObject<HTMLButtonElement | null>;
  close(): void;
}) {
  const panel = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState<string>();
  const choices = useMemo(() => tagChoices(tags, to, from), [tags, to, from]);
  const matches = useMemo(() => {
    const text = query.trim().toLowerCase();
    return text ? choices.filter(choice => choice.label.toLowerCase().includes(text)) : choices;
  }, [choices, query]);
  const at = Math.max(0, matches.findIndex(choice => cursor === undefined ? !query && choice.selected : choice.key === cursor));
  const active = matches[at];
  const list = id + "-tags";
  useAwayClose(true, close, anchor, panel);

  function finish(choice?: TagChoice) {
    anchor.current?.focus({ preventScroll: true });
    close();
    if (choice && !choice.selected) onFrom(choice.value);
  }

  return <FloatingPanel id={id} anchorRef={anchor} panelRef={panel} className="kdg-tag-picker" aria-label="Starting point"
    onShown={() => input.current?.focus({ preventScroll: true })} onAnchorHidden={close}
    onKeyDown={event => {
      if (event.nativeEvent.isComposing || event.altKey || event.metaKey || event.ctrlKey) return;
      event.stopPropagation();
      if (event.key === "Escape" || event.key === "Tab") {
        event.preventDefault();
        finish();
      } else if (event.key === "Enter") {
        event.preventDefault();
        if (active && !event.repeat) finish(active);
      } else {
        const next = listStep(event.key, at, matches.length);
        if (next === null) return;
        event.preventDefault();
        setCursor(matches[next].key);
      }
    }}>
    <input {...noAutoCorrect} ref={input} role="combobox" aria-label="Find a starting tag" placeholder="Find a tag"
      aria-autocomplete="list" aria-expanded="true" aria-controls={list}
      aria-activedescendant={active ? list + "-" + at : undefined} value={query}
      onChange={event => {
        setQuery(event.currentTarget.value);
        setCursor(undefined);
      }} />
    <VirtualList id={list} className="kdg-tag-options" role="listbox" ariaLabel="Starting tags"
      items={matches} itemKey={choiceKey} estimate={28} revealKey={active?.key}
      render={(choice, index) => <button type="button" role="option" tabIndex={-1} title={choice.label}
        id={list + "-" + index} aria-selected={choice.selected} aria-setsize={matches.length} aria-posinset={index + 1}
        data-active={index === at || undefined} onMouseDown={event => event.preventDefault()} onClick={() => finish(choice)}>
        <bdi dir="ltr">{choice.label}</bdi>
        {choice.value.kind === "tag" && <code>{choice.value.tag.oid.slice(0, 8)}</code>}
        {choice.selected && <CheckIcon />}
      </button>} />
    {!matches.length && <span role="status">No matching tags</span>}
  </FloatingPanel>;
}

export function TagRangeBar({ tags, to, from, range, loading, status, selected, onFrom, onBack, onTip, onSummary }: Props) {
  const anchor = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const id = useId();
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
    {open && <StartPicker id={id} anchor={anchor} tags={tags} to={to} from={from}
      onFrom={onFrom} close={() => setOpen(false)} />}
  </div>;
}
