import { useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { sourceFile, useHighlights } from "@keepdeck/code-kit";
import { CodeLine } from "./CodeLine";
import { diffIndex, diffKey, diffRows, type DiffMode, type DiffRow, type LineChange } from "./diffRows";
import { rowFor, type SourceSelection } from "./sourceSelection";
import { LINE_HEIGHT, useCodeLayout } from "./useCodeLayout";
import { useCodeSelection } from "./useCodeSelection";
import { useRowWindow } from "./useRowWindow";

export type { DiffMode, LineChange };

interface DiffViewProps {
  before: string;
  after: string;
  changes: readonly LineChange[];
  lang: string | null;
  wrap: boolean;
  mode: DiffMode;
  scrollRef: RefObject<HTMLElement | null>;
}

type Side = SourceSelection["side"];
const empty: DiffRow[] = [];

/** One vertical window. In split mode the two cells are laid out in a
 * single grid row so the taller side determines both positions. */
export function DiffView({ before, after, changes, mode, scrollRef, wrap, lang }: DiffViewProps) {
  const sources = useMemo(() => ({ before: sourceFile(before), after: sourceFile(after) }), [before, after]);
  const colors = useHighlights([before, after], lang);
  const { selection, findBar, onMouseDown, side } = useCodeSelection({
    after: sources.after, before: sources.before, scrollRef, reveal,
    initialSide: after ? "after" : "before",
    firstLine: (side) => lines[rows.rowAt(scrollRef.current?.scrollTop ?? 0)?.index ?? 0]?.[side] ?? 0,
  });
  // File follows the inspected revision, including deleted lines.
  const showOriginal = mode === "file" && side === "before";
  const [opened, setOpened] = useState<ReadonlySet<number>>(new Set());
  const model = useMemo(() => {
    if (showOriginal) {
      return diffRows(sources.before, sources.after, changes, "inline", opened)
        ?.filter((row) => row.before !== undefined) ?? null;
    }
    return diffRows(sources.before, sources.after, changes, mode, opened);
  }, [sources, changes, mode, opened, showOriginal]);
  const lines = model ?? empty;
  const rows = useRowWindow({ rows: lines, keyOf: diffKey, estimate: LINE_HEIGHT, scrollRef });
  useCodeLayout(rows, scrollRef, wrap, mode);
  const waiting = useRef<{ side: Side; line: number } | null>(null);
  const previous = useRef(mode);
  const expand = (start: number) => setOpened((last) => new Set(last).add(start));
  function reveal(side: Side, line: number) {
    const index = diffIndex(lines, side, line);
    const target = lines[index];
    if (!target) return;
    if (target.kind === "hidden") {
      waiting.current = { side, line };
      expand(target.after);
    } else rows.reveal(index);
  }
  useLayoutEffect(() => {
    const changed = previous.current !== mode;
    previous.current = mode;
    const pending = waiting.current;
    waiting.current = null;
    if (pending) reveal(pending.side, pending.line);
    else if (changed && selection) reveal(selection.side, rowFor(selection.source, selection.focus));
  });

  if (!model) return <p role="alert">Changes do not match these files.</p>;
  const split = mode === "split";
  const gutter = split || mode === "file" ? 64 : 116;
  const width = Math.max(sources.before.columns, sources.after.columns);
  function cell(row: DiffRow, side: Side) {
    const index = row[side];
    const change = mode !== "file" && row.kind === "change";
    if (index === undefined) return <div className="kd-diff__gap" aria-hidden />;
    return (
      <div className={change ? "kd-diff__cell kd-diff__" + side : "kd-diff__cell"}>
        <span className="kd-code__number kd-inert" aria-hidden>
          {split || mode === "file" ? index + 1 : (
            <>
              <span>{row.before === undefined ? "" : row.before + 1}</span>
              <span>{row.after === undefined ? "" : row.after + 1}</span>
            </>
          )}
          {change ? (side === "before" ? "−" : "+") : " "}
        </span>
        <CodeLine source={sources[side]} colors={colors?.[side === "before" ? 0 : 1] ?? null}
          index={index} side={side} selection={selection} />
      </div>
    );
  }
  return (
    <div data-revision={mode === "file" ? side : undefined} className={`kd-code kd-diff kd-diff--${mode}${wrap ? " kd-code--wrap" : ""}`}
      style={{
        height: rows.totalSize, lineHeight: LINE_HEIGHT + "px",
        minWidth: wrap ? undefined : `calc(${width * (split ? 2 : 1)}ch + ${(gutter + 16) * (split ? 2 : 1)}px)`,
      }} onMouseDown={onMouseDown}>
      {findBar}
      {rows.items.map(({ index, key, start }) => {
        const row = lines[index];
        return (
          <div className="kd-code__row" key={key} data-index={index} ref={rows.measure} style={{ top: start }}>
            {row.kind === "hidden" ? (
              <button type="button" className="kd-diff__expand" onClick={() => expand(row.after)}>
                Show {row.count} unchanged {row.count === 1 ? "line" : "lines"}
              </button>
            ) : split ? (
              <>{cell(row, "before")}{cell(row, "after")}</>
            ) : cell(row, row.kind === "context" ? side : row.after === undefined ? "before" : "after")}
          </div>
        );
      })}
    </div>
  );
}
