import { CommandRefusal } from "../../presentation/commandFailure";
import type { ArgSpec, CommandArgs, CommandSource } from "../../domain/commands";
import { requiredStr } from "./args";
import { findProject, findProjectOfPane, teamOfPane } from "../../domain/deck";
import type { WriteSource } from "../../domain/lifecycle";
import type { CommandDeck } from ".";

/**
 * How a library command reads WHICH library it is asked about.
 *
 * Shared by every per-project library the deck exposes (skills, MCP
 * servers): the argument, its wording, and the rule that resolves
 * "project" to an id have one home, so an agent learns the rule once and
 * a second library cannot drift from the first.
 */

/** The two libraries a command can name. Structurally the scope every
 * library's domain declares, minus whatever extra kinds one of them keeps
 * for itself (skills' bundled tier is never a command's target). */
export type LibraryScope = { kind: "global" } | { kind: "project"; projectId: string };

export const SCOPE: ArgSpec = {
  name: "scope",
  type: "string",
  required: true,
  description:
    'Which library to touch: "global" for every project, or "project" for the caller\'s own project',
};

/** Read `scope` as a library.
 *
 * The project arm deliberately takes NO id argument. An external caller is a
 * pane, and a pane belongs to exactly one project — letting it name an
 * arbitrary id would let an agent in one project write into another's
 * library. A host or plugin caller has no pane, so for them the project on
 * screen is the only thing "this project" can mean.
 */
export function libraryScopeOf(
  args: CommandArgs,
  source: CommandSource,
  deck: () => CommandDeck,
): LibraryScope {
  // Read ONCE, through the shared reader — and report the value that was
  // judged, not the raw wire value with its whitespace.
  const scope = requiredStr(args, SCOPE.name);
  if (scope === "global") return { kind: "global" };
  if (scope !== "project") {
    throw new CommandRefusal('scope must be "global" or "project"');
  }
  if (source.kind === "external") return { kind: "project", projectId: source.pane.projectId };
  // Resolve the project, not just its id, through the DOMAIN's by-id
  // selector: `activeId` is a plain string whose "none" is `""`, and it can
  // outlive the project it names, so an id check alone would let a stale id
  // build a scope pointing at a library that is gone.
  const current = deck();
  const active = findProject(current.projects, current.activeId);
  if (!active) {
    throw new CommandRefusal('no project is open, so there is no project library — use scope "global"');
  }
  return { kind: "project", projectId: active.id };
}

/** Who a library write is from, as the store's gate reads it: the agent's
 * pane, its team and project as the deck holds them — or null for a
 * plugin caller, which writes as the person. */
export function libraryWriterOf(source: CommandSource, deck: () => CommandDeck): WriteSource | null {
  if (source.kind !== "external") return null;
  const paneId = source.pane.id;
  const project = findProjectOfPane(deck().projects, paneId);
  const pane = project?.panes.find((candidate) => candidate.id === paneId);
  // A pane the deck no longer holds writes with its project alone, which
  // the store's gate still reads.
  const team = project && pane ? teamOfPane(project, pane).id : null;
  return { project: project?.id ?? source.pane.projectId, team, pane: paneId };
}
