/**
 * SizeMoves: what a tile's first size is measured by beyond its ask, as
 * moves of it are heard — the window's phase and the shell laid by it, and
 * every state of the arrangement. Each arrangement state moves every tile:
 * its snapshot shows the teams' shapes but not its chrome or the display's
 * cell, and two states can reach the page as one, so a state that moved a
 * team's shape may also have moved what every tile is measured by.
 */
export interface SizeMovesSources {
  /** The window's phase, and the shell laid by it. */
  window: { subscribe(listener: () => void): () => void };
  /** The arrangement's state as the page hears it. */
  arrangement: { subscribe(listener: () => void): () => void };
}

export interface SizeMoves {
  /** What every tile is measured by beyond its ask: a value that moves when
   * it does. */
  current(): number;
  dispose(): void;
}

export function createSizeMoves(sources: SizeMovesSources): SizeMoves {
  let moves = 0;
  const moved = () => {
    moves += 1;
  };
  const stops = [sources.window.subscribe(moved), sources.arrangement.subscribe(moved)];
  return {
    current: () => moves,
    dispose() {
      for (const stop of stops.splice(0)) stop();
    },
  };
}
