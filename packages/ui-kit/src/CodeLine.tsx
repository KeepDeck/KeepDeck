import { memo } from "react";
import { TokenLine, type HighlightedDocument, type SourceFile } from "@keepdeck/code-kit";
import type { SourceSelection } from "./sourceSelection";

interface LineProps {
  source: SourceFile;
  colors: HighlightedDocument | null;
  index: number;
  side: SourceSelection["side"];
  selection: SourceSelection | null;
}

export function CodeLine({ source, index, colors, side, selection }: LineProps) {
  const offset = source.starts[index];
  const length = Math.max(1, source.end(index) - offset);
  const local = (position: number) => Math.min(length, Math.max(0, position - offset));
  const active = selection?.side === side && selection.source === source;
  const from = active ? local(Math.min(selection.anchor, selection.focus)) : 0;
  const to = active ? local(Math.max(selection.anchor, selection.focus)) : 0;
  return (
    <span className="kd-code__text" data-line={index} data-side={side}>
      <Contents source={source} index={index} colors={colors} from={from} to={to} />
    </span>
  );
}

const Contents = memo(function Contents({ source, index, colors, from, to }:
  Pick<LineProps, "source" | "index" | "colors"> & { from: number; to: number }) {
  const runs = colors?.line(index);
  if (runs?.length) return <TokenLine tokens={runs} from={from} to={to} />;
  const text = source.line(index) || " ";
  if (from === to) return text;
  return <>{text.slice(0, from)}<mark>{text.slice(from, to)}</mark>{text.slice(to)}</>;
});
