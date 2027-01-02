import type { Pane, Team, Project } from "../deck";
import { findTeam, findTeamByName, paneDisplayTitle } from "../deck";

/** Command-layer resolution outcome: a value or a human-readable refusal.
 * Refusals become `failed` command errors verbatim, so they are written for
 * the caller's eyes (a voice history line, an MCP tool error). */
export type Resolved<T> = { ok: true; value: T } | { ok: false; message: string };

/**
 * Resolve a project reference — an exact id first, else a case-insensitive
 * name match. External callers address projects by what they see (the
 * name); ids serve programmatic callers reading `project.list`. Ambiguity
 * is a refusal, not a guess: with two projects named "web", a spawn must
 * not land in either at random. Pure.
 */
export function resolveProjectRef(
  projects: Project[],
  ref: string,
): Resolved<Project> {
  const byId = projects.find((w) => w.id === ref);
  if (byId) return { ok: true, value: byId };
  const needle = ref.trim().toLowerCase();
  const named = projects.filter((w) => w.name.toLowerCase() === needle);
  if (named.length === 1) return { ok: true, value: named[0] };
  return {
    ok: false,
    message:
      named.length === 0
        ? `no project "${ref}"`
        : `project name "${ref}" is ambiguous`,
  };
}

/**
 * Resolve a team inside `project` — an exact team id first, else its name by the
 * key every name question uses (trimmed, case-insensitive). A name is an
 * address people type; ids serve programmatic callers reading
 * `project.list`. Pure.
 */
export function resolveTeamRef(project: Project, ref: string): Resolved<Team> {
  const team = findTeam(project, ref) ?? findTeamByName(project, ref);
  return team
    ? { ok: true, value: team }
    : { ok: false, message: `no team "${ref}" in project "${project.name}"` };
}

/**
 * Resolve a pane inside `project` — an exact pane id first, else a
 * case-insensitive match on the pane's display title (what the header shows,
 * e.g. "Claude 2") or its user-given name. Same no-guessing rule as
 * projects. Pure.
 */
export function resolvePaneRef(
  project: Project,
  // Only what naming a pane actually needs, which is what `paneDisplayTitle`
  // takes. `AgentInfo[]` satisfies it, so every existing caller is unchanged
  // — but a caller that can produce labels without assembling a full catalog
  // (the composition root reads them straight off the plugin registry) no
  // longer has to invent `command`, `features` and `installed` to ask a
  // question that never reads them.
  agents: readonly { id: string; label: string }[],
  ref: string,
): Resolved<Pane> {
  const byId = project.panes.find((p) => p.id === ref);
  if (byId) return { ok: true, value: byId };
  const needle = ref.trim().toLowerCase();
  const matched = project.panes.filter(
    (p, i) =>
      paneDisplayTitle(p, i, agents).toLowerCase() === needle ||
      p.name?.toLowerCase() === needle,
  );
  if (matched.length === 1) return { ok: true, value: matched[0] };
  return {
    ok: false,
    message:
      matched.length === 0
        ? `no agent "${ref}" in project "${project.name}"`
        : `agent "${ref}" is ambiguous in project "${project.name}"`,
  };
}
