import { memo, useLayoutEffect, useMemo, useRef, type RefObject } from "react";
import { sourceFile, TokenLine, useHighlight, type HighlightedDocument, type SourceFile } from "@keepdeck/code-kit";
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
  const lastWrap = useRef(wrap);
  useLayoutEffect(() => {
    if (lastWrap.current === wrap) return;
    lastWrap.current = wrap;
    const panel = scrollRef.current;
    if (!panel) return;
    const first = rows.rowAt(panel.scrollTop);
    rows.measureDrawn();
    if (first) rows.reveal(first.index, "start");
    if (wrap) panel.scrollLeft = 0;
  }, [rows, scrollRef, wrap]);

  return (
    <div
      className={wrap ? "kd-code kd-code--wrap" : "kd-code"}
      style={{
        height: rows.totalSize,
        lineHeight: LINE_HEIGHT + "px",
        minWidth: wrap ? undefined : `calc(${source.columns}ch + 80px)`,
      }}
    >
      {rows.items.map(({ index, key, start }) => (
        <div key={key} className="kd-code__row" data-index={index} ref={rows.measure} style={{ top: start }}>
          <span className="kd-code__number kd-inert" aria-hidden>{index + 1}</span>
          <CodeLine source={source} colors={colors} index={index} />
        </div>
      ))}
    </div>
  );
}

const CodeLine = memo(function CodeLine({ source, colors, index }: {
  source: SourceFile;
  colors: HighlightedDocument | null;
  index: number;
}) {
  return (
    <span className="kd-code__text">
      {colors ? <TokenLine tokens={colors.line(index)} /> : source.line(index) || " "}
    </span>
  );
});
