/** Keep source boundaries on the reader's side. A bad worker range must
 * never substitute, drop or reorder source characters. */
function lineStarts(text: string): number[] {
  const starts = [0];
  for (let i = text.indexOf("\n"); i !== -1; i = text.indexOf("\n", i + 1)) {
    starts.push(i + 1);
  }
  return starts;
}

export function indexSource(text: string): Uint32Array {
  return Uint32Array.from(lineStarts(text));
}

export function lineEnd(text: string, lf: number): number {
  return lf < text.length && text.charCodeAt(lf - 1) === 13 ? lf - 1 : lf;
}

/** A file retains one original string. Rows are offsets, so reading or
 * copying a range never depends on which rows are mounted. */
export function sourceFile(text: string) {
  const starts = lineStarts(text);
  function end(row: number) {
    return row + 1 < starts.length ? lineEnd(text, starts[row + 1] - 1) : text.length;
  }
  // Keep the horizontal range when the longest line scrolls out. Tabs
  // advance to the next stop, just as in the monospace view.
  let columns = 0;
  let tab = text.indexOf("\t");
  for (let i = 0; i < starts.length; i++) {
    let cursor = starts[i];
    let length = 0;
    const stop = end(i);
    while (tab !== -1 && tab < stop) {
      length += tab - cursor;
      length += 4 - length % 4;
      cursor = tab + 1;
      tab = text.indexOf("\t", cursor);
    }
    columns = Math.max(columns, length + stop - cursor);
  }
  return {
    text, starts, columns, end,
    line: (row: number) => starts[row] === undefined ? "" : text.slice(starts[row], end(row)),
  };
}

export type SourceFile = ReturnType<typeof sourceFile>;
