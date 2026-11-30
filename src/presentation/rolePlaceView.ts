/**
 * Where a role seats its holders, as Settings offers and shows it: the
 * places a new role may take — a pseudonym of its own under the lead or as a
 * peer, or a built-in's — each carrying its `Place` whole, the one spelling
 * of the addresses a pseudonym's holders answer to, and what a preview of a
 * new role says. Nothing here judges a place: which pseudonyms may be
 * implemented is the catalog's list, what a label makes is the catalog's
 * preview, and whether a role can be is said on save.
 */
import type { Place } from "../ipc/generated/roles/Place";
import type { Preview } from "../ipc/generated/roles/Preview";
import type { Pseudonym } from "../ipc/generated/roles/Pseudonym";
import type { Role } from "../ipc/generated/roles/Role";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import type { Standing } from "../ipc/generated/roles/Standing";

/** Where a role stands, as what its holder does — the one table the place
 * options, the rows, the roster's refusals and a command's standings say it
 * with. */
export const STANDING_WORDS: Record<Standing, string> = {
  leads: "heads the team",
  reports: "works under the lead",
  peer: "works as a peer",
};

/** The addresses a pseudonym's holders answer to: `reviewer-1, reviewer-2,
 * …` for one that numbers them, its one address (`lead`) for one that does
 * not. The page's one spelling of them, held to Rust's numbering by the
 * examples Rust writes. */
export function addressForm(pseudonym: { name: string; repeatable: boolean }): string {
  return pseudonym.repeatable ? `${pseudonym.name}-1, ${pseudonym.name}-2, …` : pseudonym.name;
}

/** One place the editor offers: the value its control sends, its words,
 * and the place itself — so nothing reads the value back into a place. */
export interface PlaceOption {
  value: string;
  label: string;
  place: Place;
}

/** The value of the option standing for `place`. */
export function placeValue(place: Place): string {
  return place.kind === "implements" ? `implements:${place.pseudonym}` : `declares:${place.standing}`;
}

/** The places a new role may take, as the editor offers them: the head's
 * place first, then a pseudonym of its own — under the lead or as a peer —
 * then each other built-in's, named as the catalog labels it. The ones to
 * implement are the catalog's `implementable`, as they stand there. */
export function placeOptions(catalog: RoleCatalog): PlaceOption[] {
  const labelOf = (pseudonym: Pseudonym) => catalog.roles.find((role) => role.id === pseudonym.name)?.label ?? pseudonym.name;
  const implementing = (pseudonym: Pseudonym): PlaceOption => {
    const place: Place = { kind: "implements", pseudonym: pseudonym.name };
    const label =
      pseudonym.standing === "leads"
        ? `Heads the team — at ${addressForm(pseudonym)}, one per team`
        : `As a ${labelOf(pseudonym)} — at ${addressForm(pseudonym)}, ${STANDING_WORDS[pseudonym.standing]}`;
    return { value: placeValue(place), label, place };
  };
  const own = (["reports", "peer"] as const).map((standing): PlaceOption => {
    const place: Place = { kind: "declares", standing, repeatable: true };
    return { value: placeValue(place), label: `At an address of its own — ${STANDING_WORDS[standing]}`, place };
  });
  const heads = catalog.implementable.filter((pseudonym) => pseudonym.standing === "leads").map(implementing);
  const others = catalog.implementable.filter((pseudonym) => pseudonym.standing !== "leads").map(implementing);
  return [...heads, ...own, ...others];
}

/** The place a new role starts at: a pseudonym of its own, under the
 * lead, that numbers its holders — the commonest kind. */
export const FRESH_PLACE: Place = { kind: "declares", standing: "reports", repeatable: true };

/** The place `value` picks among `options`, carrying over whether a team
 * may hold several from `current` when both declare their own — the box
 * the person ticked stays as ticked. */
export function pickPlace(options: readonly PlaceOption[], value: string, current: Place): Place {
  const picked = options.find((option) => option.value === value)?.place ?? current;
  return picked.kind === "declares" && current.kind === "declares" ? { ...picked, repeatable: current.repeatable } : picked;
}

/** Where `role` seats its holders, read off its two wire fields: one that
 * implements a built-in's pseudonym sits at a pseudonym not its id; one
 * that declares its own, at its id, standing and numbered as it is. */
export function placeOf(role: Role): Place {
  if (role.pseudonym !== role.id || role.standing === "leads") return { kind: "implements", pseudonym: role.pseudonym };
  return { kind: "declares", standing: role.standing, repeatable: role.repeatable };
}

/** Whether the editor asks if a team may hold several: only of a role of
 * its own pseudonym — one at a built-in's is numbered as that one is. */
export function offersSeveral(place: Place): boolean {
  return place.kind === "declares";
}

/** `place` with whether a team may hold several set to `several` — for a
 * pseudonym of its own; one at a built-in's has no say in it. */
export function withSeveral(place: Place, several: boolean): Place {
  return place.kind === "declares" ? { ...place, repeatable: several } : place;
}

/** Said once a role is made: where its holders sit is fixed, as an edit
 * carries none. */
export const PLACE_FIXED_HINT =
  "Where its holders sit is set when the role is made — the team rules run on it, and teammates write to its addresses. Delete the role and make it again to move it.";

/** What the editor says of a new role while its label and place are typed:
 * the addresses its holders would answer to, or nothing — a label that
 * makes no role yet is free to be typed, and why it does not is said on
 * save, as every refusal is. */
export function previewWords(preview: Preview | null): string | null {
  return preview?.kind === "named" ? `Teammates will write to it at ${addressForm(preview.pseudonym)}` : null;
}
