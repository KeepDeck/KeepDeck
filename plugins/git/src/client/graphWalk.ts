import type { GitGraphPage, GitGraphRow } from "@keepdeck/plugin-api";
import { createLanes, laneX, type LaneRow } from "./lanes";
import type { Rows } from "./rows";

export const commitHeight = 34;

// The host also caps a reply at 128 rows and 512 KiB. Bound both the
// number of replies and the payload, including variable-length parent lists.
const maxPageUnits = 512 * 1024;
const maxPages = 16;
const maxUnits = 2 * 1024 * 1024;
const maxColumns = 4096;
const margin = 48;

interface Chunk {
  start: number;
  rows: GitGraphRow[];
  lines?: Map<GitGraphRow, LaneRow>;
  units: number;
}

export interface GraphRows extends Rows<GitGraphRow> {
  /** Resident half-open interval. length remains the full scroll extent. */
  first: number;
  end: number;
  width: number;
  line(row: GitGraphRow): LaneRow | undefined;
  locate(oid: string): number | undefined;
}

// A published snapshot owns only these pages. An unfinished replay cannot
// change either its rows or the scrollbar under the reader.
function snapshot(chunks: Chunk[], length: number, end: number, width: number): GraphRows {
  return {
    first: chunks[0]?.start ?? 0, end, length, width,
    at(index) {
      for (let i = chunks.length - 1; i >= 0; i--) {
        const chunk = chunks[i];
        if (index >= chunk.start) return chunk.rows[index - chunk.start];
      }
    },
    line(row) {
      for (const chunk of chunks) {
        const line = chunk.lines?.get(row);
        if (line) return line;
      }
    },
    locate(oid) {
      for (const chunk of chunks) {
        const index = chunk.rows.findIndex(row => row.oid === oid);
        if (index >= 0) return chunk.start + index;
      }
    },
  };
}

export const noCommits = snapshot([], 0, 0, 0);

// Retain the scroll extent, never a row snapshot or a consumed cursor.
export interface GraphPosition {
  top: number;
  length: number;
}

export function createGraphWalk(draw: boolean | "firstParent", position?: GraphPosition) {
  let chunks: Chunk[] = [];
  let lanes = draw ? createLanes(draw === "firstParent") : undefined;
  let width = 0;
  let units = 0;
  let end = 0;
  let length = position?.length ?? 0;
  let goal = 0;
  let until = 0;
  let next: string | undefined;
  let publishedSolo: Chunk[] | undefined;
  // Rewinding can reopen a cursor even after the total was confirmed.
  let complete = false;
  if (position) seek(Math.floor(position.top / commitHeight), true);

  // Continuations are single-use and forward-only. Replaying the same
  // graph version from its pinned tips reconstructs the exact lane frontier.
  function rewind() {
    chunks = [];
    lanes = draw ? createLanes(draw === "firstParent") : undefined;
    units = end = 0;
    next = undefined;
  }

  function seek(index: number, reading: boolean) {
    if (!length) return false;
    goal = Math.max(0, Math.min(index, length - 1));
    until = Math.min(length, goal + 128);
    if (reading) return false; // retarget the one in-flight request
    const first = chunks[0]?.start ?? 0;
    if (first && goal < first + margin) rewind();
    else if (end === length || goal + 2 * margin < end) return false;
    return true;
  }

  function append(page: GitGraphPage): GraphRows | "limit" | "stale" | null {
    const { rows } = page;
    const lines = lanes && new Map<GitGraphRow, LaneRow>();
    let size = 0;
    for (const row of rows) {
      size += row.oid.length + row.subject.length + row.author.length;
      for (const parent of row.parents) size += parent.length;
      if (lanes && lines) {
        const line = lanes.append(row);
        if (line.width > laneX(maxColumns)) {
          rewind();
          return "limit";
        }
        lines.set(row, line);
        width = Math.max(width, line.width);
      }
    }
    if (size > maxUnits) {
      rewind();
      return "limit";
    }
    if (rows.length) chunks.push({ start: end, rows, lines, units: size });
    end += rows.length;
    units += size;
    while (chunks.length > maxPages || units > maxUnits) {
      const oldest = chunks.shift();
      if (oldest) units -= oldest.units;
    }
    next = page.next ?? undefined;
    // A replay must make progress toward the previously observed extent.
    if (end < length && (!next || !rows.length)) return "stale";
    if (end >= length) {
      length = end;
      complete = !next;
    }
    if (goal < (chunks[0]?.start ?? 0)) {
      rewind();
      return null;
    }
    // Stop prefetching early for exceptionally wide commits. Never
    // evict the requested row in pursuit of a full lookahead.
    if (next && end < until && rows.length) {
      const near = chunks.filter(chunk => chunk.start + chunk.rows.length > goal);
      if (near.length < maxPages && near.reduce((n, chunk) => n + chunk.units, 0) < maxUnits / 2) return null;
    }
    const published = chunks.slice();
    if (draw === "firstParent") publishedSolo = published;
    return snapshot(published, length, end, width);
  }

  function advance() {
    if (!next) return false;
    goal = length;
    until = length + 1;
    return true;
  }

  return {
    seek, append,
    next: () => next,
    more: () => !complete && !!next,
    advance,
    soloCheckpoint() {
      if (!publishedSolo?.length) return;
      const last = publishedSolo[publishedSolo.length - 1];
      const row = last.rows[last.rows.length - 1];
      // Discard any work after the painted window. Its last row is enough
      // to reconstruct the frontier of a single first-parent lane.
      chunks = publishedSolo.slice();
      end = length = last.start + last.rows.length;
      units = chunks.reduce((total, chunk) => total + chunk.units, 0);
      lanes = createLanes(true);
      lanes.append(row);
      next = undefined;
      return row.oid;
    },
    confirmSolo(nextPage: string | null) {
      next = nextPage ?? undefined;
      complete = !next;
    },
    advanceAtTop() {
      return chunks[0]?.start === 0 && chunks.length < maxPages && units <= maxUnits - maxPageUnits && advance();
    },
  };
}
