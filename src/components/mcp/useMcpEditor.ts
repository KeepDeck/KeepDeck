/**
 * The server editor: the generic library machine ([`useLibraryEditor`])
 * configured for MCP servers — the form is text the draft is built from, a
 * bundled row opens the read-only panel — plus the one derived fact only
 * this shell needs: the nav's groups.
 *
 * The bundled tier is presented THROUGH the machine (a view selection) but
 * is not a library: the machine's write scope is the domain's [`McpScope`],
 * so no write can name the tier — the nav offers it no "+ New", and a view
 * selection carries no scope at all.
 */
import { useMemo } from "react";
import { useBundledMcp } from "../../app/mcp/useBundledMcp";
import { useMcpRestart } from "../../app/mcp/useMcpRestart";
import { useMcpLibrary } from "../../app/useMcpLibrary";
import type { McpScope, McpServerDraft } from "../../domain/mcp";
import { useLibraryEditor, type LibraryConfirm } from "../library/useLibraryEditor";
import { bundledMcpRows } from "./bundledTier";
import { EMPTY_MCP_FORM, draftOfForm, formOfDraft, formOfRow, type McpForm } from "./mcpForm";
import { mcpFormVerdicts } from "./mcpFormVerdicts";
import { buildMcpGroups, type GroupProject, type McpNavGroup } from "./mcpGroups";
import { mcpRowAt, sameMcpEditorScope, type McpEditorScope, type McpRow } from "./mcpRows";
import { useLoginRequest } from "./useBrowserLogin";

export type McpConfirm = LibraryConfirm<McpScope>;

export interface McpEditorDeps {
  activeProject: GroupProject | null;
  onClose(): void;
  canClose: boolean;
}

/** Every field in the MCP form is a string and both forms have the same keys. */
function sameFields<T extends McpForm>(current: T, saved: T): boolean {
  for (const key in current) {
    if (current[key] !== saved[key]) return false;
  }
  return true;
}

export function useMcpEditor({ activeProject, onClose, canClose }: McpEditorDeps) {
  const { servers, ...state } = useMcpLibrary(true);
  const tier = useBundledMcp();
  const bundled = useMemo(() => bundledMcpRows(tier), [tier]);
  // The machine's rows: the library's and the tier's, so a view selection
  // can be looked up the same way an edit one is. `null` stays null — the
  // tier's presence must not read as "the library loaded".
  const rows = useMemo<McpRow[] | null>(
    () => (servers === null ? null : [...servers, ...bundled]),
    [servers, bundled],
  );

  const loginRequest = useLoginRequest();
  const editor = useLibraryEditor<
    McpEditorScope,
    McpScope,
    McpRow,
    McpForm,
    McpServerDraft,
    ReturnType<typeof mcpFormVerdicts>
  >({
    state: { rows, ...state },
    emptyForm: EMPTY_MCP_FORM,
    formOf: formOfRow,
    draftOf: draftOfForm,
    sameForm: sameFields,
    pendingEdits: loginRequest.selection !== null,
    afterSave: (form) => formOfDraft(draftOfForm(form)),
    rowAt: mcpRowAt,
    // The bundled tier is read-only: its rows open the view panel.
    writeScopeOf: (row) => (row.scope.kind === "bundled" ? null : row.scope),
    viewRowAt: (all, name) => mcpRowAt(all, { kind: "bundled" }, name),
    sameRef: (a, b) => a.name === b.name && sameMcpEditorScope(a.scope, b.scope),
    verdicts: (world) => mcpFormVerdicts(world, loginRequest),
    onClose,
    canClose,
  });

  // On the FIELDS, not the object: `activeProject` is a fresh literal per App
  // render. A narrowed identity carries the two fields the builder reads, so
  // the groups rebuild exactly when one of them changes.
  const projectId = activeProject?.id;
  const projectName = activeProject?.name;
  const activeIdentity = useMemo<GroupProject | null>(
    () => (projectId !== undefined && projectName !== undefined ? { id: projectId, name: projectName } : null),
    [projectId, projectName],
  );
  const groups = useMemo<McpNavGroup[]>(
    () => buildMcpGroups(servers, activeIdentity, bundled),
    [servers, bundled, activeIdentity],
  );

  const restart = useMcpRestart(
    editor.selection?.mode === "edit" ? editor.selection : null,
    servers,
    { listTrusted: editor.listTrusted && !editor.busy, vanished: editor.verdicts.vanished },
  );
  const { rows: _rows, ...machine } = editor;
  return { ...machine, servers, groups, loginRequest, restart };
}
