import { useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { sourceFile, useHighlight } from "@keepdeck/code-kit";
import { CodeLine } from "./CodeLine";
import { useCodeSelection } from "./useCodeSelection";
import { useRowWindow } from "./useRowWindow";

interface CodeViewProps {
  text: string;
  lang: string | null;
  wrap: boolean;
  /** The containing panel is the only scroll box. */
  scrollRef: RefObject<HTMLElement | null>;
}

const offsetKey = (offset: number) => String(offset);
const LINE_HEIGHT = 20;

/** Use source offsets as stable identities within one immutable file.
 * Changing the layout never restarts the highlighter. */
export function CodeView({ text, lang, wrap, scrollRef }: CodeViewProps) {
  const source = useMemo(() => sourceFile(text), [text]);
  const colors = useHighlight(text, lang);
  const rows = useRowWindow({
    rows: source.starts,
    keyOf: offsetKey,
    estimate: LINE_HEIGHT,
    scrollRef,
  });
  // A parent DOM ref attaches after its children's layout effects. Give
  // the window one more commit before paint to subscribe in that case.
  const [attached, setAttached] = useState(false);
  const lastWrap = useRef(wrap);
  const latest = useRef(rows);
  useLayoutEffect(() => {
    latest.current = rows;
  }, [rows]);
  // Install before the rows mount. A width change can shorten the line
  // spanning the viewport so much that scrollTop would pass its end.
  useLayoutEffect(() => {
    const panel = scrollRef.current;
    if (!panel) {
      setAttached(true);
      return;
    }
    let width = panel.clientWidth;
    const observer = new ResizeObserver(() => {
      if (width === panel.clientWidth) return;
      width = panel.clientWidth;
      if (lastWrap.current) latest.current.measureDrawn("reset");
    });
    observer.observe(panel);
    return () => observer.disconnect();
  }, [scrollRef, attached]);
  const first = rows.items[0]?.index;
  const last = rows.lastIndex;
  useLayoutEffect(() => {
    const panel = scrollRef.current;
    if (!panel) return;
    if (lastWrap.current !== wrap) {
      lastWrap.current = wrap;
      latest.current.measureDrawn("reset");
      if (wrap) panel.scrollLeft = 0;
    } else if (wrap) {
      // During a fling the virtualizer normally defers new rows to the
      // ResizeObserver. A tall line would cover its neighbours for one
      // frame. Resolve the visible slice before paint on a range change.
      latest.current.measureDrawn();
    }
  }, [first, last, scrollRef, wrap]);

  const { findBar, selection, onMouseDown } = useCodeSelection({
    after: source,
    scrollRef,
    firstLine: () => rows.rowAt(scrollRef.current?.scrollTop ?? 0)?.index ?? 0,
    reveal: (_, line) => rows.reveal(line),
  });
  return (
    <div
      onMouseDown={onMouseDown}
      className={wrap ? "kd-code kd-code--wrap" : "kd-code"}
      style={{
        height: rows.totalSize,
        lineHeight: LINE_HEIGHT + "px",
        minWidth: wrap ? undefined : `calc(${source.columns}ch + 80px)`,
      }}
    >
      {findBar}
      {rows.items.map(({ index, key, start }) => (
        <div key={key} className="kd-code__row" data-index={index} ref={rows.measure} style={{ top: start }}>
          <span className="kd-code__number kd-inert" aria-hidden>{index + 1}</span>
          <CodeLine side="after" selection={selection} source={source} colors={colors} index={index} />
        </div>
      ))}
    </div>
  );
}
