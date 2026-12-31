import { useMemo, useRef, useState, type RefObject } from "react";
import { CheckIcon, noAutoCorrect } from "@keepdeck/ui-kit";
import { FloatingPanel } from "@keepdeck/ui-kit/FloatingListbox";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { listStep } from "@keepdeck/ui-kit/listCursor";
import { useAwayClose } from "@keepdeck/ui-kit/useAwayClose";
import "./tagRange.css";

interface Option {
  key: string;
  label: string;
  selected: boolean;
}

const choiceKey = (choice: Option) => choice.key;

export function HistoryPicker<T extends Option>({ id, anchor, choices, close, pick, detail, name, prompt, placeholder, empty }: {
  id: string;
  anchor: RefObject<HTMLButtonElement | null>;
  choices: readonly T[];
  close(): void;
  pick(option: T): void;
  detail(option: T): string | undefined;
  name: string;
  prompt: string;
  placeholder: string;
  empty: string;
}) {
  const panel = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState<string>();
  const matches = useMemo(() => {
    const text = query.trim().toLowerCase();
    return text ? choices.filter(choice => (choice.label + " " + (detail(choice) ?? "")).toLowerCase().includes(text)) : choices;
  }, [choices, query, detail]);
  const at = Math.max(0, matches.findIndex(choice => cursor === undefined ? !query && choice.selected : choice.key === cursor));
  const active = matches[at];
  const list = id + "-options";
  useAwayClose(true, close, anchor, panel);

  function finish(choice?: T) {
    anchor.current?.focus({ preventScroll: true });
    close();
    if (choice && !choice.selected) pick(choice);
  }

  return <FloatingPanel id={id} anchorRef={anchor} panelRef={panel} className="kdg-tag-picker" aria-label={name}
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
    <input {...noAutoCorrect} ref={input} role="combobox" aria-label={prompt} placeholder={placeholder}
      aria-autocomplete="list" aria-expanded="true" aria-controls={list}
      aria-activedescendant={active ? list + "-" + at : undefined} value={query}
      onChange={event => {
        setQuery(event.currentTarget.value);
        setCursor(undefined);
      }} />
    <VirtualList id={list} className="kdg-tag-options" role="listbox" ariaLabel={name}
      items={matches} itemKey={choiceKey} estimate={28} revealKey={active?.key}
      render={(choice, index) => <button type="button" role="option" tabIndex={-1} title={choice.label}
        id={list + "-" + index} aria-selected={choice.selected} aria-setsize={matches.length} aria-posinset={index + 1}
        data-active={index === at || undefined} onMouseDown={event => event.preventDefault()} onClick={() => finish(choice)}>
        <bdi dir="ltr">{choice.label}</bdi>
        {detail(choice) && <code>{detail(choice)}</code>}
        {choice.selected && <CheckIcon />}
      </button>} />
    {!matches.length && <span role="status">{empty}</span>}
  </FloatingPanel>;
}
