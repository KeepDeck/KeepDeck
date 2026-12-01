/**
 * The role picker's data, built from the roles a team is open to.
 *
 * Which roles a team is open to, and the address each would take, are the
 * role catalog's answer (`open`, from Rust) — so a team with nobody on it
 * offers a lead or a peer, a led team its working roles, a flat team
 * another peer, and the picker never offers a role the landing would
 * refuse. Nothing is picked in advance: a role is chosen, never defaulted
 * into.
 */
import type { OpenRole } from "../ipc/generated/roles/OpenRole";

export interface RoleOption {
  value: string;
  label: string;
}

/** The picker before anybody has picked. */
export const NO_ROLE = "";

export const ROLE_WORDS = {
  label: "Role",
  prompt: "Pick a role",
  /** Ahead of the address a pick takes. */
  writeTo: "Teammates write to",
  unpicked: "Pick what it is on this team for — nothing is chosen for it",
  /** A roster no role can join — one the deck cannot read. */
  closed: "No role can join this team as its roster stands",
  /** While the catalog is asked which roles the team takes. */
  reading: "Reading which roles this team takes…",
} as const;

export interface RoleChoice {
  /** The roles on offer, in catalog order — the prompt ahead of them until
   * one is picked. */
  optionsFor(picked: string): RoleOption[];
  /** The address a pick takes on the team, or null for no pick — what the
   * picker SHOWS. */
  addressFor(roleId: string): string | null;
  /** What a pick asks the landing for, or null for no pick: the role, by
   * its id — the catalog seats it at its pseudonym's next address — never
   * the address shown, which for a role at a built-in's pseudonym (a head
   * of the user's own at `lead`, `deep-reviewer` at `reviewer-2`) names
   * the built-in. */
  askFor(roleId: string): string | null;
  /** `picked` while the team is still open to it, else no pick — a role
   * the catalog lost (or the roster closed) is not a pick any more. */
  pickOf(picked: string): string;
  /** The line under the field while nothing is picked. */
  unpickedHint: string;
}

/** The picker over `open`, each role labelled as the catalog it came from
 * names it. */
export function roleChoiceView(open: readonly OpenRole[], roles: readonly { id: string; label: string }[]): RoleChoice {
  const options = open.map(({ role }) => ({ value: role, label: roles.find((known) => known.id === role)?.label ?? role }));
  return {
    optionsFor: (picked) =>
      picked === NO_ROLE ? [{ value: NO_ROLE, label: ROLE_WORDS.prompt }, ...options] : options,
    addressFor: (roleId) => open.find(({ role }) => role === roleId)?.address ?? null,
    askFor: (roleId) => (open.some(({ role }) => role === roleId) ? roleId : null),
    pickOf: (picked) => (open.some(({ role }) => role === picked) ? picked : NO_ROLE),
    unpickedHint: open.length > 0 ? ROLE_WORDS.unpicked : ROLE_WORDS.closed,
  };
}

/** The picker while the catalog is still asked: nothing to pick yet, and
 * it says so — and a pick made before is kept, not lost: whether the team
 * is open to it is for the answer to say. */
export function roleChoiceReading(): RoleChoice {
  return { ...roleChoiceView([], []), pickOf: (picked) => picked, unpickedHint: ROLE_WORDS.reading };
}
