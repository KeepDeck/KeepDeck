/**
 * What a role's holder may do, as Settings shows it: one box per power,
 * ticked for what the role grants — the person's to tick on a role of their
 * own, shown and not to be changed on a built-in, whose powers are the
 * deck's. Nothing here judges a grant: a person may grant any, and the
 * catalog answers the save.
 */
import type { Capability } from "../ipc/generated/roles/Capability";
import { CAPABILITY_WORDS } from "./roleCatalogWords";

const isPower = (key: string): key is Capability => Object.prototype.hasOwnProperty.call(CAPABILITY_WORDS, key);

/** Every power, in the order the boxes are shown: the catalog's own words'
 * order, so a power added there is a box here. */
const POWERS: Capability[] = Object.keys(CAPABILITY_WORDS).filter(isPower);

/** One power's box. */
export interface GrantRow {
  power: Capability;
  label: string;
  ticked: boolean;
  /** The person may tick or clear it: a role of their own. */
  editable: boolean;
}

/** The boxes for a role granting `granted`, the person's to change when
 * `editable`. */
export function grantRows(granted: readonly Capability[], editable: boolean): GrantRow[] {
  return POWERS.map((power) => {
    const words = CAPABILITY_WORDS[power];
    return { power, label: words.charAt(0).toUpperCase() + words.slice(1), ticked: granted.includes(power), editable };
  });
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
