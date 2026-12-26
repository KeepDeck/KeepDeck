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
import { addressForm, FRESH_PLACE, placeOf, STANDING_WORDS } from "./rolePlaceView";

/** What the editor holds while the person types. The charter travels as TWO
 * texts, its core and its details, each a paragraph per line, as a textarea
 * holds it; the catalog splits them and makes one charter of both. No id: a
 * new role's is made of its label, by the catalog. */
export interface RoleDraft {
  label: string;
  summary: string;
  core: string;
  details: string;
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
  core: "The few rules that matter most, a paragraph per line. The role's HOLDER is told them first, then the details. May stay empty.",
  details: "The rest of what the role's HOLDER is told, a paragraph per line. Say what it does not do as well — that is the half an agent invents when it is not said.",
  place: "Where its holders sit",
  grants: "What its holder may do",
  told: "What its holder is told",
  full: "Full instructions",
  /** Promises no CLI: which of them take a role at launch, and which can be
   * reminded, is each integration's. */
  fullWhen: "Built from the saved role when an agent is launched. An agent already running may keep the ones it started with until its next launch.",
  reminder: "Reminder",
  reminderWhen: "The core rules alone, read from the saved role each time they are repeated — so the next reminder has what you save now. Whether and when an agent gets one depends on its CLI.",
  /** The example a new role's empty label shows. */
  labelExample: "e.g. Deep Reviewer",
} as const;

/** What is open in the editor: a role of the catalog, or a new one. */
export type RoleSelection = { kind: "edit"; id: string } | { kind: "create" };

/** A new role's draft before anything is typed: no power ticked — the
 * least a role can be, with the boxes in front of the person. */
export const FRESH_DRAFT: RoleDraft = { label: "", summary: "", core: "", details: "", place: FRESH_PLACE, grants: [] };

/** The draft `role` opens on: its current texts, its place, and the powers
 * it grants — the person's to change only on a role of their own. */
export function draftOf(role: Role): RoleDraft {
  return {
    label: role.label,
    summary: role.summary,
    core: role.charter.slice(0, role.coreLines).join("\n"),
    details: role.charter.slice(role.coreLines).join("\n"),
    place: placeOf(role),
    grants: role.origin === "own" ? [...role.grants] : null,
  };
}

/** The change the draft asks: a new role at the place picked, granting what
 * is ticked; or new texts for the open one, and for a role of one's own the
 * powers ticked — its place stays where it is. */
export function roleChangeOf(selection: RoleSelection, draft: RoleDraft): ChangeForm {
  const texts = { label: draft.label, summary: draft.summary, core: draft.core, details: draft.details };
  return selection.kind === "create"
    ? { kind: "create", ...texts, shape: { place: draft.place, grants: draft.grants ?? [] } }
    : { kind: "edit", id: selection.id, ...texts, grants: draft.grants };
}

export interface TeamRoleRow {
  role: Role;
  /** The addresses its holders answer to. */
  address: string;
  /** Its id, where it is not its pseudonym — a role at a built-in's — so
   * the person sees which file it is; none where the address already says
   * it. */
  id: string | null;
  /** Where it stands, in the words the editor's places say it with. */
  standing: string;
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
    rows: catalog.roles.map((role) => ({
      role,
      address: addressForm({ name: role.pseudonym, repeatable: role.repeatable }),
      id: role.id === role.pseudonym ? null : role.id,
      standing: STANDING_WORDS[role.standing],
      note: note(role),
    })),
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
 * place is the person's to say, what the box that asks for several says —
 * its holders' addresses, at the role's pseudonym, or by number alone for a
 * role whose address the catalog has not made yet: the preview says that
 * one — and, for a role made, that a new label moves no address. */
export function roleEditorView(role: Role | null): { removal: string | null; ownShape: boolean; several: string; addressStays: string | null } {
  if (role === null) return { removal: null, ownShape: true, several: "a team may hold several, each at a number of its own (1, 2, …)", addressStays: null };
  const several = `a team may hold several (${addressForm({ name: role.pseudonym, repeatable: true })})`;
  const addressStays = `The address stays ${addressForm({ name: role.pseudonym, repeatable: role.repeatable })} — a label changes what people read, not where its holders sit.`;
  if (role.origin === "own") return { removal: "Delete role", ownShape: true, several, addressStays };
  return { removal: role.stored ? "Reset to default" : null, ownShape: false, several, addressStays };
}
