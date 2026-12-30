import { useImperativeHandle, useLayoutEffect, useMemo, useRef, type Ref, type RefObject } from "react";
import { langFor, sourceFile, TokenLine, useHighlight } from "@keepdeck/code-kit";
import { Button, ChevronDownIcon, ChevronUpIcon, CloseIcon, noAutoCorrect } from "@keepdeck/ui-kit";
import type { StepChange } from "@keepdeck/ui-kit/DiffView";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import type { FilePreview, MergeEditor } from "./filePreview";
import { choose, chosen, displayText, editResult, type MergeDraft, type Side } from "./mergeDraft";
import "./conflictEditor.css";

type Controls = NonNullable<ReturnType<FilePreview["mergeControls"]>>;
const maxBytes = 1_048_576;
const itemKey = (offset: number) => String(offset);

function Version({ label, side, draft, change, path, disabled }: {
  label: string; side: Side; draft: MergeDraft; change: Controls["change"]; path: string; disabled: boolean;
}) {
  const region = draft.regions[draft.current];
  const text = region[side];
  const source = useMemo(() => sourceFile(text), [text]);
  const colors = useHighlight(source.text, langFor(path));
  const length = source.starts.length - Number(source.starts[source.starts.length - 1] === source.text.length);
  const items = { length, at: (index: number) => source.starts[index] };
  return (
    <section className="kdg-side" data-side={side} aria-label={label}>
      <div className="kdg-merge-bar">
        <strong>{label}</strong>
        <Button size="sm" label={"Take " + label} pressed={chosen(region, side)} disabled={disabled}
          onClick={() => change(choose(draft, side))}>Take</Button>
      </div>
      {length ? <FixedList className="kdg-merge-lines" items={items} itemKey={itemKey} rowHeight={22}
        ariaLabel={label + " lines"} render={(_, index, tabIndex) => {
          const selected = chosen(region, side, index);
          const tokens = colors?.line(index);
          return (
            <button type="button" className="kdg-take-line" aria-pressed={selected} disabled={disabled}
              title={selected ? "Remove this line" : "Take this line"} tabIndex={tabIndex}
              aria-label={label + " line " + (index + 1) + " · " + source.line(index)}
              onClick={() => change(choose(draft, side, index))}>
              <span aria-hidden="true">{selected ? "✓" : "+"}</span>
              <code>{tokens ? <TokenLine tokens={tokens} /> : source.line(index) || " "}</code>
            </button>
          );
        }} /> : <p className="kdg-clean">Empty</p>}
    </section>
  );
}

interface Props {
  merge: MergeEditor;
  controls: Controls;
  path: string;
  rebase: boolean;
  canSave: boolean;
  applying: boolean;
  error?: string;
  closeRef: Ref<HTMLButtonElement>;
  stepRef: RefObject<StepChange | null>;
  onClose(): void;
}

export function ConflictEditor({ merge, controls, path, rebase, canSave, applying, error, closeRef, stepRef, onClose }: Props) {
  const { file, draft, status, stale } = merge;
  const { current, regions, text } = draft;
  const result = useRef<HTMLTextAreaElement>(null);
  const locked = applying || !!stale || status === "saving" || controls.full;
  const dirty = file.working !== text;
  const count = regions.length;
  const region = regions[current];
  function step(direction: 1 | -1) {
    if (!locked && regions[current + direction]) controls.change({ ...draft, current: current + direction });
  }
  useImperativeHandle(stepRef, () => step);
  useLayoutEffect(() => {
    const field = result.current;
    if (!field || !region || field.ownerDocument.activeElement === field) return;
    const before = displayText(text.slice(0, region.start));
    const first = before.split("\n").length - 1;
    field.setSelectionRange(before.length, before.length + displayText(text.slice(region.start, region.end)).length);
    field.scrollTop = Math.max(0, first - 2) * 20;
  }, [text, region]);
  const shared = { draft, path, disabled: locked, change: controls.change };
  const invalid = useMemo(() => text.includes("\0") ? "The result contains a NUL character."
    : text.length > maxBytes || new TextEncoder().encode(text).length > maxBytes ? "The result exceeds 1 MiB." : undefined, [text]);
  const problem = merge.detached ? "This file is no longer conflicted. Copy your draft before discarding it."
    : status === "unknown" ? "Save not confirmed. Check the file on disk before retrying."
    : stale ? "The file changed. Copy your draft or reload the file."
    : controls.full ? "Save or reset another draft before editing this file." : invalid ?? error;
  return (
    <div className="kdg-merge">
      <header className="kdg-merge-bar">
        <bdi dir="ltr" title={path}>{path}</bdi>
        {region && <>
          <Button size="sm" variant="ghost" title="Previous conflict (⌥↑)" label="Previous conflict"
            disabled={locked || current === 0} onClick={() => step(-1)}><ChevronUpIcon /></Button>
          <span>Conflict {current + 1} of {count}</span>
          <Button size="sm" variant="ghost" title="Next conflict (⌥↓)" label="Next conflict"
            disabled={locked || current + 1 === count} onClick={() => step(1)}><ChevronDownIcon /></Button>
        </>}
        <button type="button" data-git-resolution="" className="kd-btn kd-btn--sm kd-btn--primary"
          disabled={!canSave || locked || !dirty || !!invalid} onClick={event => void controls.save(event.nativeEvent)}>
          {status === "saving" ? "Saving…" : "Save"}
        </button>
        <Button size="sm" variant="ghost" title="Close diff" ref={closeRef} onClick={onClose}><CloseIcon /></Button>
      </header>
      {problem && <p className="kdg-note" role="status">{problem}</p>}
      {region && <div className="kdg-sources" key={current}>
        <Version {...shared} side="ours" label={rebase ? "Ours · rebased" : "Ours"} />
        <Version {...shared} side="base" label="Base" />
        <Version {...shared} side="theirs" label={rebase ? "Theirs · replayed" : "Theirs"} />
      </div>}
      <div className="kdg-merge-bar">
        <strong>Result{dirty ? " · Edited" : ""}</strong>
        <span>Save updates the working file only</span>
        {(dirty || stale) && <Button size="sm" disabled={status === "saving"} onClick={controls.reset}>
          {merge.detached ? "Discard draft" : stale ? "Reload file" : "Reset"}
        </Button>}
      </div>
      <textarea className="kdg-output" ref={result} readOnly={locked} aria-label="Merge result" wrap="off"
        {...noAutoCorrect} value={displayText(text)}
        onChange={event => controls.change(editResult(draft, event.currentTarget.value))} />
    </div>
  );
}
