/**
 * What a role's holder may do, as Settings shows it: one box per power,
 * ticked for what the role grants — the person's to tick on a role of their
 * own, shown and not to be changed on a built-in, whose powers are the
 * deck's. Nothing here judges a grant: a person may grant any, and the
 * catalog answers the save.
 */
import type { Capability } from "../ipc/generated/roles/Capability";
import type { Role } from "../ipc/generated/roles/Role";
import { CAPABILITY_WORDS } from "./roleCatalogWords";
import type { RoleDraft } from "./teamRolesView";

const isPower = (key: string): key is Capability => Object.prototype.hasOwnProperty.call(CAPABILITY_WORDS, key);

/** Every power, in the order the boxes are shown: the catalog's own words'
 * order, so a power added there is a box here. */
const POWERS: Capability[] = Object.keys(CAPABILITY_WORDS).filter(isPower);

/** One power's box. */
export interface GrantRow {
  power: Capability;
  label: string;
  ticked: boolean;
  /** The powers ticked once this box is flipped, the rest as they were —
   * none for a box not to be changed, so a flip can never send a built-in
   * any. */
  flipped: Capability[] | null;
}

/** The boxes of the role open, and what is said under them. */
export interface GrantsView {
  rows: GrantRow[];
  hint: string;
}

/** `granted` with `power` ticked or cleared, in the boxes' order. */
export function withGrant(granted: readonly Capability[], power: Capability, ticked: boolean): Capability[] {
  return POWERS.filter((candidate) => (candidate === power ? ticked : granted.includes(candidate)));
}

/** Said under the boxes: a role grants only what is ticked — a head with
 * none ticked heads the team in name only. */
export const GRANTS_HINT =
  "Its holder may do only what is ticked. A role that heads the team with nothing ticked heads it in name only: it hands out no work and runs no board.";

/** Said under a built-in's boxes: its powers are the deck's. */
export const BUILT_IN_GRANTS_HINT = "A built-in role's powers are the deck's: shown here, not changed.";

/** The boxes for `draft`: its powers, the person's to change, for a new role
 * or one of their own — `role`'s, shown and not to be changed, for a
 * built-in, whose draft holds none. */
export function grantsView(draft: RoleDraft, role: Role | null): GrantsView {
  const drafted = draft.grants;
  const granted = drafted ?? role?.grants ?? [];
  const rows = POWERS.map((power): GrantRow => {
    const words = CAPABILITY_WORDS[power];
    const ticked = granted.includes(power);
    return { power, label: words.charAt(0).toUpperCase() + words.slice(1), ticked, flipped: drafted === null ? null : withGrant(drafted, power, !ticked) };
  });
  return { rows, hint: drafted === null ? BUILT_IN_GRANTS_HINT : GRANTS_HINT };
}
