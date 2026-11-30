/**
 * The role catalog as an agent reads it through the roles commands: what
 * each role is called and is for, where its holders sit, where it stands,
 * what it grants and where it comes from — and, for one role read on its
 * own, the charter its holder is told. Field by field, so what an agent is
 * told of a role is decided here, once; the catalog is the page's copy of
 * Rust's, which a list judges nothing by.
 */
import type { Capability } from "../ipc/generated/roles/Capability";
import type { Origin } from "../ipc/generated/roles/Origin";
import type { Pseudonym } from "../ipc/generated/roles/Pseudonym";
import type { Role } from "../ipc/generated/roles/Role";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import type { Standing } from "../ipc/generated/roles/Standing";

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

export function readRole(role: Role): ReadRole {
  return { ...listedRole(role), charter: role.charter };
}

/** The catalog as `roles.list` gives it: every role, and the pseudonyms a
 * new role may implement — what `roles.create`'s `implements` takes. */
export function rolesListed(catalog: RoleCatalog): { roles: ListedRole[]; implementable: readonly Pseudonym[] } {
  return { roles: catalog.roles.map(listedRole), implementable: catalog.implementable };
}
