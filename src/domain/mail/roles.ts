/**
 * The roles a team member can hold, as the page reads them — and, until the
 * seat's reading moves to Rust as well, which role a member's seat holds.
 *
 * The catalog is `keepdeck-roles`': the roles KeepDeck ships with, the
 * user's role files merged over them, every check of them. It reaches the
 * page as one catalog (the role catalog manager) and is installed here
 * through [`configureRoleCatalog`]; every consumer reads it through
 * [`teamRoles`]. The page keeps no role of its own — nothing here spells
 * one — so the rules read a role's STANDING, never its id.
 */

/**
 * A power a role grants its holder, as the catalog spells it. The wire's
 * `Capability` read here: the catalog is installed through
 * [`configureRoleCatalog`] as `TeamRole`s, so a power Rust adds that this
 * does not name fails the build where the manager installs it.
 */
export type RolePower = "assignWork" | "manageRoster" | "createRoles" | "spawnAgents" | "manageBoard";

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
  /** The catalog's key, and the address teammates type — but for a role
   * that heads the team, whose holder sits at the head's address. A
   * repeatable role numbers its holders (`impl-1`), a singleton stands
   * alone (`reviewer`). */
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
  /** The powers its holder has — the catalog's, read as Rust reads them. */
  grants: readonly RolePower[];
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
let configured: { roles: readonly TeamRole[]; head: string } = { roles: [], head: "" };

export function teamRoles(): readonly TeamRole[] {
  return configured.roles;
}

/** The address of a team's head, whichever role holds the place — what the
 * page says for it, and the place a seat is read at. Rust's, told with the
 * catalog. */
export function headAddress(): string {
  return configured.head;
}

/**
 * Install the catalog every consumer reads from now on — the catalog as
 * Rust made it, so the invariants the accessors below lean on (a lead
 * exists, a peer exists) hold by construction: its merge starts from the
 * built-ins — and the head's address it came with. One production caller,
 * the role catalog manager.
 */
export function configureRoleCatalog(roles: readonly TeamRole[], head: string): void {
  configured = { roles, head };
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

/** Where a member sits: its address, and the role on it when that is not
 * the one the address spells — the head of `chief` is at `lead`. What the
 * role catalog's judges are handed, and what the page reads a role off. */
export interface TeamSeat {
  address: string;
  roleId: string | null;
}

/** What the role on `seat` grants — none for a seat the catalog cannot
 * account for: a role since lost, or one its place cannot hold, is no power
 * anywhere. Rust's `seat_grants`, held to it by the examples Rust writes. */
export function grantsOfSeat(seat: TeamSeat): readonly RolePower[] {
  return roleOfSeat(seat)?.role.grants ?? [];
}

/** Whether the role on `seat` grants `power`: the one question every rule
 * of the page asks of a member's powers. */
export function seatMay(seat: TeamSeat, power: RolePower): boolean {
  return grantsOfSeat(seat).includes(power);
}

/** The addresses, among `seats`, whose roles grant `power`, in their order —
 * who on a team hands out work, or runs its board. The one answer the
 * briefing, the mail gate and a hand-over's note give of it. */
export function holdersOf(seats: readonly TeamSeat[], power: RolePower): string[] {
  return seats.filter((seat) => seatMay(seat, power)).map((seat) => seat.address);
}

/** `addresses` as a sentence names them — `lead`, `lead or pm-1`, `lead,
 * pm-1 and docs-2` — for the sentences that say who holds a power. */
export function listed(addresses: readonly string[], conjunction: "or" | "and"): string {
  return addresses.length <= 1 ? addresses.join("") : `${addresses.slice(0, -1).join(", ")} ${conjunction} ${addresses[addresses.length - 1]}`;
}

/**
 * The role on a member's seat — the page's own reading, for mail, the
 * briefing and the board's caller, while the rules that judge a team are
 * Rust's (`keepdeck-roles`'s `seat_role`). It is held to Rust's reading of
 * the same seats by the examples Rust writes (`src/app/roleAddresses.test.ts`),
 * so the two cannot drift.
 *
 * Read as text first: the role named beside the address, else the one the
 * address spells — only a trailing `-<digits>` numbers a holder, which is
 * what lets a role id hold a dash of its own (`code-reviewer-2` is the
 * second `code-reviewer`). Then held to the seat: a repeatable role's holder
 * is numbered and a singleton's is not (letting `reviewer` stand for
 * `reviewer-1` would give one member two spellings), a role that leads sits
 * at the head's address and the head holds one that leads, and a role is
 * named beside an address at the head only.
 *
 * Null for a seat the catalog cannot account for — an address typed before
 * the catalog existed, a role since removed, or one the seat cannot hold.
 */
export function roleOfSeat(seat: TeamSeat): { role: TeamRole } | null {
  const address = seat.address.trim().toLowerCase();
  // Any character before the dash, line breaks too, as Rust reads it.
  const numbered = /^(.+)-(\d+)$/s.exec(address);
  const id = seat.roleId !== null ? seat.roleId.trim().toLowerCase() : numbered ? numbered[1].trim() : address;
  const role = roleById(id);
  if (!role || role.repeatable !== (numbered !== null)) return null;
  const head = address === headAddress();
  if ((role.standing === "leads") !== head) return null;
  if (seat.roleId !== null && !head) return null;
  return { role };
}
