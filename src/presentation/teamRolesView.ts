/**
 * What Settings → Team roles shows of the catalog: each role's row and its
 * note, the files that brief nobody under no role, the problems in words,
 * and what an open editor offers. Read off the catalog Rust tells the page —
 * nothing here judges a role.
 */
import type { Capability } from "../ipc/generated/roles/Capability";
import type { ChangeForm } from "../ipc/generated/roles/ChangeForm";
import type { Place } from "../ipc/generated/roles/Place";
import type { Role } from "../ipc/generated/roles/Role";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import { roleProblemWords } from "./roleCatalogWords";
import { addressForm, FRESH_PLACE, placeOf } from "./rolePlaceView";

/** What the editor holds while the person types. The charter travels as ONE
 * text, a paragraph per line, as a textarea holds it; the catalog splits it.
 * No id: a new role's is made of its label, by the catalog. */
export interface RoleDraft {
  label: string;
  summary: string;
  charter: string;
  /** Where its holders sit: picked for a new role, its own for one made. */
  place: Place;
  /** The powers ticked — none to start with, for a new role; null for a
   * built-in, whose powers are the deck's and never sent. */
  grants: Capability[] | null;
}

/** What the Team roles page says around its fields. */
export const ROLE_FORM_WORDS = {
  intro:
    "A role is what a team member is for, and the words the deck briefs it with; its holders sit at the role's pseudonym. Edit a built-in role's texts, or add roles of your own — each is a file under KeepDeck's home, and deleting the file restores the default.",
  summary: "One line the OTHER members see in their roster, beside this role's address.",
  charter: "Told to the role's HOLDER, a paragraph per line. Say what it does not do as well — that is the half an agent invents when it is not said.",
  place: "Where its holders sit",
  grants: "What its holder may do",
} as const;

/** What is open in the editor: a role of the catalog, or a new one. */
export type RoleSelection = { kind: "edit"; id: string } | { kind: "create" };

/** A new role's draft before anything is typed: no power ticked — the
 * least a role can be, with the boxes in front of the person. */
export const FRESH_DRAFT: RoleDraft = { label: "", summary: "", charter: "", place: FRESH_PLACE, grants: [] };

/** The draft `role` opens on: its current texts, its place, and the powers
 * it grants — the person's to change only on a role of their own. */
export function draftOf(role: Role): RoleDraft {
  return { label: role.label, summary: role.summary, charter: role.charter.join("\n"), place: placeOf(role), grants: role.origin === "own" ? [...role.grants] : null };
}

/** The change the draft asks: a new role at the place picked, granting what
 * is ticked; or new texts for the open one, and for a role of one's own the
 * powers ticked — its place stays where it is. */
export function roleChangeOf(selection: RoleSelection, draft: RoleDraft): ChangeForm {
  const texts = { label: draft.label, summary: draft.summary, charter: draft.charter };
  return selection.kind === "create"
    ? { kind: "create", ...texts, shape: { place: draft.place, grants: draft.grants ?? [] } }
    : { kind: "edit", id: selection.id, ...texts, grants: draft.grants };
}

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
  /** How a team is built of these roles: where the gesture is, what a role
   * is to a member, and the two shapes a team takes. */
  teamHint: string;
}

function note(role: Role): string | null {
  if (role.origin === "own") return "yours";
  if (role.origin === "edited") return "edited";
  return role.stored ? "unreadable — see above" : null;
}

export function teamRolesView(catalog: RoleCatalog): TeamRolesView {
  return {
    rows: catalog.roles.map((role) => ({ role, note: note(role) })),
    // A built-in's file that briefs nobody is a problem of its own kind,
    // shown on the built-in's row; every other one is a file no role stands
    // for.
    orphans: catalog.problems.flatMap((problem) => (problem.kind === "unreadable" ? [problem.id] : [])),
    problems: catalog.problems.map((problem, index) => ({ key: `${index}:${problem.kind}`, text: roleProblemWords(problem) })),
    writable: catalog.writable,
    teamHint: teamHint(catalog),
  };
}

/** A member's address is its role's pseudonym, one member however many
 * roles sit at it; a led team has one head, at the head's address, and the
 * role on it may be the built-in or one of the person's own; a flat team is
 * peers only. Said of `catalog` alone: the built-ins are named as it labels
 * them. */
function teamHint(catalog: RoleCatalog): string {
  const roles = catalog.roles.map((role) => role.label).join(", ");
  const builtIn = (standing: Role["standing"]) => {
    const role = catalog.roles.find((candidate) => candidate.origin !== "own" && candidate.standing === standing);
    if (!role) throw new Error(`the role catalog has no built-in role that stands as ${standing}`);
    return role.label.toLowerCase();
  };
  return (
    `To build a team: use the team button in the workspace bar. Name the team, put agents on it, and give each a role — ${roles}. ` +
    `The role says what a member is for; where it sits is the role's pseudonym — the address teammates write to, numbered when a team may hold several (impl-1, impl-2). ` +
    `A role of yours sits at a pseudonym of its own, or at a built-in's, as a role that heads the team always sits at ${catalog.head}. An address is one member, whichever role is on it. ` +
    `A led team needs exactly one head: the built-in ${builtIn("leads")}, or a role of yours that heads the team. ` +
    `Or make everyone a ${builtIn("peer")} for a flat team, where agents work as equals and nobody assigns.`
  );
}

/** What the editor offers for `role`, or for a new one when there is none:
 * the removal its file stands for, by its button's words, whether its
 * place is the person's to say, and what the box that asks for several
 * says — its holders' addresses, at the role's pseudonym, or by number
 * alone for a role whose address the catalog has not made yet: the
 * preview says that one. */
export function roleEditorView(role: Role | null): { removal: string | null; ownShape: boolean; several: string } {
  const several = role === null ? "a team may hold several, each at a number of its own (1, 2, …)" : `a team may hold several (${addressForm({ name: role.pseudonym, repeatable: true })})`;
  if (role === null) return { removal: null, ownShape: true, several };
  if (role.origin === "own") return { removal: "Delete role", ownShape: true, several };
  return { removal: role.stored ? "Reset to default" : null, ownShape: false, several };
}
