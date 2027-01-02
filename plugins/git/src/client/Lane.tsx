import { incomingColumns, laneStroke, laneX, mergeNode, nodeRadius, type LaneRow } from "./lanes";

const colors = ["var(--kd-info)", "var(--kd-ok)", "var(--kd-epic)", "var(--kd-warn)", "var(--kd-err)"];

export function Lane({ row, width }: { row: LaneRow; width: number }) {
  const x = laneX(row.column);
  // Batch disjoint segments of one color into a single path. A wide graph
  // still needs only a handful of elements per visible commit.
  const paths = colors.map(() => "");
  for (const column of incomingColumns(row)) {
    const end = column === row.column ? 17 : 34;
    paths[column % colors.length] += `M${laneX(column)} 0V${end}`;
  }
  for (const column of row.parents) {
    const to = laneX(column);
    paths[column % colors.length] += to === x
      ? `M${x} 17V34`
      : `M${x} 17C${x} 26 ${to} 25 ${to} 34`;
  }
  const color = colors[row.column % colors.length];
  const merge = mergeNode(row);
  return (
    <svg
      className="kdg-lane"
      aria-hidden="true"
      width={width}
      viewBox={`0 0 ${width} 34`}
      height={34}
      style={{ display: "block", flex: "none" }}
      fill="none"
      strokeWidth={laneStroke}
    >
      {paths.map((d, i) => d && <path key={colors[i]} stroke={colors[i]} d={d} />)}
      <circle cx={x} cy={17} r={nodeRadius(row)}
        fill={merge ? "var(--kd-tile)" : color}
        stroke={merge ? color : "var(--kd-tile)"} />
    </svg>
  );
}
