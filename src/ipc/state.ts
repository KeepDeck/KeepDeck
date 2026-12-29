import { invoke } from "@tauri-apps/api/core";
import type { Answer } from "./generated/lifecycle/Answer";
import type { SavedSeat } from "./generated/lifecycle/SavedSeat";

export type DeckPage = Extract<Answer, { kind: "pageActivated" }>;

/** Acquire the file and the lifecycle together, before loading either. */
export function connectDeck(): Promise<DeckPage> {
  return invoke("deck_connect");
}

/**
 * Durable deck state ([F7]). The JSON is opaque to the Rust side — schema,
 * validation and migrations live in `src/domain/deck/persist.ts`; these commands
 * move its bytes atomically. Assignment claims travel separately.
 */

/** The stored deck JSON, or `null` on first run. */
export function loadDeckState(page: number): Promise<string | null> {
  return invoke<string | null>("deck_state_load", { page });
}

/** Persist the serialized deck (atomic tmp+rename on the Rust side). */
export function saveDeckState(json: string, page: number, revision: number, seats: SavedSeat[]): Promise<void> {
  return invoke("deck_state_save", { page, revision, json, seats });
}

/** Preserve an unusable stored deck as `deck.json.bak` instead of letting the
 * next save overwrite the evidence. */
export function quarantineDeckState(page: number): Promise<void> {
  return invoke("deck_state_quarantine", { page });
}
