/**
 * The pane model: what a pane IS, and the id it is minted with.
 *
 * The questions asked ABOUT a pane live next door — [`./lifecycle`] answers
 * what it may do right now, [`./collection`] works on a workspace's list of
 * them, and [`./factories`] builds them; [`./index`] re-exports all four so
 * consumers keep importing panes as one thing.
 *
 * Separate from that barrel on purpose. The model used to live IN it, which
 * made every sibling that needed `Pane` — or worse, `paneId`, a value — import
 * from the barrel that re-exports those very siblings. A real ESM cycle,
 * survived only because `paneId` is a hoisted function declaration: turn it
 * into a const arrow and the import order decides whether the app boots.
 */
import type { ModelChoice } from "@keepdeck/plugin-api";
import type { AgentType, ResumeOrigin } from "../../agents";

/** The agent session a pane is bound to — the resume key ([F7]/[F8]). Bound at
 * save time while the pane is alive (spawn-diff over the agent's own store),
 * consumed at revive time to build the native resume args. */
export interface PaneSession {
  /** The agent's own session id (claude uuid / codex uuid / opencode id). */
  id: string;
  /** ISO instant this session was first bound to the pane (diagnostics). A
   * re-report of the SAME id keeps the original; only a different id restamps. */
  boundAt: string;
}

/** Runtime state of a pane without a PTY. Every saved pane starts parked. */
export type PaneIdle =
  /** On its way up: the revive sweep wakes it as soon as it can ([F7]).
   * `origin` identifies the requester. `from` is the state this wake started in, carried
   * whole so a wake that FAILS can put the pane back exactly where it was;
   * absent when the pane rose from a restore. Runtime-only. */
  | { reason: "waking"; origin: ResumeOrigin; from?: PaneStopped }
  | PaneStopped;

/**
 * The half of [`PaneIdle`] that STAYS down: no process, and nothing bringing
 * the pane back but an explicit gesture. Named because a wake carries the
 * state it rose from ([`PaneIdle`]'s `from`) and must be able to restore it
 * verbatim — decoding it from a flag is how a reason the user never chose
 * gets written back as one they did.
 */
export type PaneStopped =
  /** Waiting for an explicit start, including after a cold launch. */
  | { reason: "parked" }
  /** Paused for this session. The card shows the time the pause began. */
  | { reason: "suspended"; at: string };

/** A pane's worktree create captured as intent: everything needed to (re)issue
 * the `worktree_create` call, and nothing about how the last attempt went.
 * Kept on the pane while the create runs in the background — and after a
 * failure, so Retry re-issues exactly this. What a document stores of a
 * provisioning pane, verbatim.
 *
 * The workspace's name used to be stored here and is read live now, so a
 * document saved mid-create loses its in-flight card to an OLDER build: that
 * reader required the name and drops the intent without it. Accepted rather
 * than versioned — an unfinished create was never that build's to finish,
 * and the pane comes back plain rather than not at all. */
export interface WorktreeIntent {
  /** The repository (the workspace cwd) the worktree is created in. */
  repo: string;
  /** Where the worktree goes — resolved before the pane was ever built (the
   * agent dialog's accepted suggestion, or a fork's target) and used
   * verbatim. Required: backend-assigned placement went with the create-time
   * agent batch, so an intent that cannot name its directory is not one. */
  path: string;
  /** Explicit branch to create; auto-named on the Rust side when absent. */
  branch?: string;
  /** The picked base branch the new branch forks from; absent = the repo HEAD
   * at create time. Part of the intent so Retry — and an interrupted create
   * restored after a restart — recreates from the same base, not a moved HEAD. */
  base?: string;
  /** The pane's position among the workspace's agents when the dialog opened
   * — the number in the auto branch name `kd/<workspace>/<index>`. A recorded
   * decision, kept so a Retry lands on the same number. The workspace's NAME
   * is the other input and is deliberately not here: it is read live when the
   * create is issued, so a rename between a failure and its Retry names the
   * branch after what the workspace is called now, not what a card remembered. */
  index: number;
}

/**
 * The one placement a pane still carries of its OWN: the agent runs against
 * a REMOTE native-server endpoint — the local terminal is a thin client
 * attached to a server on a VPS. A local directory would be meaningless to
 * it, so none is carried; the thin client runs in the pane's team's
 * directory like any other member. Fixed at creation from the spawn
 * dialog's "Where: Remote" choice and persisted: a revive reconnects the
 * client to the same endpoint.
 *
 * Where a pane RUNS is not here any more. A directory — a worktree the deck
 * created, an existing folder, the workspace root, or a create still in
 * flight — is a TEAM's ([`TeamLocation`]), and a pane runs where its team
 * runs. Three placements used to sit beside this one on the pane, and the
 * app answered "which directory" twice, once per owner; now it answers once.
 */
export type PaneLocation = { kind: "remote"; endpoint: string };

/** The endpoint a remote pane runs against, or null for a local pane — the
 * one question a pane's own placement still answers. */
export function remoteEndpointOf(pane: Pick<Pane, "location">): string | null {
  return pane.location?.endpoint ?? null;
}

/** One agent pane in the grid. Each pane runs its own agent type; the display
 * title comes from `name` / the auto title / the derived "Agent N". */
export interface Pane {
  /** Frozen local start, also for the client of a remote process. */
  start?:
    | { kind: "fixed"; cwd: string; branch?: string }
    | { kind: "pending" }
    | { kind: "unresolved"; original: { agent: string; sessionId: string; cwd: string; branch?: string } };
  id: string;
  /** The coding agent this pane runs — per pane, NOT tied to the workspace.
   * Always there: a pane stored before the field existed is given the agent
   * it ran when the deck file is read (the v14 migration). */
  agentType: AgentType;
  /** The pane's own placement — a remote endpoint, see [`PaneLocation`].
   * Absent means local: the pane runs in its team's directory, sparse like
   * every other field here. */
  location?: PaneLocation;
  /** The agent runs with its permission prompts disabled (YOLO mode). Fixed
   * at creation from the dialog/form choice and persisted: a revive or resume
   * must come back in the mode the user created the pane with. */
  yolo?: boolean;
  /** The model it begins each new conversation with. Fixed at creation and
   * persisted. Absent, the agent uses its own; a remote pane never has one. */
  modelChoice?: ModelChoice;
  /** User-set display name; overrides everything ([F11] manual rename). */
  name?: string;
  /** Auto title from the terminal (OSC 0/1/2), shown when there's no manual
   * `name`; falls back to the derived "Agent N" ([F11] auto-naming). */
  autoTitle?: string;
  /** Cleared when the pane wakes. The conversation binding survives a restart. */
  idle?: PaneIdle;
  /** The recorded agent session this pane resumes on revive ([F7]/[F8]). */
  session?: PaneSession;
  /** Which team this agent belongs to, and under what role. Every agent is on
   * a team — the workspace's root team when it runs in the workspace's own
   * folder — so there is no pane without one: a deck that holds one is
   * damaged. Durable: a team describes a piece of work in progress, and a
   * deck restored tomorrow comes back with the same one. */
  team: PaneTeam;
  /** Persisted keys this build doesn't know (written by a newer revision) —
   * carried verbatim so a save round-trip never strips them. */
  extras?: Record<string, unknown>;
}

/**
 * A pane's place in a team.
 *
 * `teamId` names the team — the workspace's [`Team`] object — so the team's
 * NAME is not written here: a name is an address people type, and keeping a
 * copy on every member is how renaming a team came to mean rewriting each of
 * them. `role` is an ADDRESS too, not a job title: it is how teammates name
 * each other ("ask impl-1"), which is why it has to be unique inside its team
 * and why `lead` is simply the role the lead happens to hold rather than a
 * separate flag. One team per pane, because two would make "who is the lead
 * here" a question with more than one answer — structurally now, since a pane
 * has one field to hold one id.
 *
 * `roleId` names the role on the place when it is not the one the address
 * spells: a role that implements a built-in's pseudonym sits at that one's
 * address — the head's is always `lead`, held by one of the user's own
 * (`chief`), and `deep-reviewer` sits at `reviewer-2`. Null for every other
 * place — and for every place a deck written before it held. Required here,
 * sparse on disk: a member made from parts that forgot it would sit as the
 * built-in role its address spells, with that role's powers.
 */
export interface PaneTeam {
  /** Issued by lifecycle for this assignment. Older decks receive it at boot. */
  assignmentUuid?: string;
  teamId: string;
  role: string;
  roleId: string | null;
}
