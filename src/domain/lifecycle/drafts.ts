/**
 * What the page drafts for the deck when it asks the lifecycle for a new
 * workspace, team or pane: everything the person chose, and nothing the
 * machine mints — the ids are the machine's. A draft travels through the
 * machine untouched (its journal keeps it opaque) and comes back in the
 * command that writes it, read here, field by field, the way every
 * persisted shape is read.
 */
import type { ModelChoice } from "@keepdeck/plugin-api";
import { modelChoiceOf } from "../agents";
import { isObjectLike, isOneOf } from "../json";
import type { PaneLocation } from "../deck";

export interface WorkspaceDraft {
  name: string;
  cwd: string;
  worktreeBaseDir: string | null;
}

export interface TeamDraft {
  name: string;
}

export interface PaneDraft {
  agentType: string;
  /** Its role on the team it lands on, as asked — the role rule admits it. */
  role: string;
  name?: string;
  yolo?: boolean;
  /** The model it begins its conversations with; none leaves it to the
   * agent. A remote pane has none: its server chooses. */
  modelChoice?: ModelChoice;
  location?: PaneLocation;
  /** The recorded conversation it resumes, if any — one pane at a time may. */
  session?: { id: string };
}

/** A new agent as the person shaped it, before the role it takes on its
 * team and the session it may continue — both are the landing's. */
export type AgentDraft = Omit<PaneDraft, "role" | "session">;

/** Who asked for a member: the person (`user`) — a dialog, a plugin, the
 * voice — or an agent. The code a door names its caller by (the wire's
 * `Asker["kind"]`, held equal to it by the app's contract test: the domain
 * reads no wire). */
export type MemberAsker = "user" | "agent";

/** How a member lands, beyond its row: who asked for it, and — for a fork
 * only — the member of its team it stands right after: the one holding the
 * conversation it forks. It rides the member's draft through the machine's
 * journal to the step that seats it, and is never written on the pane. */
export interface MemberLanding {
  asker: MemberAsker;
  after?: string;
}

/** The member a door asks the machine for: the pane's row, and its landing. */
export type MemberDraft = PaneDraft & { landing: MemberLanding };

/**
 * The member a door asks the machine for — what lands on the pane as it is,
 * who asked for it, and the member it stands after, when one is given.
 * Producers hand on what they know (a name as typed, a YOLO that may be an
 * explicit false); this is where it is written the way a pane is kept:
 * trimmed, a blank name none, YOLO only when on, a model only for a
 * conversation it begins on this machine.
 */
export function memberDraft(agent: AgentDraft, role: string, asker: MemberAsker, session?: string, after?: string): MemberDraft {
  const name = agent.name?.trim();
  return {
    agentType: agent.agentType,
    role,
    ...(name && { name }),
    ...(agent.yolo && { yolo: true }),
    ...(agent.modelChoice && !agent.location && session === undefined && { modelChoice: agent.modelChoice }),
    ...(agent.location && { location: agent.location }),
    ...(session !== undefined && { session: { id: session } }),
    landing: { asker, ...(after !== undefined && { after }) },
  };
}

const text = (value: unknown): value is string => typeof value === "string";

export function workspaceDraftOf(value: unknown): WorkspaceDraft | null {
  if (!isObjectLike(value) || !text(value.name) || !text(value.cwd)) return null;
  const base = value.worktreeBaseDir;
  if (base !== null && !text(base)) return null;
  return { name: value.name, cwd: value.cwd, worktreeBaseDir: base };
}

export function teamDraftOf(value: unknown): TeamDraft | null {
  return isObjectLike(value) && text(value.name) ? { name: value.name } : null;
}

function locationOf(value: unknown): PaneLocation | null {
  if (!isObjectLike(value) || !isOneOf(["remote"], value.kind) || !text(value.endpoint)) return null;
  return { kind: value.kind, endpoint: value.endpoint };
}

export function paneDraftOf(value: unknown): PaneDraft | null {
  if (!isObjectLike(value) || !text(value.agentType) || !text(value.role)) return null;
  const draft: PaneDraft = { agentType: value.agentType, role: value.role };
  if (value.name !== undefined) {
    if (!text(value.name)) return null;
    draft.name = value.name;
  }
  if (value.yolo !== undefined) {
    if (typeof value.yolo !== "boolean") return null;
    draft.yolo = value.yolo;
  }
  if (value.location !== undefined) {
    const location = locationOf(value.location);
    if (!location) return null;
    draft.location = location;
  }
  if (value.modelChoice !== undefined) {
    const choice = modelChoiceOf(value.modelChoice);
    if (!choice) return null;
    if (!draft.location) draft.modelChoice = choice;
  }
  if (value.session !== undefined) {
    if (!isObjectLike(value.session) || !text(value.session.id)) return null;
    draft.session = { id: value.session.id };
  }
  return draft;
}
