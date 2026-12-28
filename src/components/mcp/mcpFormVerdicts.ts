/**
 * Every verdict the server editor reaches about the form in hand — the
 * library-generic ones ([`libraryVerdicts`]) composed with the two that are
 * a server's own (its body, and the key/value blocks the form types as
 * lines), and `canSave`, the verdict the write machine gates on.
 */
import {
  mcpServerBodyProblem,
  mcpServerNameProblem,
  type McpScope,
  type McpServerBodyProblem,
} from "../../domain/mcp";
import {
  libraryVerdicts,
  type LibraryVerdicts,
  type Selection as LibrarySelection,
} from "../library/libraryVerdicts";
import type { EditorWorld } from "../library/useLibraryEditor";
import { draftOfForm, keyValueLinesProblem, type McpForm } from "./mcpForm";
import { mcpRowAt, type McpRow } from "./mcpRows";
import type { LoginRequest } from "./useBrowserLogin";

/** Which server the editor shows: an edit or a create names a LIBRARY scope;
 * the view mode is a bundled row and names none. */
export type Selection = LibrarySelection<McpScope>;

export interface McpFormVerdicts extends Omit<LibraryVerdicts, "retitled"> {
  /** What the body cannot be saved with — a missing field, or two credentials. */
  bodyProblem: McpServerBodyProblem;
  /** The first line of the environment (or headers) block that is not a
   * pair, when there is one — the save is refused rather than the line
   * silently dropped. */
  badLine: string | null;
  /** The open file could not be read, and this is why: the editor holds the
   * name alone, and what is saved replaces the file. `null` otherwise. */
  repairReason: string | null;
  canSignIn: boolean;
  canSave: boolean;
}

export function mcpFormVerdicts(
  world: EditorWorld<McpScope, McpRow, McpForm>,
  login?: Pick<LoginRequest, "pending" | "review" | "selection">,
): McpFormVerdicts {
  const { retitled, ...shared } = libraryVerdicts({
    ...world,
    rowAt: mcpRowAt,
    nameProblemOf: mcpServerNameProblem,
  });
  const { form, selection, rows } = world;
  const open = selection?.mode === "edit" ? mcpRowAt(rows, selection.scope, selection.name) : undefined;
  const repairReason = open?.verdict.kind === "malformed" ? open.verdict.reason : null;
  const { body } = draftOfForm(form);
  const bodyProblem = body.transport === "http" &&
    Object.keys(body.headers).some((key) => {
      const name = key.toLowerCase();
      return (form.authentication === "none" && name === "authorization") ||
        (form.authentication === "browser" && ["authorization", "host", "proxy-authorization"].includes(name));
    })
    ? "two-credentials" : mcpServerBodyProblem(body);
  const badLine =
    form.transport === "stdio"
      ? keyValueLinesProblem(form.env, "=")
      : keyValueLinesProblem(form.headers, ":");

  const valid =
    world.selection !== null &&
    !shared.isView &&
    (!shared.vanished || retitled) &&
    shared.nameProblem === null &&
    !shared.nameTaken &&
    bodyProblem === null &&
    (form.transport !== "http" ||
      (form.authentication !== "token" || form.bearerToken.trim() !== "") &&
      (form.authentication !== "headers" || form.headers.trim() !== "")) &&
    badLine === null;

  const canSignIn = valid && body.transport === "http" && form.authentication === "browser";
  // A permission selection only becomes durable through a completed browser login.
  const canSave = valid && world.dirty && (!canSignIn || (
    body.transport === "http" && !!body.oauth && !login?.pending && !login?.review && !login?.selection
  ));
  return Object.freeze({ ...shared, bodyProblem, badLine, repairReason, canSignIn, canSave });
}
