export interface Rows<T> {
  readonly length: number;
  at(index: number): T | undefined;
}

export function emptyRows<T>(): Rows<T> {
  return { length: 0, at: () => undefined };
}

// Readers share the append-only table, but each published snapshot sees
// only the prefix that existed when its page arrived.
export function createRows<T>() {
  const rows: T[] = [];
  return {
    append(items: readonly T[]): Rows<T> {
      for (const item of items) rows.push(item);
      const length = rows.length;
      return { length, at: (index) => index >= 0 && index < length ? rows[index] : undefined };
    },
  };
}
