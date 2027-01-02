import type { GitGraphPage, GitGraphRow, GitGraphWindowPage } from "@keepdeck/plugin-api";
import { createLanes, laneX, type LaneRow } from "./lanes";
import type { Rows } from "./rows";

export const commitHeight = 34;

// The host caps a reply at 128 rows and 512 KiB. Count the visible and
// forward windows separately, including strings, parent lists and lanes.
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

type WindowRead = { index: number };

function chunkEnd(chunk: Chunk) {
  return chunk.start + chunk.rows.length;
}

export function createGraphWalk(draw: boolean | "firstParent", position?: GraphPosition, archived = false) {
  let chunks: Chunk[] = [];
  let displayed: Chunk[] = [];
  let readingWindow: Chunk[] = [];
  let showingArchive = false;
  let lanes = draw ? createLanes(draw === "firstParent") : undefined;
  let width = 0;
  let units = 0;
  let end = 0;
  let length = position?.length ?? 0;
  let goal = 0;
  let visibleEnd = 0;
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
    readingWindow = [];
  }

  function seek(index: number, reading: boolean, viewportEnd = index + 1): boolean | GraphRows | WindowRead {
    if (!length) return false;
    goal = Math.max(0, Math.min(index, length - 1));
    visibleEnd = Math.min(length, Math.max(goal + 1, viewportEnd));
    until = Math.min(length, Math.max(visibleEnd, goal + 128));
    if (reading) return false; // retarget the one in-flight request
    const first = chunks[0]?.start ?? 0;
    if (archived) {
      if (goal < first) {
        const last = displayed[displayed.length - 1];
        if (showingArchive && last && displayed[0].start <= goal && goal < chunkEnd(last)) {
          if (visibleEnd <= chunkEnd(last)) return false;
          readingWindow = displayed.filter(chunk => chunkEnd(chunk) > goal);
          return extendArchive();
        }
        readingWindow = [];
        return { index: goal };
      }
      if (showingArchive && goal < end) return paintForward();
    } else if (first && goal < first + margin) {
      rewind();
      return true;
    }
    return end !== length && Math.max(visibleEnd, goal + 2 * margin) >= end;
  }

  function makeChunk(start: number, rows: GitGraphRow[], frontier: typeof lanes): Chunk | undefined {
    const lines = frontier && new Map<GitGraphRow, LaneRow>();
    let size = 0;
    for (const row of rows) {
      size += 64 + row.oid.length + row.subject.length + row.author.length;
      for (const parent of row.parents) size += parent.length + 4;
      if (frontier && lines) {
        const line = frontier.append(row);
        if (line.width > laneX(maxColumns)) return;
        size += 64 + 4 * (line.parents.length + line.incoming.length);
        lines.set(row, line);
        width = Math.max(width, line.width);
      }
    }
    if (size > maxUnits) return;
    return { start, rows, lines, units: size };
  }

  function paintForward() {
    displayed = chunks.slice();
    showingArchive = false;
    if (draw === "firstParent") publishedSolo = displayed;
    return snapshot(displayed, length, end, width);
  }

  function paintArchive() {
    displayed = readingWindow;
    readingWindow = [];
    showingArchive = true;
    return snapshot(displayed, length, chunkEnd(displayed[displayed.length - 1]), width);
  }

  function restore(page: GitGraphWindowPage): GraphRows | WindowRead | "limit" | "stale" {
    const first = chunks[0]?.start ?? 0;
    if (goal >= first && goal < end) {
      readingWindow = [];
      return paintForward();
    }
    const last = page.start + page.rows.length;
    if (goal < (readingWindow[0]?.start ?? page.start) || goal >= last) {
      readingWindow = [];
      return { index: goal };
    }
    if (draw && !page.lanes) return "stale";
    const frontier = draw ? createLanes(draw === "firstParent", page.lanes ?? undefined) : undefined;
    const chunk = makeChunk(page.start, page.rows, frontier);
    if (!chunk) return "limit";
    const size = readingWindow.reduce((sum, item) => sum + item.units, 0);
    if (size + chunk.units > maxUnits) return paintArchive();
    readingWindow.push(chunk);
    return extendArchive();
  }

  function extendArchive() {
    let size = readingWindow.reduce((sum, item) => sum + item.units, 0);
    let after = chunkEnd(readingWindow[readingWindow.length - 1]);
    const target = Math.min(length, Math.max(visibleEnd, goal + 2 * margin));
    while (after < target && readingWindow.length < maxPages) {
      const following = displayed.find(item => item.start === after) ?? chunks.find(item => item.start === after);
      if (!following) {
        if (after < visibleEnd || size <= maxUnits - maxPageUnits) return { index: after };
        break;
      }
      if (size + following.units > maxUnits) break;
      readingWindow.push(following);
      size += following.units;
      after = chunkEnd(following);
    }
    return paintArchive();
  }

  function missingWindow() {
    if (goal >= (chunks[0]?.start ?? 0) && goal < end) {
      readingWindow = [];
      return paintForward();
    }
    const last = readingWindow[readingWindow.length - 1];
    if (last && goal >= readingWindow[0].start && visibleEnd <= chunkEnd(last)) return paintArchive();
    rewind();
    return null;
  }

  function append(page: GitGraphPage): GraphRows | WindowRead | "limit" | "stale" | null {
    const { rows } = page;
    const chunk = makeChunk(end, rows, lanes);
    if (!chunk) {
      rewind();
      return "limit";
    }
    if (rows.length) chunks.push(chunk);
    end += rows.length;
    units += chunk.units;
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
      if (archived) {
        if (draw === "firstParent") publishedSolo = chunks.slice();
        readingWindow = [];
        return { index: goal };
      }
      rewind();
      return null;
    }
    // Stop prefetching early for exceptionally wide commits. Never
    // evict the requested row in pursuit of a full lookahead.
    if (next && end < until && rows.length) {
      const near = chunks.filter(chunk => chunk.start + chunk.rows.length > goal);
      if (near.length < maxPages && near.reduce((n, chunk) => n + chunk.units, 0) < maxUnits / 2) return null;
    }
    return paintForward();
  }

  function advance() {
    if (!next) return false;
    goal = length;
    visibleEnd = until = length + 1;
    return true;
  }

  return {
    seek, append, restore, missingWindow,
    record: () => ({ start: end, lanes: lanes?.checkpoint() ?? null }),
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
