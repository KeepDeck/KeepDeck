import { useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type Ref, type RefObject } from "react";
import { sourceFile, useHighlights, type HighlightedDocument, type SourceFile } from "@keepdeck/code-kit";
import { CodeLine } from "./CodeLine";
import { diffIndex, diffKey, diffRows, type DiffLine, type DiffMode, type DiffRow, type LineChange } from "./diffRows";
import { rowFor, type SourceSelection } from "./sourceSelection";
import { LINE_HEIGHT, revealCodeLine, useCodeLayout } from "./useCodeLayout";
import { useCodeSelection } from "./useCodeSelection";
import { useRowWindow } from "./useRowWindow";

export type { DiffMode, DiffRow, LineChange };
export { diffHunks, diffIndex, diffKey, diffRows } from "./diffRows";
export type StepChange = (direction: 1 | -1) => void;

export interface ChangeGutter {
  width: number;
  /** Zero-based source line on a changed side, independent of wrapping. */
  render(side: Side, line: number): ReactNode;
}

interface DiffViewProps {
  before: string;
  after: string;
  changes: readonly LineChange[];
  lang: string | null;
  wrap: boolean;
  mode: DiffMode;
  /** The revision a mounting File view opens on, instead of the newer one. */
  initialSide?: Side;
  /** The revision displayed in File, or null when File leaves the screen. */
  onFileSide?(side: Side | null): void;
  scrollRef: RefObject<HTMLElement | null>;
  stepRef?: Ref<StepChange>;
  changeGutter?: ChangeGutter;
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

function Revision({ sources, changes, mode, initialSide, onFileSide, scrollRef, stepRef, wrap, lang, changeGutter }: DiffViewProps & { sources: Sources }) {
  const [side, setSide] = useState<Side>(() => initialSide ?? (sources.after.text ? "after" : "before"));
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
  const fileSide = mode === "file" && model ? side : null;
  useLayoutEffect(() => {
    if (!onFileSide || !fileSide) return;
    onFileSide(fileSide);
    return () => onFileSide(null);
  }, [fileSide, onFileSide]);
  if (!model) return <p role="alert">Changes do not match these files.</p>;
  return <WindowedDiff {...{ lines: model, sources, mode, scrollRef, stepRef, changes, wrap, lang, side, setSide, changeGutter }}
    expand={(start) => setOpened((last) => new Set(last).add(start))} />;
}

// Anchor each edit to its first changed line in the rendered model. A
// replacement spans both sides in Inline and just one range in Split.
function editRanges(lines: DiffRow[], changes: readonly LineChange[]) {
  const ranges: { start: number; end: number }[] = [];
  lines.forEach((row, index) => {
    if (row.kind !== "change") return;
    const next = changes[ranges.length];
    if (next && (next.removed ? row.before === next.before : row.after === next.after)) {
      ranges.push({ start: index, end: index });
    } else {
      ranges[ranges.length - 1].end = index;
    }
  });
  return ranges;
}

function WindowedDiff({ lines, sources, mode, scrollRef, stepRef, changes, wrap, lang, side, setSide, expand, changeGutter }:
  Pick<DiffViewProps, "mode" | "scrollRef" | "stepRef" | "changes" | "wrap" | "lang" | "changeGutter"> & {
    lines: DiffRow[];
    sources: Sources;
    side: Side;
    setSide: (side: Side) => void;
    expand: (start: number) => void;
  }) {
  const colors = useHighlights([sources.before.text, sources.after.text], lang);
  const rows = useRowWindow({ rows: lines, keyOf: diffKey, estimate: LINE_HEIGHT, scrollRef });
  const ranges = useMemo(() => stepRef && mode !== "file" ? editRanges(lines, changes) : [], [lines, changes, stepRef, mode]);
  const [chosen, setChosen] = useState(-1);
  const active = ranges[chosen];
  const adjusting = useRef<{
    lines: DiffRow[]; index: number; top: number; width: number; height: number;
    selection: SourceSelection | null; finding: boolean;
  } | null>(null);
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
  function showEdit(panel: HTMLElement, index: number) {
    adjusting.current = null;
    revealCodeLine(rows, panel, index);
    if (wrap && !rows.items.some(item => item.index === index)) {
      adjusting.current = {
        lines, index, top: panel.scrollTop, width: panel.clientWidth, height: panel.clientHeight,
        selection, finding: !!findBar,
      };
    }
  }
  useImperativeHandle(stepRef, () => (direction: 1 | -1) => {
    const panel = scrollRef.current;
    if (!panel || !ranges.length || panel.closest("[inert]")) return;
    const top = rows.rowAt(panel.scrollTop)?.index ?? 0;
    const bottom = rows.rowAt(panel.scrollTop + panel.clientHeight - 1)?.index ?? top;
    // Keep an explicit stop when multiple edits fit together. After a
    // manual scroll, resume at the visible edit or step out of the gap.
    let lo = 0;
    let hi = ranges.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (ranges[mid].end < top) lo = mid + 1;
      else hi = mid;
    }
    const current = active && active.start <= bottom && active.end >= top ? chosen : lo;
    const next = direction === 1 && ranges[current]?.start <= bottom ? current + 1
      : direction === 1 ? current : current - 1;
    const target = (next + ranges.length) % ranges.length;
    setChosen(target);
    showEdit(panel, ranges[target].start);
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
    // A selection that predates the step stays intact. A new selection
    // or search takes over the viewport before the destination is measured.
    const target = adjusting.current;
    if (pending || (target && (target.selection !== selection || target.finding !== !!findBar))) adjusting.current = null;
    if (pending) reveal(pending.side, pending.line);
    else if (last?.mode !== mode) {
      if (selection) reveal(selection.side, rowFor(selection.source, selection.focus));
      else if (mode !== "file") {
        const edit = last?.edit;
        let index = -1;
        if (edit?.before !== undefined) index = diffIndex(lines, "before", edit.before);
        else if (edit?.after !== undefined) index = diffIndex(lines, "after", edit.after);
        else if (mode !== "hunks" && (!last || last.mode === "hunks")) index = lines.findIndex(row => row.kind === "change");
        if (index >= 0) showEdit(panel, index);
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
    const edit = active && rows.shownOf(active.start) > 0 ? lines[active.start] : visible ? lines[visible.index] : undefined;
    previous.current = { mode, edit };
  });

  const split = mode === "split";
  const extra = mode === "file" ? 0 : changeGutter?.width ?? 0;
  const gutter = (split || mode === "file" ? 64 : 116) + extra;
  const width = Math.max(sources.before.columns, sources.after.columns);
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
          <div className="kd-code__row" key={key} data-index={index} ref={rows.measure} style={{ top: start }}
            data-current-change={active && index >= active.start && index <= active.end ? "true" : undefined}>
            {row.kind === "hidden" ? (
              <button type="button" className="kd-diff__expand" onClick={() => expand(row.after)}>
                Show {row.count} unchanged {row.count === 1 ? "line" : "lines"}
              </button>
            ) : (
              <DiffLineCells row={row} mode={mode} sources={sources} colors={colors ?? undefined} selection={selection} side={side} changeGutter={changeGutter} />
            )}
          </div>
        );
      })}
    </div>
  );
}

/** Code and gutter cells of one logical row. The caller owns the scroll
 * window and may render full-width discussion rows between code rows. */
export function DiffLineCells({ row, mode, sources, colors, side, changeGutter, selection = null }: {
  row: DiffLine;
  mode: DiffMode;
  sources: Sources;
  colors?: readonly HighlightedDocument[];
  side: Side;
  changeGutter?: ChangeGutter;
  selection?: SourceSelection | null;
}) {
  const split = mode === "split";
  const extra = mode === "file" ? 0 : changeGutter?.width ?? 0;
  const gutter = (split || mode === "file" ? 64 : 116) + extra;
  function cell(side: Side) {
    const index = row[side];
    const change = mode !== "file" && row.kind === "change";
    if (index === undefined) return <div className="kd-diff__gap" aria-hidden />;
    return (
      <div className={change ? "kd-diff__cell kd-diff__" + side : "kd-diff__cell"}>
        <span className="kd-code__number kd-inert" aria-hidden={change && changeGutter ? undefined : true}
          style={extra ? { width: gutter, paddingLeft: extra } : undefined}>
          {change && changeGutter?.render(side, index)}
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
  return split ? <>{cell("before")}{cell("after")}</>
    : cell(row.kind === "context" ? side : row.after === undefined ? "before" : "after");
}
