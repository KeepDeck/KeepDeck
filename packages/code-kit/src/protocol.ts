/**
 * What the main thread and the highlight worker say to each other. The one
 * place both ends read, so neither can drift from the other's shape; the
 * guards are how each end proves what arrived, since a message crosses as
 * `unknown`.
 */
import { isJsonRecord } from "@keepdeck/plugin-api";
import { isPackedLines, type PackedLines } from "./packed";

/** Every job acknowledges completion so visible work can go next. */
export type HighlightRequest =
  | { kind: "tokenize"; id: number; text: string; lang: string }
  | { kind: "warm"; id: number; lang: string | null };

/** Worker → main thread: one reply per job. `lines` is null for a
 * warm-up or a language the kit didn't load; `error` is an engine failure, as text. */
export type HighlightReply =
  | { id: number; lines: PackedLines | null }
  | { id: number; error: string };

export function isHighlightRequest(value: unknown): value is HighlightRequest {
  if (!isJsonRecord(value) || typeof value.id !== "number") return false;
  if (value.kind === "warm") return value.lang === null || typeof value.lang === "string";
  return (
    value.kind === "tokenize" &&
    typeof value.text === "string" &&
    typeof value.lang === "string"
  );
}

export function isHighlightReply(value: unknown): value is HighlightReply {
  if (!isJsonRecord(value) || typeof value.id !== "number") return false;
  if ("error" in value) return typeof value.error === "string";
  return value.lines === null || isPackedLines(value.lines);
}
