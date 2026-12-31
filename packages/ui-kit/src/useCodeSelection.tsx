import { useLayoutEffect, useRef, useState, type MouseEvent, type RefObject } from "react";
import type { SourceFile } from "@keepdeck/code-kit";
import { clusterStart, findText, moveCaret, rowFor, selectedText, selectWord, type SourceSelection } from "./sourceSelection";
import { noAutoCorrect } from "./inputProps";
import { LINE_HEIGHT } from "./useCodeLayout";
import { codeCell, firstVisible, hitCaret, paintCaret, vertical, type Caret } from "./visualCaret";

// A held key can repeat indefinitely before a virtual row mounts. Keep
// the first few gestures and bound synchronous layout work on remount.
const MAX_QUEUED_MOVES = 4;

type Side = SourceSelection["side"];
type ViewSelection = SourceSelection & Caret & {
  extend?: boolean;
  queued?: { steps: number; extend: boolean }[];
};
interface Options {
  scrollRef: RefObject<HTMLElement | null>;
  controlsRef?: RefObject<HTMLElement | null>;
  after: SourceFile;
  before?: SourceFile;
  reveal: (side: Side, line: number) => void;
  firstLine: (side: Side) => { side: Side; line: number } | null;
  active?: Side;
  onSide?: (side: Side) => void;
}

function position(cell: HTMLElement, x: number, y: number, source: SourceFile): Caret {
  const index = Number(cell.dataset.line);
  const measured = hitCaret(cell, source, index, x, y);
  if (measured) return measured;
  const start = source.starts[index];
  const rect = cell.getBoundingClientRect();
  if (x <= rect.left) return { focus: start };
  if (x >= rect.right) return { focus: source.end(index) };
  const range = document.caretRangeFromPoint?.(x, y);
  const caret = range ? null : document.caretPositionFromPoint?.(x, y);
  const node = range?.startContainer ?? caret?.offsetNode;
  if (!node || !cell.contains(node)) return { focus: source.end(index) };
  const prefix = document.createRange();
  prefix.selectNodeContents(cell);
  prefix.setEnd(node, range?.startOffset ?? caret?.offset ?? 0);
  return { focus: start + clusterStart(source.line(index), prefix.toString().length) };
}

/** Keep offsets in one immutable side. Use the mounted text only for geometry. */
export function useCodeSelection({ scrollRef, controlsRef, after, before, reveal, firstLine, active = "after", onSide }: Options) {
  const [range, setRange] = useState<ViewSelection | null>(null);
  const revealCaret = useRef<ViewSelection | null>(null);
  // Where the panel stood once a move had scrolled toward its row.
  const soughtAt = useRef(0);
  const [missed, setMissed] = useState(false);
  const [query, setQuery] = useState<string | null>(null);
  const pendingMatch = useRef<SourceSelection | null>(null);
  const findInput = useRef<HTMLInputElement>(null);
  const drag = useRef<(() => void) | null>(null);
  const selection = range && range.source === (range.side === "before" ? before : after) ? range : null;
  const side = active === "before" && before ? "before" : "after";
  const source = side === "before" && before ? before : after;

  // Diff rows omit the empty line after a terminal newline. Preserve the
  // actual EOF selection but paint it at the end of the last rendered line.
  function lastLine(file: SourceFile) {
    const last = file.starts.length - 1;
    return before && last > 0 && file.starts[last] === file.text.length ? last - 1 : last;
  }

  function move(next: ViewSelection) {
    revealCaret.current = next;
    setRange(next);
    const line = Math.min(rowFor(next.source, next.focus), lastLine(next.source));
    const panel = scrollRef.current;
    if (panel && !codeCell(panel, next.side, line)) {
      reveal(next.side, line);
      soughtAt.current = panel.scrollTop;
    }
  }

  useLayoutEffect(() => {
    const panel = scrollRef.current;
    if (!panel || !selection || (query !== null && document.activeElement !== panel)) return;
    const { source, side, focus } = selection;
    const last = lastLine(source);
    const line = Math.min(rowFor(source, focus), last);
    const cell = codeCell(panel, side, line);
    if (!cell) return;
    if (selection.pending) {
      let next = vertical(panel, side, source, selection, 0, last);
      if (next) {
        // Resolve each unshifted move before using its result as an anchor.
        // Another virtual window may be needed partway through the queue.
        let extend = selection.extend;
        let anchor = extend ? selection.anchor : next.focus;
        const queued = selection.queued ?? [];
        let index = 0;
        while (!next.pending && index < queued.length) {
          const step = queued[index++];
          const moved = vertical(panel, side, source, next, step.steps, last);
          if (!moved) break;
          next = moved;
          extend = step.extend;
          if (!extend) anchor = next.focus;
        }
        move({ source, side, ...next, extend, anchor, queued: queued.slice(index) });
        return;
      }
    }
    paintCaret(panel, cell, source, line, selection, revealCaret.current === selection);
    revealCaret.current = null;
    const observer = new ResizeObserver(() => paintCaret(panel, cell, source, line, selection, false));
    observer.observe(cell);
    return () => {
      observer.disconnect();
      delete cell.dataset.caret;
      cell.style.removeProperty("--kd-caret-x");
      cell.style.removeProperty("--kd-caret-y");
    };
  });

  function find(value: string, backwards = false, initial = false) {
    setQuery(value);
    const from = !selection || initial ? 0 : backwards ? selection.anchor : selection.focus;
    const found = findText(source, value, from, backwards);
    setMissed(!found);
    pendingMatch.current = found ? { source, side, ...found } : null;
    setRange(pendingMatch.current);
    if (found) reveal(side, rowFor(source, found.anchor));
  }

  // The target may be many virtual windows away. Once mounted, the
  // actual glyph position also accounts for tabs and wrapped fragments.
  useLayoutEffect(() => {
    const panel = scrollRef.current;
    if (!panel || !selection || pendingMatch.current !== selection) return;
    const marks = panel.querySelectorAll(`[data-line][data-side="${side}"] mark`);
    if (!marks.length) return;
    pendingMatch.current = null;
    // A hit can cross token boundaries or span multiple visual lines.
    const rects = Array.from(marks, (mark) => {
      const parts = Array.from(mark.getClientRects());
      return parts.length ? parts : [mark.getBoundingClientRect()];
    }).flat();
    const rect = rects[0];
    const box = panel.getBoundingClientRect();
    const gutter = panel.querySelector(".kd-code__number")?.getBoundingClientRect().width || 64;
    const right = rects.reduce((x, part) => Math.max(x, part.right), rect.right);
    const bottom = rects.reduce((y, part) => Math.max(y, part.bottom), rect.bottom);
    if (rect.left < box.left + gutter || right > box.left + panel.clientWidth) {
      panel.scrollLeft += rect.left - box.left - gutter - 16;
    }
    const bar = findInput.current?.parentElement;
    if (bar) bar.style.transform = "";
    const header = bar?.getBoundingClientRect().height ?? 0;
    if (rect.top < box.top + header) {
      panel.scrollTop += rect.top - box.top - header;
      if (panel.scrollTop === 0 && bar) bar.style.transform = "translateY(" + (header + 20) + "px)";
    } else if (bottom > box.top + panel.clientHeight - 16) {
      panel.scrollTop += Math.min(rect.top - box.top - header, bottom - box.top - panel.clientHeight + 16);
    }
  });

  function closeFind() {
    setQuery(null);
    scrollRef.current?.focus({ preventScroll: true });
  }

  useLayoutEffect(() => {
    if (query !== null) findInput.current?.focus({ preventScroll: true });
  }, [query]);

  useLayoutEffect(() => {
    setRange(null);
    setQuery(null);
    setMissed(false);
    pendingMatch.current = null;
    revealCaret.current = null;
    return () => drag.current?.();
  }, [before, after]);

  useLayoutEffect(() => {
    const panel = scrollRef.current;
    if (!panel) return;
    const controls = controlsRef?.current;
    function owns(event: Event) {
      return event.target === panel || (event.currentTarget === controls && event.target instanceof HTMLButtonElement);
    }
    function copy(event: ClipboardEvent) {
      if (!owns(event) || !event.clipboardData || !selection || selection.anchor === selection.focus) return;
      event.clipboardData.setData("text/plain", selectedText(selection));
      event.preventDefault();
    }
    function keyDown(event: KeyboardEvent) {
      if (!panel || !owns(event) || event.isComposing) return;
      if (event.altKey || (event.metaKey && event.ctrlKey)) return;
      const command = event.metaKey || event.ctrlKey;
      const key = event.code || "Key" + event.key.toUpperCase();
      if (command && !event.shiftKey && key === "KeyF") {
        event.preventDefault();
        event.stopPropagation();
        setQuery(query ?? "");
        findInput.current?.select();
      } else if (command && !event.shiftKey && key === "KeyA") {
        event.preventDefault();
        setRange({ source, side, anchor: 0, focus: source.text.length });
      } else if (event.key === "Escape" && query !== null) {
        event.stopPropagation();
        closeFind();
      } else if (event.target === panel && (event.shiftKey || selection || event.key.startsWith("Arrow"))) {
        const start = selection ? null : firstLine(side);
        if (!selection && !start) return;
        const revision = start?.side ?? side;
        const file = revision === "before" && before ? before : after;
        const at = selection?.focus ?? firstVisible(panel, revision, file, start?.line ?? 0);
        const page = Math.max(1, Math.floor(panel.clientHeight / LINE_HEIGHT) - 1);
        const steps = event.key === "ArrowUp" ? -1 : event.key === "ArrowDown" ? 1
          : event.key === "PageUp" ? -page : event.key === "PageDown" ? page : 0;
        // A scroll of the reader's own can take the window away before the
        // row mounts. That move cannot finish, so nothing may wait for it.
        if (steps && !command && selection?.pending && panel.scrollTop === soughtAt.current) {
          event.preventDefault();
          const step = { steps, extend: event.shiftKey };
          setRange(current => {
            if (!current?.pending) return current;
            const queued = current.queued ?? [];
            if (queued.length >= MAX_QUEUED_MOVES) return current;
            return { ...current, queued: [...queued, step] };
          });
          return;
        }
        const next = steps && !command
          ? vertical(panel, revision, file, { focus: at, goal: selection?.goal, trailing: selection?.trailing },
            steps, lastLine(file)) : null;
        let focus = next?.focus ?? moveCaret(file, at, event.key, page, command);
        if (!event.shiftKey && !command && selection && selection.anchor !== selection.focus) {
          if (event.key === "ArrowLeft") focus = Math.min(selection.anchor, selection.focus);
          if (event.key === "ArrowRight") focus = Math.max(selection.anchor, selection.focus);
        }
        if (focus === null) return;
        event.preventDefault();
        const anchor = event.shiftKey ? selection?.anchor ?? at : focus;
        onSide?.(revision);
        move({ source: file, side: revision, ...next, anchor, focus, extend: event.shiftKey });
      }
    }
    panel.addEventListener("copy", copy);
    panel.addEventListener("keydown", keyDown);
    controls?.addEventListener("copy", copy);
    controls?.addEventListener("keydown", keyDown);
    return () => {
      panel.removeEventListener("copy", copy);
      panel.removeEventListener("keydown", keyDown);
      controls?.removeEventListener("copy", copy);
      controls?.removeEventListener("keydown", keyDown);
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
    if (side !== active && query !== null) {
      setQuery(null);
      setMissed(false);
    }
    onSide?.(side);
    const point = position(cell, event.clientX, event.clientY, source);
    const at = point.focus;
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
    setRange({ source, side, anchor, ...point });
    let frame = 0;
    const extend = (event: globalThis.MouseEvent) => {
      cancelAnimationFrame(frame);
      const rect = panel.getBoundingClientRect();
      const y = Math.max(rect.top + 1, Math.min(rect.bottom - 1, event.clientY));
      const x = Math.max(rect.left + 1, Math.min(rect.right - 1, event.clientX));
      const hit = document.elementFromPoint(x, y);
      const target = hit?.closest<HTMLElement>("[data-line][data-side]") ??
        hit?.closest(".kd-code__number")?.parentElement?.querySelector<HTMLElement>(`[data-line][data-side="${side}"]`);
      if (target && panel.contains(target) && target.dataset.side === side) {
        const point = hit?.closest(".kd-code__number")
          ? { focus: source.starts[Number(target.dataset.line)] }
          : position(target, x, y, source);
        setRange({ source, side, anchor, ...point });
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
      <div onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.stopPropagation();
        if (event.nativeEvent.isComposing) return;
        event.preventDefault();
        closeFind();
      }}>
        <input ref={findInput} aria-label="Find in file" placeholder="Find in file" {...noAutoCorrect}
          value={query} onChange={(event) => find(event.target.value, false, true)}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key !== "Enter") return;
            find(query, event.shiftKey);
            event.stopPropagation();
            event.preventDefault();
          }} />
        {query && missed && <span role="status">No match</span>}
        <button type="button" aria-label="Previous match" onClick={() => find(query, true)}>↑</button>
        <button type="button" aria-label="Next match" onClick={() => find(query)}>↓</button>
        <button type="button" aria-label="Close find" onClick={closeFind}>×</button>
      </div>
    </div>
  );
  return { selection, onMouseDown, findBar, side };
}
