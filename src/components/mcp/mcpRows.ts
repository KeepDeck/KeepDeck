import type { McpLibraryRow } from "../../app/mcpLibrary";
/**
 * The rows the server dialog lists — the library's servers and the bundled
 * tier under one shape, so one nav shows both — and the scope vocabulary
 * that goes with them.
 *
 * Presentation, not domain: the domain knows the two scopes a server is
 * STORED in; the dialog adds the tier KeepDeck ships, which is read-only and
 * not a library at all. Every "which row is this" and "same scope?" question
 * the dialog asks is answered here, once.
 */
import { sameMcpScope, type BundledMcpState, type McpScope, type McpServerVerdict } from "../../domain/mcp";

/** The scopes the dialog shows: the two the library stores, and the tier
 * KeepDeck ships. A write never names the tier — see the machine's
 * `WriteScope`, which is the domain's [`McpScope`] alone. */
export type McpEditorScope = McpScope | { kind: "bundled" };

/** What a listed row holds: a stored file's verdict, or the state of a
 * server KeepDeck ships — the tier's own, never a file's. */
export type McpRowVerdict = McpServerVerdict | { kind: "bundled"; state: BundledMcpState };

/** One row as the dialog lists it. */
export interface McpRow {
  scope: McpEditorScope;
  name: string;
  verdict: McpRowVerdict;
  login?: McpLibraryRow["login"];
}

/** Whether two dialog scopes name the same library or tier. */
export function sameMcpEditorScope(a: McpEditorScope, b: McpEditorScope): boolean {
  if (a.kind === "bundled" || b.kind === "bundled") return a.kind === b.kind;
  return sameMcpScope(a, b);
}

/** The listed row at (scope, name) — "which row IS this one" asked once. */
export function mcpRowAt(
  rows: McpRow[] | null,
  scope: McpEditorScope,
  name: string,
): McpRow | undefined {
  return (rows ?? []).find((row) => row.name === name && sameMcpEditorScope(row.scope, scope));
}
