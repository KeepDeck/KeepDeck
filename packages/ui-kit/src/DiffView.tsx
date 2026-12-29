import { useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { sourceFile, useHighlights, type SourceFile } from "@keepdeck/code-kit";
import { CodeLine } from "./CodeLine";
import { diffIndex, diffKey, diffRows, type DiffMode, type DiffRow, type LineChange } from "./diffRows";
import { rowFor, type SourceSelection } from "./sourceSelection";
import { LINE_HEIGHT, revealCodeLine, useCodeLayout } from "./useCodeLayout";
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
type Sources = Record<Side, SourceFile>;

/** One vertical window. In split mode the two cells are laid out in a
 * single grid row so the taller side determines both positions. */
export function DiffView(props: DiffViewProps) {
  const { before, after } = props;
  const sources = useMemo(() => ({ before: sourceFile(before), after: sourceFile(after) }), [before, after]);
  const [current, setCurrent] = useState({ sources, revision: 0 });
  if (sources !== current.sources) setCurrent({ sources, revision: current.revision + 1 });
  return <Revision key={current.revision} {...props} sources={sources} />;
}

function Revision({ sources, changes, mode, scrollRef, wrap, lang }: DiffViewProps & { sources: Sources }) {
  const [side, setSide] = useState<Side>(sources.after.text ? "after" : "before");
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
  if (!model) return <p role="alert">Changes do not match these files.</p>;
  return <WindowedDiff {...{ lines: model, sources, mode, scrollRef, wrap, lang, side, setSide }}
    expand={(start) => setOpened((last) => new Set(last).add(start))} />;
}

function WindowedDiff({ lines, sources, mode, scrollRef, wrap, lang, side, setSide, expand }:
  Pick<DiffViewProps, "mode" | "scrollRef" | "wrap" | "lang"> & {
    lines: DiffRow[];
    sources: Sources;
    side: Side;
    setSide: (side: Side) => void;
    expand: (start: number) => void;
  }) {
  const colors = useHighlights([sources.before.text, sources.after.text], lang);
  const rows = useRowWindow({ rows: lines, keyOf: diffKey, estimate: LINE_HEIGHT, scrollRef });
  const adjusting = useRef<{ lines: DiffRow[]; index: number; top: number; width: number; height: number } | null>(null);
  // Check for a reader's scroll before useCodeLayout compensates for newly
  // measured rows above the viewport. That compensation can also move it.
  useLayoutEffect(() => {
    const target = adjusting.current;
    const panel = scrollRef.current;
    if (target && (!wrap || target.lines !== lines || !panel || target.top !== panel.scrollTop ||
      target.width !== panel.clientWidth || target.height !== panel.clientHeight)) adjusting.current = null;
  });
  useCodeLayout(rows, scrollRef, wrap, mode);
  const waiting = useRef<{ side: Side; line: number } | null>(null);
  const previous = useRef<{ mode: DiffMode; edit?: DiffRow } | null>(null);
  function reveal(side: Side, line: number) {
    const index = diffIndex(lines, side, line);
    const target = lines[index];
    if (!target) return;
    if (target.kind === "hidden") {
      waiting.current = { side, line };
      expand(target.after);
    } else revealCodeLine(rows, scrollRef.current, index);
  }
  const { selection, findBar, onMouseDown } = useCodeSelection({
    after: sources.after, before: sources.before, scrollRef, reveal, active: side, onSide: setSide,
    firstLine: (active) => {
      const first = rows.rowAt(scrollRef.current?.scrollTop ?? 0)?.index ?? 0;
      for (let i = first; i <= rows.lastIndex; i++) {
        const row = lines[i];
        if (!row || row.kind === "hidden") continue;
        const side = row[active] !== undefined ? active : active === "before" ? "after" : "before";
        const line = row[side];
        if (line !== undefined) return { side, line };
      }
      return null;
    },
  });
  useLayoutEffect(() => {
    const panel = scrollRef.current;
    // A parent ref can attach before the virtualizer mounts its first
    // window. Measure that window before aiming at a distant edit: a tall
    // line here can put the edit beyond even the destination's overscan.
    if (!panel || (lines.length && rows.lastIndex < 0)) return;
    const last = previous.current;
    const pending = waiting.current;
    waiting.current = null;
    if (pending || selection || findBar) adjusting.current = null;
    if (pending) reveal(pending.side, pending.line);
    else if (last?.mode !== mode) {
      if (selection) reveal(selection.side, rowFor(selection.source, selection.focus));
      else if (mode !== "file") {
        const edit = last?.edit;
        let index = -1;
        if (edit?.before !== undefined) index = diffIndex(lines, "before", edit.before);
        else if (edit?.after !== undefined) index = diffIndex(lines, "after", edit.after);
        else if (mode !== "hunks" && (!last || last.mode === "hunks")) index = lines.findIndex(row => row.kind === "change");
        if (index >= 0) {
          revealCodeLine(rows, panel, index);
          if (wrap && !findBar && !rows.items.some(item => item.index === index)) {
            adjusting.current = { lines, index, top: panel.scrollTop, width: panel.clientWidth, height: panel.clientHeight };
          }
        }
      }
    } else if (adjusting.current && rows.items.some(item => item.index === adjusting.current?.index)) {
      // One correction when the target window mounts. A long wrapped line
      // above the edit can push it outside the estimated viewport.
      revealCodeLine(rows, panel, adjusting.current.index);
      adjusting.current = null;
    }

    // Only the visible slice counts. Overscan may include an earlier hunk.
    const top = panel.scrollTop;
    const bottom = top + panel.clientHeight;
    const visible = mode !== "file" && rows.items.find(({ index, start, end }) =>
      start < bottom && end > top && lines[index].kind === "change");
    previous.current = { mode, edit: visible ? lines[visible.index] : undefined };
  });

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
