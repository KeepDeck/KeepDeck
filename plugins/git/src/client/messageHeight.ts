export const messageHeight = { min: 52, max: 480, initial: 124 } as const;

export function readMessageHeight(value: unknown): number | undefined {
  return typeof value === "number" && Number.isInteger(value) && value >= messageHeight.min && value <= messageHeight.max
    ? value : undefined;
}

export function resizeMessage(preferred: number, start: number, delta: number) {
  // Dragging up against the dock limit must not shrink a larger preference.
  if (delta <= 0 && start < preferred) return preferred;
  return Math.max(messageHeight.min, Math.min(messageHeight.max, Math.round(start - delta)));
}
