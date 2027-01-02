/**
 * The server dialog's scope groups — which rows the nav shows, under which
 * heading, in which order — and the words the nav says about them.
 *
 * A pure function of the listed library, the active project and the
 * bundled tier: no React, no store. The ORDER is a rule about the library
 * (user content outranks app content), not about the dialog that renders it.
 */
import type { McpLibraryRow } from "../../app/mcpLibrary";
import { mcpScopeKey, sameMcpScope, type McpScope } from "../../domain/mcp";
import type { LibraryNavCopy, LibraryNavGroup } from "../library/LibraryNav";
import {
  MCP_PROJECT_LABEL,
  bundledMcpStateText,
  mcpCreateTitle,
  mcpEmptyCopy,
} from "../../presentation/mcpWords";
import { sameMcpEditorScope, type McpEditorScope, type McpRow } from "./mcpRows";

export interface GroupProject {
  id: string;
  name: string;
}

export type McpNavGroup = LibraryNavGroup<McpEditorScope, McpScope, McpRow>;

/** Global, the active project when there is one, then Bundled — the tier
 * last because user content outranks app content on the user's machine, and
 * with no scope to create into: nothing is authored into it. */
export function buildMcpGroups(
  servers: McpLibraryRow[] | null,
  activeProject: GroupProject | null,
  bundled: McpRow[],
): McpNavGroup[] {
  const all = servers ?? [];
  const inScope = (scope: McpScope) => all.filter((row) => sameMcpScope(row.scope, scope));
  const global: McpScope = { kind: "global" };
  const groups: McpNavGroup[] = [
    { label: "Global", scope: global, items: inScope(global), createScope: global },
  ];
  if (activeProject) {
    const scope: McpScope = { kind: "project", projectId: activeProject.id };
    groups.push({ label: activeProject.name, scope, items: inScope(scope), createScope: scope });
  }
  groups.push({ label: "Bundled", scope: { kind: "bundled" }, items: bundled, createScope: null });
  return groups;
}

/** The heading a scope is shown under, from the GROUPS — the one place that
 * knows which project a scope belongs to. */
export function labelForMcpScope(groups: McpNavGroup[], scope: McpEditorScope): string {
  return groups.find((group) => sameMcpEditorScope(group.scope, scope))?.label ?? MCP_PROJECT_LABEL;
}

/** One line under a row's name: what the server runs or reaches, why the
 * file could not be read — or, for a bundled server, what its state means. */
export function describeMcpRow(row: McpRow): string {
  if (row.verdict.kind === "bundled") return bundledMcpStateText(row.verdict.state);
  if (row.verdict.kind === "malformed") return `Cannot be read — ${row.verdict.reason}`;
  const { body } = row.verdict;
  if (body.transport === "http") {
    const state = {
      signedIn: "Signed in",
      signedOut: "Signed out",
      expired: "Sign-in expired",
      moreAccess: "Additional permissions requested",
    };
    return row.login ? `${state[row.login]} · ${body.url}` : body.url;
  }
  return [body.command, ...body.args].join(" ").trim();
}

export const MCP_NAV_COPY: LibraryNavCopy<McpEditorScope, McpScope, McpRow> = {
  ariaLabel: "MCP servers library",
  scopeKey: (scope) => (scope.kind === "bundled" ? "bundled" : mcpScopeKey(scope)),
  describe: describeMcpRow,
  createTitle: (scope) => mcpCreateTitle(scope.kind),
  emptyCopy: (scope) => mcpEmptyCopy(scope.kind),
};
