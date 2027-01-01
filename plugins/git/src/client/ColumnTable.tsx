import { createContext, useLayoutEffect, useRef, useState, useSyncExternalStore, type CSSProperties, type ReactNode } from "react";
import { columnLabels, columnPair, graphLayout } from "./graphColumns";
import type { GraphModel } from "./graphModel";
import { useResizeDrag } from "./useResizeDrag";
import "./graph.css";

type Pair = NonNullable<ReturnType<typeof columnPair>>;
export const GraphColumnWidth = createContext(0);

export function ColumnTable({ graph, laneWidth, children }: { graph: GraphModel; laneWidth: number; children: ReactNode }) {
  const widths = useSyncExternalStore(graph.subscribeWidths, graph.getWidths);
  const header = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const node = header.current;
    if (!node) return;
    setWidth(node.clientWidth);
    const observer = new ResizeObserver(([entry]) => setWidth(Math.floor(entry.contentRect.width)));
    observer.observe(node);
    return () => observer.disconnect();
  }, []);
  const { drag, bind } = useResizeDrag("x", width, widths, save, () => graph.saveWidths({}));
  const layout = graphLayout(width, widths, laneWidth);
  const sizes = drag ? drag.pair.resize(drag.delta) : layout.sizes;
  const template = layout.keys.map(key => key === "message" ? "minmax(0, 1fr)" : sizes[key] + "px").join(" ");

  const style: CSSProperties & { "--kdg-columns": string; "--kdg-graph-width": string } = {
    "--kdg-columns": template, "--kdg-graph-width": sizes.graph + "px",
  };

  function save(pair: Pair, dx: number) {
    const next = pair.preferences(dx);
    if (next) graph.saveWidths(next);
  }

  return (
    <div className="kdg-table" data-columns={layout.keys.join(" ")} style={style}>
      <div className="kdg-columns" ref={header}>
        {layout.keys.map((key, index) => {
          const label = columnLabels[key];
          const pair = columnPair(layout, index);
          return <div key={key} className="kdg-column">
            <span>{label}</span>
            {pair && <div role="separator" aria-orientation="vertical" tabIndex={0}
              aria-label={label + " column width"} aria-valuemin={pair.min} aria-valuemax={pair.max}
              aria-valuenow={sizes[key]} aria-valuetext={sizes[key] + " pixels"}
              className="kdg-column-handle" data-dragging={drag?.pair.left === key || undefined}
              title="Drag or press ← / → to resize. Double-click to reset columns."
              {...bind(() => pair, event => {
                if (event.altKey || event.metaKey || event.ctrlKey) return;
                if (event.key !== "ArrowLeft" && event.key !== "ArrowRight" && event.key !== "Home") return;
                event.preventDefault();
                event.stopPropagation();
                if (event.key === "Home") graph.saveWidths({});
                else save(pair, (event.key === "ArrowLeft" ? -1 : 1) * (event.shiftKey ? 32 : 8));
              })}
            />}
          </div>;
        })}
      </div>
      <GraphColumnWidth.Provider value={sizes.graph}>{children}</GraphColumnWidth.Provider>
    </div>
  );
}
