/**
 * JSON-RPC 2.0 message shaping for the MCP transport. The socket speaks one
 * JSON object per line (MCP stdio framing); these helpers own the framing
 * rules every layer above shares — most importantly that a reply, error
 * included, echoes the request's id, because correlation is all a client
 * has.
 */

/** A valid JSON-RPC id. `null` also stands in for "unknown" — the reply to
 * a line that never parsed. */
export type JsonRpcId = string | number | null;

/** JSON-RPC 2.0 error codes the transport emits. */
export const PARSE_ERROR = -32700;
export const INVALID_REQUEST = -32600;
export const METHOD_NOT_FOUND = -32601;
export const INVALID_PARAMS = -32602;
export const INTERNAL_ERROR = -32603;

/** The request's id, when the line parses and carries a routable one: a
 * string, or an integer-valued number within ±(2^53−1) — the range every
 * JSON parser preserves exactly. Booleans, objects, fractions and larger
 * integers degrade to null like garbage input: JSON.parse has already
 * ROUNDED an id beyond 2^53, and answering with the rounded value would be
 * a lie the client cannot correlate. The exact mirror of `echoable_id` in
 * crates/mcp/impl, pinned by tests on the same inputs. */
export function requestIdOf(line: string): JsonRpcId {
  let parsed: unknown;
  try {
    parsed = JSON.parse(line);
  } catch {
    return null;
  }
  if (typeof parsed !== "object" || parsed === null) return null;
  return routableId((parsed as { id?: unknown }).id);
}

export function routableId(id: unknown): JsonRpcId {
  if (typeof id === "string") return id;
  if (typeof id === "number" && Number.isSafeInteger(id)) return id;
  return null;
}

/** A refused caller: one of the server's own codes, never INTERNAL_ERROR,
 * which already means "try again later". The socket door refuses with the
 * same code (src-tauri/src/mcp/bridge.rs); both sides are held to codes.json. */
export const CALLER_REFUSED = -32001;

/** One serialized error reply for `line`, id echoed per `requestIdOf`. */
export function errorReply(
  line: string,
  code: number,
  message: string,
  data?: Record<string, unknown>,
): string {
  return JSON.stringify({
    jsonrpc: "2.0",
    id: requestIdOf(line),
    error: data === undefined ? { code, message } : { code, message, data },
  });
}

/** One serialized success reply for `line`, id echoed per `requestIdOf`. */
export function resultReply(line: string, result: unknown): string {
  return JSON.stringify({
    jsonrpc: "2.0",
    id: requestIdOf(line),
    result,
  });
}
