/**
 * What Statistics counts — THE choice behind every amount the dialog shows:
 * the money at the model makers' list prices, or the tokens less what was
 * read back from cache (the work the calls did). One choice for every tab
 * that counts, so no tab can rank by one and show the other.
 */
export type StatsMeasure = "spend" | "tokens";

export const STATS_MEASURES: readonly StatsMeasure[] = ["spend", "tokens"];
