/**
 * What Settings → Team roles shows of the catalog: each role's row and its
 * note, the files that brief nobody under no role, the problems in words,
 * and what an open editor offers. Read off the catalog Rust tells the page —
 * nothing here judges a role.
 */
import type { Role } from "../ipc/generated/roles/Role";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import type { Shape } from "../ipc/generated/roles/Shape";
import type { Standing } from "../ipc/generated/roles/Standing";
import { roleProblemWords } from "./roleCatalogWords";

/** Where a role of one's own may stand, as the editor offers it — every
 * standing, so a head of one's own reads as one: it sits at the head's
 * pseudonym, as [`newRoleShape`] asks. Whether a shape can be is the
 * catalog's to say when it is saved. */
export const STANDING_OPTIONS: readonly { value: Standing; label: string }[] = [
  { value: "leads", label: "Heads the team — at the head's address, one per team" },
  { value: "reports", label: "Works under the lead" },
  { value: "peer", label: "A peer — flat teams only" },
];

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

/** Whether the editor asks if a team may hold several of a role standing
 * so: never of one that leads, which is held once — the catalog refuses it
 * repeatable, and the standing picked already says one per team. */
export function offersRepeatable(standing: Standing): boolean {
  return standing !== "leads";
}

/** The shape a new role is asked with, from what the editor holds: a head
 * of one's own at the head's pseudonym — `head`, the catalog's — any other
 * at a pseudonym of its own, numbered only where the editor asked; and no
 * power, the form offering none to tick. */
export function newRoleShape(draft: { standing: Standing; repeatable: boolean }, head: string): Shape {
  const grants: Shape["grants"] = [];
  if (draft.standing === "leads") return { place: { kind: "implements", pseudonym: head }, grants };
  return { place: { kind: "declares", standing: draft.standing, repeatable: draft.repeatable }, grants };
}

/** What the editor offers for `role`, or for a new one when there is none:
 * the removal its file stands for, by its button's words, whether its
 * standing and repeatability are the person's to say, and what the box
 * that asks for several says — its holders' addresses, at the role's
 * pseudonym, or by number alone for a role whose address the catalog has
 * not made yet. */
export function roleEditorView(role: Role | null): { removal: string | null; ownShape: boolean; several: string } {
  // A role not made yet names no address: the catalog makes it of a label
  // not saved yet. Until the form asks the catalog for it, the numbering
  // alone is said.
  const several = role === null ? "a team may hold several, each at a number of its own (1, 2, …)" : `a team may hold several (${role.pseudonym}-1, ${role.pseudonym}-2, …)`;
  if (role === null) return { removal: null, ownShape: true, several };
  if (role.origin === "own") return { removal: "Delete role", ownShape: true, several };
  return { removal: role.stored ? "Reset to default" : null, ownShape: false, several };
}
