import type { GitGraphRow, GitLaneFrontier } from "@keepdeck/plugin-api";

const inset = 10;
export const laneX = (column: number) => inset + column * 14;
export const laneStroke = 2;
export const mergeNode = (row: LaneRow) => row.merge || row.parents.length > 1;
export const nodeRadius = (row: LaneRow) => mergeNode(row) ? 5 : 4.5;
/** How far a commit's node paints from its lane, its stroke included. */
export const nodeReach = (row: LaneRow) => nodeRadius(row) + laneStroke / 2;

export interface LaneRow {
  readonly width: number;
  readonly column: number;
  /** Occupied columns at the top edge, packed into 32-bit words. */
  readonly incoming: readonly number[];
  /** Destinations at the bottom edge in Git parent order. */
  readonly parents: readonly number[];
  readonly merge?: true;
}

/** Only mounted rows need to expand the incoming lines. */
export function* incomingColumns(row: LaneRow): Generator<number> {
  for (let i = 0; i < row.incoming.length; i++) {
    let bits = row.incoming[i];
    while (bits) {
      const lowest = bits & -bits;
      yield i * 32 + 31 - Math.clz32(lowest);
      bits ^= lowest;
    }
  }
}

/** Consume one topological stream across pages. Each parent owns a column
 * until its commit arrives, even if several children converge on it. */
export function createLanes(firstParent = false, frontier?: GitLaneFrontier) {
  const waiting = new Map(frontier?.waiting);
  const holes = new Set(frontier?.holes);
  let columns = frontier?.columns ?? 0;
  let occupied: number[] = [];
  if (frontier) {
    occupied.length = frontier.occupied.length;
    frontier.occupied.forEach((word, i) => { if (word !== null) occupied[i] = word | 0; });
  }

  function reserve(): number {
    for (const column of holes) {
      holes.delete(column);
      return column;
    }
    return columns++;
  }

  function append({ oid, parents }: GitGraphRow): LaneRow {
    const incoming = occupied;
    const current = waiting.get(oid);
    const column = current ?? reserve();
    waiting.delete(oid);

    // Copy only on a change of occupancy. Long runs of single-parent
    // commits share one immutable top edge regardless of the graph width.
    function toggle(slot: number) {
      if (occupied === incoming) occupied = incoming.slice();
      const word = slot >>> 5;
      occupied[word] = (occupied[word] ?? 0) ^ (1 << (slot & 31));
    }

    const destinations: number[] = [];
    let continued = false;
    const visible = firstParent ? parents.slice(0, 1) : parents.length > 1 ? new Set(parents) : parents;
    for (const parent of visible) {
      let target = waiting.get(parent);
      if (target === undefined) {
        target = continued ? reserve() : column;
        if (target !== current) toggle(target);
        waiting.set(parent, target);
        continued = true;
      }
      destinations.push(target);
    }

    // Include a line that ends here in this row's width. Only the next
    // row may drop it. Never move a different live branch into its place.
    const width = laneX(columns - 1) + inset;
    if (!continued) {
      if (current !== undefined) toggle(column);
      holes.add(column);
      while (holes.delete(columns - 1)) columns--;
      if (current !== undefined) occupied.length = Math.ceil(columns / 32);
    }
    return { width, column, incoming, parents: destinations, ...(firstParent && parents.length > 1 && { merge: true }) };
  }

  return {
    append,
    checkpoint(): GitLaneFrontier {
      return {
        waiting: [...waiting],
        holes: [...holes],
        columns,
        occupied: Array.from(occupied, word => word === undefined ? null : word >>> 0),
      };
    },
  };
}
