/**
 * A team's ⋯ menu — ONE line-set for the card's menu and the team crumb's,
 * so the two can never offer, order, word or refuse a line differently.
 *
 * Every line is always there. One that cannot act right now is disabled,
 * with the reason drawn under it — never dropped, so the menu does not
 * change shape under the person's hand. Whom Resume and Suspend would take
 * is the orchestrator's answer (`TeamActs`), the very one its doors act on;
 * what Add member, Disband and Retry would meet is the machine's, carried in
 * the same answer. Whether the team's shape can be the even grid, lead +
 * others, or taken back by Undo is the arrangement machine's, carried in its
 * snapshot (`TeamShape.offers`). This file only words them.
 */
import {
  createFailed,
  memberRefusal,
  type Team,
  type TeamActs,
  type Project,
} from "../domain/deck";
import type { Refusal, TeamGates } from "../domain/lifecycle";
import type { Intent } from "../ipc/generated/arrangement/Intent";
import type { Offer } from "../ipc/generated/arrangement/Offer";
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";
import type { TeamShape } from "../ipc/generated/arrangement/TeamShape";
import { changeText, SHAPE_WORDS, shapeRefusalText } from "./arrangementWords";
import type { ShapeAsk } from "./stage/afterShape";
import { refusalText } from "./lifecycleWords";
import { teamResumeOffer, teamResumeRefusalText, type TeamResumeRefusal } from "./resumeWords";
import { teamSuspendRefusalText } from "./suspendWords";

/** The lines of a team's shape: the even grid, lead + others, and Undo. */
export type ShapeMenuAction = "even-grid" | "lead-others" | "undo";

export type TeamMenuAction = "add-member" | "rename" | "change-directory" | "resume" | "suspend" | "disband" | "retry" | ShapeMenuAction;

/** Which ⋯ the lines are for. The card leads with what the team is — its
 * members, its name; the crumb is already inside the team, and leads with
 * what its agents are doing. A line of the team's shape is asked from the
 * ⋯ it is on. */
export type TeamMenuSurface = "card" | "crumb";

interface MenuLine {
  label: string;
  /** Why the line cannot act right now; null when it can. */
  refusal: string | null;
  /** A rule above the line: it starts the next group. */
  separatorBefore: boolean;
}

/** A line of a team's ⋯: one of the team's acts, or one of its shape's,
 * with what it asks the team's arrangement (`ask`). */
export type TeamMenuItem =
  | (MenuLine & { action: Exclude<TeamMenuAction, ShapeMenuAction> })
  | (MenuLine & { action: ShapeMenuAction; ask: ShapeAsk });

/** The team's shape, after its acts on either surface, in the order its
 * items were named: the even grid, lead + others, Undo. */
const SHAPE_LINES: readonly ShapeMenuAction[] = ["even-grid", "lead-others", "undo"];

/** The groups of lines each surface offers, in order: the team's acts, then
 * its shape. Retry joins the acts last, and only after a failed create — the
 * one line that depends on the team's state. */
const ORDER: Record<TeamMenuSurface, readonly (readonly TeamMenuAction[])[]> = {
  card: [["add-member", "rename", "change-directory", "resume", "suspend", "disband"], SHAPE_LINES],
  crumb: [["resume", "suspend", "add-member", "rename", "change-directory", "disband"], SHAPE_LINES],
};

/** The intent each line of a team's shape asks its arrangement. */
const SHAPE_INTENTS: Record<ShapeMenuAction, Intent> = {
  "even-grid": { kind: "evenGrid" },
  "lead-others": { kind: "leadOthers" },
  undo: { kind: "undo" },
};

/** Every word a team's menu says of its acts — those of its shape are the
 * layout's (`SHAPE_WORDS`). */
export const TEAM_MENU_WORDS = {
  label: {
    "add-member": "Add member",
    rename: "Rename",
    "change-directory": "Change working directory…",
    /** Resume with nobody to take; with someone, the line counts them. */
    resume: "Resume team",
    suspend: "Suspend team",
    disband: "Disband",
    retry: "Retry the worktree",
  } satisfies Record<Exclude<TeamMenuAction, ShapeMenuAction>, string>,
  /** Both act lines' refusal for a team with nobody on it — a fact about
   * the team, not a reason of either act. */
  noAgents: "This team has no agents.",
  /** Both act lines' refusal while a member is still on its way up or down
   * — the team's, so both say the same. */
  settling: "An agent on this team is still starting or stopping.",
  /** The ⋯ as a screen reader names it, on either surface. */
  ariaLabel: (name: string) => `Team ${name} actions`,
  /** The field its Rename line opens, on either surface. */
  renameField: "Rename team",
} as const;

function resumeLine(acts: TeamActs["resume"]): Pick<TeamMenuItem, "label" | "refusal"> {
  const offer = teamResumeOffer(acts);
  // The menu keeps the line when there is nothing to offer — refused, in
  // its own name, saying why.
  return offer !== null
    ? { label: offer, refusal: null }
    : { label: TEAM_MENU_WORDS.label.resume, refusal: resumeRefusal(acts.skip) };
}

function resumeRefusal(whys: TeamActs["resume"]["skip"]): string {
  if (whys.length === 0) return TEAM_MENU_WORDS.noAgents;
  if (whys.includes("settling")) return TEAM_MENU_WORDS.settling;
  return teamResumeRefusalText(resumeReason(whys));
}

/** Which reason a team's Resume refusal gives: one the whole team shares
 * first, then whether anybody is down at all, then why those who are
 * cannot come back. */
function resumeReason(whys: TeamActs["resume"]["skip"]): TeamResumeRefusal {
  if (whys.includes("archived")) return { kind: "archived" };
  if (whys.includes("provisioning")) return { kind: "provisioning" };
  // Down, but not something Resume can bring back: its folder is gone, it
  // runs on a server, or no installed agent can start it.
  const stuck = whys.filter((why) => why === "blocked" || why === "remote" || why === "unavailable");
  if (stuck.length === 0) return { kind: "none-stopped" };
  const gone = stuck.filter((why) => why === "blocked").length;
  return gone === stuck.length ? { kind: "folders-gone", count: gone } : { kind: "none-resumable" };
}

/** The machine's refusal of a shut gate, in its words; null for an open
 * one, or before the machine has said. */
function gateRefusal(refusal: Refusal | null | undefined): string | null {
  return refusal ? refusalText(refusal) : null;
}

/**
 * Why a member cannot be added to this team now — what the machine's gate
 * says first (it is leaving, its project is archived), then the cap. The
 * menu's line and the deck bar's door both say it, in the same words.
 */
export function addMemberRefusal(project: Pick<Project, "panes">, teamId: string, gates: TeamGates | null): string | null {
  return gateRefusal(gates?.addMember) ?? memberRefusal(project, teamId);
}

/** Why this team's next sessions cannot be sent elsewhere now. It waits for
 * the same things a new member does, and for a directory to move from. */
export function changeDirectoryRefusal(team: Pick<Team, "location">, gates: TeamGates | null): string | null {
  return gateRefusal(gates?.addMember) ?? gateRefusal(team.location.kind === "attached" ? null : { kind: "provisioning" });
}

function suspendRefusal(acts: TeamActs["suspend"]): string | null {
  if (acts.take.length > 0) return null;
  const whys = acts.skip;
  if (whys.length === 0) return TEAM_MENU_WORDS.noAgents;
  if (whys.includes("settling")) return TEAM_MENU_WORDS.settling;
  // A reason the whole team shares first, then one only some hold.
  const reason = (["provisioning", "in-flight", "busy", "remote"] as const).find((why) => whys.includes(why)) ?? "stopped";
  return teamSuspendRefusalText(reason);
}

/** The team's shape as the arrangement's snapshot says it — its offers
 * refuse every item until the machine read its shapes' file; null before
 * the snapshot is heard, or for a team it does not hold. */
export function teamShapeOf(snapshot: Snapshot | null, team: string): TeamShape | null {
  if (snapshot === null) return null;
  return snapshot.teams.find((shape) => shape.team === team) ?? null;
}

/** Why a line of the team's shape cannot act: the machine's refusal, in its
 * words; while the shape is not heard, that it is not ready. */
function offerRefusal(offer: Offer | null): string | null {
  if (offer === null) return SHAPE_WORDS.notReady;
  return offer.kind === "refused" ? shapeRefusalText(offer.refusal) : null;
}

/** A line of the team's shape: its label — Undo names what it takes back —
 * and its refusal. */
function shapeLine(
  action: ShapeMenuAction,
  shape: TeamShape | null,
): Pick<TeamMenuItem, "label" | "refusal"> {
  switch (action) {
    case "even-grid":
      return { label: SHAPE_WORDS.evenGrid, refusal: offerRefusal(shape?.offers.even ?? null) };
    case "lead-others":
      return { label: SHAPE_WORDS.leadOthers, refusal: offerRefusal(shape?.offers.leadOthers ?? null) };
    case "undo": {
      const undo = shape?.undo ?? null;
      const label = undo === null ? SHAPE_WORDS.undo : SHAPE_WORDS.undoOf(changeText(undo));
      return { label, refusal: offerRefusal(shape?.offers.undo ?? null) };
    }
  }
}

/** The lines of a team's ⋯ on `surface`, each with its refusal — none
 * for a team the orchestrator no longer holds (`acts` null). The lines of
 * its shape follow its acts, over `shape` — the arrangement's, or null
 * while it is not heard — each asking its
 * intent from `surface`. */
export function teamMenuView(
  project: Project,
  team: Pick<Team, "id" | "location">,
  acts: TeamActs | null,
  surface: TeamMenuSurface,
  shape: TeamShape | null,
): TeamMenuItem[] {
  if (!acts) return [];
  const line = (action: TeamMenuAction, separatorBefore: boolean): TeamMenuItem => {
    switch (action) {
      case "resume":
        return { action, ...resumeLine(acts.resume), separatorBefore };
      case "suspend":
        return { action, label: TEAM_MENU_WORDS.label.suspend, refusal: suspendRefusal(acts.suspend), separatorBefore };
      case "add-member":
        return { action, label: TEAM_MENU_WORDS.label[action], refusal: addMemberRefusal(project, team.id, acts.gates), separatorBefore };
      case "change-directory":
        return { action, label: TEAM_MENU_WORDS.label[action], refusal: changeDirectoryRefusal(team, acts.gates), separatorBefore };
      case "disband":
        return { action, label: TEAM_MENU_WORDS.label[action], refusal: gateRefusal(acts.gates?.close), separatorBefore };
      case "retry":
        return { action, label: TEAM_MENU_WORDS.label[action], refusal: gateRefusal(acts.gates?.retry), separatorBefore };
      case "rename":
        return { action, label: TEAM_MENU_WORDS.label[action], refusal: null, separatorBefore };
      case "even-grid":
      case "lead-others":
      case "undo":
        return { action, ...shapeLine(action, shape), separatorBefore, ask: { intent: SHAPE_INTENTS[action], asker: surface } };
    }
  };
  const [teamActs, ...rest] = ORDER[surface];
  const groups = createFailed(team.location) ? [[...teamActs, "retry" as const], ...rest] : ORDER[surface];
  return groups.flatMap((group, g) => group.map((action, i) => line(action, g > 0 && i === 0)));
}
