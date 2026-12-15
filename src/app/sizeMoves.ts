/**
 * SizeMoves: what a tile's first size is measured by beyond its ask, as
 * moves of it are heard. Each team's shape as the arrangement shows it moves
 * that team's tiles alone; every other move moves every tile — the window's
 * phase and the shell laid by it, the shapes' file read, and any state of
 * the arrangement no team's shape shows (its chrome, the display's cell).
 */
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";

export interface SizeMovesSources {
  /** The window's phase, and the shell laid by it. */
  window: { subscribe(listener: () => void): () => void };
  /** The arrangement's state as the page hears it. */
  arrangement: { snapshot(): Snapshot | null; subscribe(listener: () => void): () => void };
}

export interface SizeMoves {
  /** What a tile of `team` is measured by beyond its ask: a value that
   * moves when it does. */
  of(team: string): unknown;
  dispose(): void;
}

export function createSizeMoves(sources: SizeMovesSources): SizeMoves {
  let others = 0;
  let read = false;
  let shapes = new Map<string, string>();

  const heard = () => {
    const snapshot = sources.arrangement.snapshot();
    const nextRead = snapshot?.read ?? false;
    const next = new Map((snapshot?.teams ?? []).map((shape) => [shape.team, JSON.stringify(shape)]));
    const teams = new Set([...next.keys(), ...shapes.keys()]);
    const shaped = [...teams].some((team) => next.get(team) !== shapes.get(team));
    if (!shaped || nextRead !== read) others += 1;
    read = nextRead;
    shapes = next;
  };

  const stops = [
    sources.window.subscribe(() => {
      others += 1;
    }),
    sources.arrangement.subscribe(heard),
  ];

  return {
    of: (team) => [others, shapes.get(team) ?? null],
    dispose() {
      for (const stop of stops.splice(0)) stop();
    },
  };
}
