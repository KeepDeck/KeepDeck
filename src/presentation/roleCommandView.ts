/**
 * The role catalog as an agent reads it through the roles commands: what
 * each role is called and is for, where its holders sit, where it stands,
 * what it grants and where it comes from — and, for one role read on its
 * own, the charter its holder is told. Field by field, so what an agent is
 * told of a role is decided here, once; the catalog is the page's copy of
 * Rust's, which a list judges nothing by.
 */
import { typedRoleId } from "../domain/mail";
import type { Capability } from "../ipc/generated/roles/Capability";
import type { Origin } from "../ipc/generated/roles/Origin";
import type { Pseudonym } from "../ipc/generated/roles/Pseudonym";
import type { Role } from "../ipc/generated/roles/Role";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import type { Standing } from "../ipc/generated/roles/Standing";
import { NEW_ROLE_LABEL_HINT, POWER_NAMES, STANDING_NAMES } from "./roleCatalogWords";

export const ROLE_COMMAND_WORDS = {
  list: "List available roles, their grants and the built-in pseudonyms a new role can implement.",
  read: "Read a role and its whole charter. coreLines counts the leading paragraphs repeated in role reminders.",
  id: "The role id from roles.list.",
  create: "Create a role in the shared catalog. Requires createRoles. You can grant only powers you hold. Only the user can edit or remove roles in Settings.",
  label: NEW_ROLE_LABEL_HINT,
  summary: "One line telling teammates what this role does.",
  core: "What the holder must deliver and where the role stops. These lines come first in the charter and repeat in reminders. Use one paragraph per line.",
  charter: 'Remaining instructions, one paragraph per line. Without core, put the whole charter here. Send "" if core covers everything.',
  implements: (head: string) =>
    `Use a name from roles.list (implementable). For example, reviewer gives reviewer-1, reviewer-2 and so on. Use ${head} to head a team. Omit standing and repeatable when using implements. Without implements, the role uses its own id.`,
  standing: `Without implements, choose ${STANDING_NAMES}. Defaults to reports.`,
  repeatable: "Without implements, allow multiple numbered holders per team (default true) or a single holder (false).",
  grants: `Comma-separated powers. Omit for no powers, even when implementing a built-in role. Choose from ${POWER_NAMES}.`,
} as const;

/** A role as the list gives it. */
export interface ListedRole {
  /** What a command names it by: `team.add`'s `role`, `roles.read`'s `id`. */
  id: string;
  label: string;
  /** The line every teammate of a holder is told. */
  summary: string;
  /** Where its holders sit — the address teammates write to, numbered when
   * `repeatable`. */
  pseudonym: string;
  standing: Standing;
  repeatable: boolean;
  grants: readonly Capability[];
  origin: Origin;
}

/** A role as `roles.read` gives it: the list's fields, and its charter. */
export interface ReadRole extends ListedRole {
  /** What its holder is told, one paragraph per entry. */
  charter: readonly string[];
  /** Number of leading paragraphs repeated in reminders. */
  coreLines: number;
  warning?: string;
}

/** Describe the snapshot an agent can use. File names and OS errors belong in Settings. */
export function roleCatalogWarning(catalog: RoleCatalog, id?: string): string | undefined {
  const { problems } = catalog;
  if (!catalog.writable) {
    return problems.some((problem) => problem.kind === "folderUnreadable")
      ? "KeepDeck could not load saved roles. Only built-in roles are available and changes are disabled."
      : "The role catalog stopped. Results may be stale and changes are disabled.";
  }
  if (problems.some((problem) => problem.kind === "notReadBack")) {
    return "KeepDeck could not refresh the role catalog after a write. Results may be incomplete.";
  }
  if (problems.some((problem) => "id" in problem && (id === undefined || typedRoleId(problem.id) === id))) {
    return "KeepDeck could not apply all saved role settings. Check Team roles in Settings.";
  }
}

export function listedRole(role: Role): ListedRole {
  return {
    id: role.id,
    label: role.label,
    summary: role.summary,
    pseudonym: role.pseudonym,
    standing: role.standing,
    repeatable: role.repeatable,
    grants: role.grants,
    origin: role.origin,
  };
}

export function readRole(role: Role, warning?: string): ReadRole {
  return { ...listedRole(role), charter: role.charter, coreLines: role.coreLines, ...(warning && { warning }) };
}

/** The catalog as `roles.list` gives it: every role, and the pseudonyms a
 * new role may implement — what `roles.create`'s `implements` takes. */
export function rolesListed(catalog: RoleCatalog): { roles: ListedRole[]; implementable: readonly Pseudonym[]; warning?: string } {
  const warning = roleCatalogWarning(catalog);
  return { roles: catalog.roles.map(listedRole), implementable: catalog.implementable, ...(warning && { warning }) };
}
