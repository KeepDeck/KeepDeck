import { useMemo, type RefObject } from "react";
import { sourceFile, useHighlight } from "@keepdeck/code-kit";
import { LINE_HEIGHT, revealCodeLine, useCodeLayout } from "./useCodeLayout";
import { CodeLine } from "./CodeLine";
import { useCodeSelection } from "./useCodeSelection";
import { useRowWindow } from "./useRowWindow";

interface CodeViewProps {
  text: string;
  lang: string | null;
  wrap: boolean;
  /** The containing panel is the only scroll box. */
  scrollRef: RefObject<HTMLElement | null>;
  /** Buttons outside the scroll area that share its find and copy commands. */
  controlsRef?: RefObject<HTMLElement | null>;
}

const offsetKey = (offset: number) => String(offset);

/** Use source offsets as stable identities within one immutable file.
 * Changing the layout never restarts the highlighter. */
export function CodeView({ text, lang, wrap, scrollRef, controlsRef }: CodeViewProps) {
  const source = useMemo(() => sourceFile(text), [text]);
  const colors = useHighlight(text, lang);
  const rows = useRowWindow({
    rows: source.starts,
    keyOf: offsetKey,
    estimate: LINE_HEIGHT,
    scrollRef,
  });
  useCodeLayout(rows, scrollRef, wrap, "file");

  const { findBar, selection, onMouseDown } = useCodeSelection({
    after: source,
    controlsRef,
    scrollRef,
    firstLine: (side) => ({ side, line: rows.rowAt(scrollRef.current?.scrollTop ?? 0)?.index ?? 0 }),
    reveal: (_, line) => revealCodeLine(rows, scrollRef.current, line),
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
