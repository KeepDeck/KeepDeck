import { useLayoutEffect, useRef, useState, type MouseEvent, type RefObject } from "react";
import type { SourceFile } from "@keepdeck/code-kit";
import { findText, moveCaret, rowFor, selectedText, selectWord, type SourceSelection } from "./sourceSelection";
import { noAutoCorrect } from "./inputProps";

type Side = SourceSelection["side"];
interface Options {
  scrollRef: RefObject<HTMLElement | null>;
  after: SourceFile;
  before?: SourceFile;
  reveal: (side: Side, line: number) => void;
  firstLine: (side: Side) => number;
}

function position(cell: HTMLElement, x: number, y: number, source: SourceFile) {
  const index = Number(cell.dataset.line);
  const start = source.starts[index];
  const rect = cell.getBoundingClientRect();
  if (x <= rect.left) return start;
  if (x >= rect.right) return source.end(index);
  const range = document.caretRangeFromPoint?.(x, y);
  const caret = range ? null : document.caretPositionFromPoint?.(x, y);
  const node = range?.startContainer ?? caret?.offsetNode;
  if (!node || !cell.contains(node)) return source.end(index);
  const prefix = document.createRange();
  prefix.selectNodeContents(cell);
  prefix.setEnd(node, range?.startOffset ?? caret?.offset ?? 0);
  return Math.min(source.end(index), start + prefix.toString().length);
}

/** Keep coordinates in one immutable side of the file, never in the
 * recycled DOM. Only a pointer hit needs a browser caret measurement. */
export function useCodeSelection({ scrollRef, after, before, reveal, firstLine }: Options) {
  const [range, setRange] = useState<SourceSelection | null>(null);
  const [query, setQuery] = useState<string | null>(null);
  const findInput = useRef<HTMLInputElement>(null);
  const drag = useRef<(() => void) | null>(null);
  const selection = range && range.source === (range.side === "before" ? before : after) ? range : null;
  const side = selection?.side ?? "after";
  const source = selection?.source ?? after;

  function find(value: string, backwards = false, initial = false) {
    setQuery(value);
    const from = !selection || initial ? 0 : backwards ? selection.anchor : selection.focus;
    const found = findText(source, value, from, backwards);
    setRange(found ? { source, side, ...found } : null);
    if (found) reveal(side, rowFor(source, found.anchor));
  }

  function closeFind() {
    setQuery(null);
    scrollRef.current?.focus({ preventScroll: true });
  }

  useLayoutEffect(() => {
    if (query !== null) findInput.current?.focus({ preventScroll: true });
  }, [query]);

  useLayoutEffect(() => () => drag.current?.(), [before, after]);

  useLayoutEffect(() => {
    const panel = scrollRef.current;
    if (!panel) return;
    function copy(event: ClipboardEvent) {
      if (event.target !== panel || !event.clipboardData || !selection || selection.anchor === selection.focus) return;
      event.clipboardData.setData("text/plain", selectedText(selection));
      event.preventDefault();
    }
    function keyDown(event: KeyboardEvent) {
      if (!panel || event.target !== panel || event.isComposing) return;
      const command = event.metaKey || event.ctrlKey;
      const key = event.key.toLowerCase();
      if (command && key === "f") {
        event.preventDefault();
        event.stopPropagation();
        setQuery(query ?? "");
        findInput.current?.select();
      } else if (command && key === "a") {
        event.preventDefault();
        setRange({ source, side, anchor: 0, focus: source.text.length });
      } else if (event.key === "Escape" && query !== null) {
        event.stopPropagation();
        closeFind();
      } else if (event.shiftKey || selection) {
        const at = selection?.focus ?? source.starts[firstLine(side)];
        const page = Math.max(1, Math.floor(panel.clientHeight / 20) - 1);
        const focus = moveCaret(source, at, event.key, page, command);
        if (focus === null) return;
        event.preventDefault();
        const anchor = event.shiftKey ? selection?.anchor ?? at : focus;
        setRange({ source, side, anchor, focus });
        reveal(side, rowFor(source, focus));
      }
    }
    panel.addEventListener("copy", copy);
    panel.addEventListener("keydown", keyDown);
    return () => {
      panel.removeEventListener("copy", copy);
      panel.removeEventListener("keydown", keyDown);
    };
  });

  function onMouseDown(event: MouseEvent<HTMLElement>) {
    if (event.button !== 0 || !(event.target instanceof Element)) return;
    const panel = scrollRef.current;
    const cell = event.target.closest<HTMLElement>("[data-line][data-side]");
    if (!panel || !cell) return;
    const side = cell.dataset.side === "before" ? "before" : "after";
    const source = side === "before" ? before : after;
    if (!source) return;
    event.preventDefault();
    panel.focus({ preventScroll: true });
    document.getSelection()?.removeAllRanges();
    drag.current?.();
    const at = position(cell, event.clientX, event.clientY, source);
    if (event.detail >= 3) {
      const row = rowFor(source, at);
      setRange({ source, side, anchor: source.starts[row], focus: source.starts[row + 1] ?? source.text.length });
      return;
    }
    if (event.detail === 2) {
      setRange({ source, side, ...selectWord(source, at) });
      return;
    }
    const anchor = event.shiftKey && selection?.side === side ? selection.anchor : at;
    setRange({ source, side, anchor, focus: at });
    let frame = 0;
    const extend = (event: globalThis.MouseEvent) => {
      cancelAnimationFrame(frame);
      const rect = panel.getBoundingClientRect();
      const y = Math.max(rect.top + 1, Math.min(rect.bottom - 1, event.clientY));
      const x = Math.max(rect.left + 1, Math.min(rect.right - 1, event.clientX));
      const target = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-line][data-side]");
      if (target && panel.contains(target) && target.dataset.side === side) {
        const focus = position(target, x, y, source);
        setRange({ source, side, anchor, focus });
      }
      if (event.clientY !== y || event.clientX !== x) {
        panel.scrollTop += Math.max(-60, Math.min(60, event.clientY - y));
        panel.scrollLeft += Math.max(-60, Math.min(60, event.clientX - x));
        frame = requestAnimationFrame(() => extend(event));
      }
    };
    const stop = () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("mousemove", extend);
      window.removeEventListener("mouseup", stop);
      window.removeEventListener("blur", stop);
      drag.current = null;
    };
    drag.current = stop;
    window.addEventListener("mousemove", extend);
    window.addEventListener("mouseup", stop);
    window.addEventListener("blur", stop);
  }

  const findBar = query !== null && (
    <div className="kd-code__find">
      <div>
        <input ref={findInput} aria-label="Find in file" placeholder="Find in file" {...noAutoCorrect}
          value={query} onChange={(event) => find(event.target.value, false, true)}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === "Enter") find(query, event.shiftKey);
            else if (event.key === "Escape") closeFind();
            else return;
            event.stopPropagation();
            event.preventDefault();
          }} />
        {query && !selection && <span role="status">No match</span>}
        <button type="button" aria-label="Previous match" onClick={() => find(query, true)}>↑</button>
        <button type="button" aria-label="Next match" onClick={() => find(query)}>↓</button>
        <button type="button" aria-label="Close find" onClick={closeFind}>×</button>
      </div>
    </div>
  );
  return { selection, onMouseDown, findBar };
}
