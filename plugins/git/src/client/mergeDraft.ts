import type { GitConflictBlock, GitConflictFile } from "@keepdeck/plugin-api";

export type Side = "ours" | "base" | "theirs";
type Conflict = Extract<GitConflictBlock, { kind: "conflict" }>;
type Choice = { side: Side; lines?: ReadonlySet<number> };

interface Region {
  start: number;
  end: number;
  original: string;
  ours: string;
  base: string;
  theirs: string;
  choices: Choice[];
}

export interface MergeDraft {
  text: string;
  regions: Region[];
  current: number;
}

export const displayText = (text: string) => text.replace(/\r\n?/g, "\n");

// Git adds a newline before the closing marker even for an unterminated
// final line. Restore the exact stage bytes only on a matching pair.
function signature(ours: string, theirs: string) {
  const terminated = (s: string) => s && !s.endsWith("\n") ? s + "\n" : s;
  return JSON.stringify([terminated(ours), terminated(theirs)]);
}

function candidates(blocks: GitConflictBlock[]) {
  const versions = new Map<string, Conflict | null>();
  function add(block: Conflict) {
    const key = signature(block.ours, block.theirs);
    const old = versions.get(key);
    if (old === undefined) versions.set(key, block);
    else if (old && (old.ours !== block.ours || old.theirs !== block.theirs || old.base !== block.base)) {
      versions.set(key, null);
    }
  }
  for (let i = 0; i < blocks.length; i++) {
    const block = blocks[i];
    if (block.kind !== "conflict") continue;
    add(block);
    // zdiff3 moves identical edges outside the markers.
    const a = linesOf(block.ours);
    const b = linesOf(block.theirs);
    let first = 0;
    let last = 0;
    const length = Math.min(a.length, b.length);
    while (first < length && a[first] === b[first]) first++;
    while (last < length - first && a[a.length - last - 1] === b[b.length - last - 1]) last++;
    if (first || last) add({ ...block, ours: a.slice(first, a.length - last).join(""), theirs: b.slice(first, b.length - last).join("") });
  }
  // The default merge style joins neighbouring blocks across short gaps.
  for (let i = 0; i < blocks.length; i++) {
    const block = blocks[i];
    if (block.kind !== "conflict") continue;
    const group = [block];
    const gaps: string[] = [];
    while (i + 2 < blocks.length) {
      const gap = blocks[i + 1];
      const next = blocks[i + 2];
      if (gap.kind !== "common" || next.kind !== "conflict" || linesOf(gap.text).length > 3) break;
      gaps.push(gap.text);
      group.push(next);
      i += 2;
    }
    if (!gaps.length) continue;
    const joined = (side: Side) => group.map((part, n) => part[side] + (gaps[n] ?? "")).join("");
    add({ kind: "conflict", ours: joined("ours"), base: joined("base"), theirs: joined("theirs") });
  }
  return versions;
}

export function startMerge(file: GitConflictFile): MergeDraft {
  const versions = candidates(file.blocks);

  // The working copy can already contain hand edits, or fewer conflicts
  // than the index. Only complete marker ranges are replaceable.
  const text = file.working;
  const regions: Region[] = [];
  let open: { width: number; start: number; ours: number; base?: number; baseEnd?: number; middle?: number; theirs?: number } | undefined;
  for (const line of text.matchAll(/^(<{7,}|\|{7,}|={7,}|>{7,})(?:[ \t][^\n]*)?\r?(?:\n|$)/gm)) {
    const marker = line[1];
    const end = line.index + line[0].length;
    if (marker[0] === "<") {
      if (open) return { text, regions: [], current: 0 };
      open = { width: marker.length, start: line.index, ours: end };
    } else if (open && open.width === marker.length) {
      if (marker[0] === "|" && open.middle === undefined) {
        open.middle = line.index;
        open.base = end;
      } else if (marker[0] === "=" && !open.theirs && /^=+\r?\n$/.test(line[0])) {
        open.middle ??= line.index;
        open.baseEnd = line.index;
        open.theirs = end;
      } else if (marker[0] === ">" && open.theirs && open.middle !== undefined) {
        const ours = text.slice(open.ours, open.middle);
        const theirs = text.slice(open.theirs, line.index);
        const match = versions.get(signature(ours, theirs));
        // A README may itself contain examples of merge markers. Only
        // offer replacements for blocks corroborated by the index.
        if (match && (open.base === undefined ||
            signature(text.slice(open.base, open.baseEnd), "") === signature(match.base, ""))) {
          regions.push({ ...match, start: open.start, end, original: text.slice(open.start, end), choices: [] });
        }
        open = undefined;
      } else open = undefined;
    }
  }
  return { text, regions, current: 0 };
}

export function linesOf(text: string) {
  return text.match(/[^\n]*\n|[^\n]+$/g) ?? [];
}

export function chosen(region: Region, side: Side, index?: number) {
  const choice = region.choices.find(item => item.side === side);
  if (!choice) return false;
  return !choice.lines || (index !== undefined && choice.lines.has(index));
}

export function choose(draft: MergeDraft, side: Side, line?: number): MergeDraft {
  const { current, regions, text } = draft;
  const region = regions[current];
  const body = region?.[side];
  if (body === undefined) return draft;
  let choices: Choice[];
  if (line === undefined) {
    choices = chosen(region, side) ? [] : [{ side }];
  } else {
    const lines = linesOf(body);
    const previous = region.choices.find(item => item.side === side);
    const selected = new Set(previous && !previous.lines ? lines.keys() : previous?.lines);
    if (!selected.delete(line)) selected.add(line);
    choices = region.choices.filter(item => item.side !== side);
    if (selected.size) {
      const insert = previous ? region.choices.indexOf(previous) : choices.length;
      choices.splice(insert, 0, selected.size === lines.length ? { side } : { side, lines: selected });
    }
  }
  const replacement = choices.length ? choices.map((choice, n) => {
    const source = region[choice.side];
    const part = choice.lines ? linesOf(source).filter((_, i) => choice.lines?.has(i)).join("") : source;
    if (part && !part.endsWith("\n") && n + 1 < choices.length) return part + (region.original.includes("\r\n") ? "\r\n" : "\n");
    return part;
  }).join("") : region.original;
  const delta = replacement.length - (region.end - region.start);
  return {
    current, text: text.slice(0, region.start) + replacement + text.slice(region.end),
    regions: regions.map((item, index) => {
      if (index < current) return item;
      if (index === current) return { ...item, end: item.end + delta, choices };
      return { ...item, start: item.start + delta, end: item.end + delta };
    }),
  };
}

// A textarea normalizes line endings. Map just the changed span back to
// source offsets, keeping the surrounding working bytes intact.
function sourceOffset(text: string, position: number) {
  let offset = position;
  for (let i = text.indexOf("\r\n"); i >= 0 && i < offset; i = text.indexOf("\r\n", i + 2)) offset++;
  return offset;
}

export function editResult(draft: MergeDraft, value: string): MergeDraft {
  const old = displayText(draft.text);
  if (value === old) return draft;
  let from = 0;
  let tail = 0;
  while (from < old.length && old[from] === value[from]) from++;
  while (tail < Math.min(old.length, value.length) - from &&
      old[old.length - 1 - tail] === value[value.length - 1 - tail]) tail++;
  const start = sourceOffset(draft.text, from);
  const end = sourceOffset(draft.text, old.length - tail);
  const eol = draft.text.match(/\r?\n/)?.[0] ?? "\n";
  const added = value.slice(from, value.length - tail).replace(/\n/g, eol);
  const text = draft.text.slice(0, start) + added + draft.text.slice(end);
  const delta = text.length - draft.text.length;
  // Inside a single block keep the sources in place. Undoing a subsequent
  // choice restores the hand edit. A cross-boundary edit loses the affected
  // anchors and can only be edited as text.
  const regions: Region[] = [];
  let current = 0;
  for (const [index, item] of draft.regions.entries()) {
    if (index === draft.current) current = regions.length;
    if (item.end <= start) regions.push(item);
    else if (item.start >= end) regions.push({ ...item, start: item.start + delta, end: item.end + delta });
    else if (item.start <= start && end <= item.end) {
      const nextEnd = item.end + delta;
      regions.push({ ...item, end: nextEnd, original: text.slice(item.start, nextEnd), choices: [] });
    }
  }
  return { text, regions, current: Math.max(0, Math.min(current, regions.length - 1)) };
}
