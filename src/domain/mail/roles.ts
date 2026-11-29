/**
 * The roles a team member can hold, as the page reads them — and, until the
 * address grammar moves to Rust as well, how an address names one.
 *
 * The catalog is `keepdeck-roles`': the roles KeepDeck ships with, the
 * user's role files merged over them, every check of them. It reaches the
 * page as one catalog (the role catalog manager) and is installed here
 * through [`configureRoleCatalog`]; every consumer reads it through
 * [`teamRoles`]. The page keeps no role of its own — nothing here spells
 * one — so the rules read a role's STANDING, never its id.
 */

/**
 * Where a role stands in its team's hierarchy — the ONE property the rules
 * read. Two rules ask it: a team's shape is judged by how many members lead
 * it, and a `task` is accepted only from one that does. A union rather than
 * flags, so a role cannot be two of these at once and a switch over it is
 * exhaustive.
 */
export type RoleStanding =
  /** Answers for the team and hands out the work; a team holds at most one. */
  | "leads"
  /** Works under a lead — its charter says so, so it cannot stand on a team
   * that has none. */
  | "reports"
  /** An equal among equals: nobody assigns, nobody outranks. Stands only
   * with other peers — a flat team. */
  | "peer";

/** One role a team member can hold, as the page's rules read it. */
export interface TeamRole {
  /** The address teammates type, and the catalog's key. A repeatable role
   * numbers its holders (`impl-1`), a singleton stands alone (`lead`). */
  id: string;
  /** How a person picks it. */
  label: string;
  /** Whether a team may hold more than one. */
  repeatable: boolean;
  /** Where the role stands in the team — see [`RoleStanding`]. */
  standing: RoleStanding;
  /** Told to the agent HOLDING this role, one paragraph per entry. */
  charter: readonly string[];
  /** Told to every OTHER member, one line, so the roster says what each
   * teammate is for rather than only what it is called. */
  summary: string;
}

/**
 * The catalog every consumer reads.
 *
 * A module-level slot rather than a parameter threaded through every rule:
 * ten signatures and their tests would change to carry what is still plain
 * data arriving from one place. [`configureRoleCatalog`] is that place.
 * Empty until the first catalog is in, which the app waits for before
 * anything that reads roles starts.
 */
let configured: readonly TeamRole[] = [];

export function teamRoles(): readonly TeamRole[] {
  return configured;
}

/**
 * Install the catalog every consumer reads from now on — the catalog as
 * Rust made it, so the invariants the accessors below lean on (a lead
 * exists, a peer exists) hold by construction: its merge starts from the
 * built-ins. One production caller, the role catalog manager.
 */
export function configureRoleCatalog(roles: readonly TeamRole[]): void {
  configured = roles;
}

/** One role by its id, or undefined for a name the catalog does not have. */
export function roleById(id: string): TeamRole | undefined {
  const needle = id.trim().toLowerCase();
  return teamRoles().find((role) => role.id === needle);
}

/** The role that answers for a team — the one whose standing is `leads`.
 * Present by construction: a catalog without it could not describe a led
 * team at all. Callers want it for PROSE (a refusal, a briefing, the
 * dialog's default), never to compare names against. */
export function leadRole(): TeamRole {
  const lead = teamRoles().find((role) => role.standing === "leads");
  if (!lead) throw new Error("the role catalog has no lead");
  return lead;
}

/** The role a flat team is made of — the one whose standing is `peer`.
 * Present by construction, like [`leadRole`], and wanted for the same
 * reason: prose that names it without spelling it. */
export function peerRole(): TeamRole {
  const peer = teamRoles().find((role) => role.standing === "peer");
  if (!peer) throw new Error("the role catalog has no peer");
  return peer;
}

/** Whether this address belongs to a role that leads its team. The one
 * question two rules ask, answered from the role's STANDING — so a catalog
 * of roles this file never heard of keeps both rules working. */
export function isLeadAddress(address: string | undefined): boolean {
  return (
    address !== undefined && parseRoleAddress(address)?.role.standing === "leads"
  );
}

/** The address the nth holder of a role answers to. A singleton IS its role
 * name; a repeatable one carries the number, because the number is the only
 * thing telling two implementers apart. */
export function roleAddress(role: TeamRole, ordinal: number): string {
  return role.repeatable ? `${role.id}-${ordinal}` : role.id;
}

/**
 * The role an address names, and which holder it is.
 *
 * The address is the ONLY thing stored, so this is what makes it more than a
 * string. Only a trailing `-<digits>` counts as an ordinal, which is what
 * lets a future role id contain a dash of its own (`code-reviewer-2` reads as
 * the second `code-reviewer`, not as `code` holder `reviewer-2`).
 *
 * Null for anything the catalog does not have — an address a person typed
 * before the catalog existed, or a role that has since been removed.
 */
export function parseRoleAddress(
  address: string,
): { role: TeamRole; ordinal: number } | null {
  const trimmed = address.trim().toLowerCase();
  const exact = roleById(trimmed);
  // A bare id is the address of a SINGLETON only. Letting `reviewer` stand
  // for `reviewer-1` would give one member two spellings, and addressing
  // compares them as strings — a teammate told one of them would be writing
  // to nobody.
  if (exact) return exact.repeatable ? null : { role: exact, ordinal: 1 };
  const numbered = /^(.+)-(\d+)$/.exec(trimmed);
  if (!numbered) return null;
  const role = roleById(numbered[1]);
  if (!role || !role.repeatable) return null;
  return { role, ordinal: Number.parseInt(numbered[2], 10) };
}

/**
 * A free address for `role`, given what is already taken.
 *
 * Numbering is the deck's job, not the person's: an address has to be unique
 * to work at all, and asking someone to keep track of that is asking them to
 * do bookkeeping the deck can see and they cannot. Null when a singleton role
 * is already held — the caller says so rather than minting a second `lead`.
 */
export function mintRoleAddress(
  role: TeamRole,
  taken: Iterable<string>,
): string | null {
  const held = new Set([...taken].map((address) => address.trim().toLowerCase()));
  if (!role.repeatable) {
    return held.has(role.id) ? null : role.id;
  }
  for (let ordinal = 1; ordinal <= held.size + 1; ordinal += 1) {
    const address = roleAddress(role, ordinal);
    if (!held.has(address)) return address;
  }
  // Unreachable: one more candidate than there are taken addresses.
  return null;
}
