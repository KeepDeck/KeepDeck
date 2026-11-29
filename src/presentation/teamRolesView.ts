/**
 * What Settings → Team roles shows of the catalog: each role's row and its
 * note, the files that brief nobody under no role, the problems in words,
 * and what an open editor offers. Read off the catalog Rust tells the page —
 * nothing here judges a role.
 */
import type { Role } from "../ipc/generated/roles/Role";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import { roleProblemWords } from "./roleCatalogWords";

export interface TeamRoleRow {
  role: Role;
  /** Beside the row: what kind of role this is, or that its file briefs
   * nobody. */
  note: string | null;
}

export interface TeamRolesView {
  rows: readonly TeamRoleRow[];
  /** Files under no role of the catalog that brief nobody, by the name the
   * file carries — listed so the one thing left to do with one, deleting
   * it, stays reachable. */
  orphans: readonly string[];
  problems: readonly { key: string; text: string }[];
  /** A change can be asked: the folder was read. */
  writable: boolean;
}

function note(role: Role): string | null {
  if (role.origin === "own") return "yours";
  if (role.origin === "edited") return "edited";
  return role.stored ? "unreadable — see above" : null;
}

export function teamRolesView(catalog: RoleCatalog): TeamRolesView {
  const ids = new Set(catalog.roles.map((role) => role.id));
  const builtIn = (id: string) => catalog.roles.some((role) => role.id === id && role.origin !== "own");
  const orphans = catalog.problems.flatMap((problem) => (problem.kind === "unreadable" && !ids.has(problem.id) ? [problem.id] : []));
  return {
    rows: catalog.roles.map((role) => ({ role, note: note(role) })),
    orphans,
    problems: catalog.problems.map((problem, index) => ({ key: `${index}:${problem.kind}`, text: roleProblemWords(problem, builtIn) })),
    writable: catalog.writable,
  };
}

/** What the editor offers for `role`, or for a new one when there is none:
 * the removal its file stands for, by its button's words, and whether its
 * standing and repeatability are the person's to say. */
export function roleEditorView(role: Role | null): { removal: string | null; ownShape: boolean } {
  if (role === null) return { removal: null, ownShape: true };
  if (role.origin === "own") return { removal: "Delete role", ownShape: true };
  return { removal: role.stored ? "Reset to default" : null, ownShape: false };
}
