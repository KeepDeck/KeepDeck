import type { ModelChoice } from "@keepdeck/plugin-api";
import { startingYolo, type AgentType } from "./agents";
import type { SessionHandle } from "../journal";
import type { LinkedKey, PreviousTeamTarget, TreeSource } from "../lifecycle";
import type { CheckedTeamTarget } from "../../ipc/generated/lifecycle/CheckedTeamTarget";
import type { LocationUser } from "../../ipc/generated/lifecycle/LocationUser";

/** Backend probe of a candidate worktree path (mirrors the Rust `PathProbe`). */
export interface PathProbe {
  /** Whether the path exists on disk. */
  exists: boolean;
  /** Whether it's a git work tree an agent could attach to. */
  isWorktree: boolean;
  /** Whether an existing non-worktree dir is empty — a worktree can be created
   * into an empty dir, but not into a non-empty one. */
  empty: boolean;
  /** The branch checked out there, when it's a worktree on a branch. */
  branch: string | null;
}

/** Whether the base-branch input can seed a new worktree: empty defers to the
 * repo HEAD (today's default), a known local branch is picked verbatim, and
 * anything else is a typo to catch IN the dialog — not a failed card after it
 * closed. A `null` list (branch listing unavailable) validates everything:
 * degrading to free text beats blocking the dialog on a dead IPC. Pure. */
export function isKnownBaseBranch(
  input: string,
  branches: string[] | null,
): boolean {
  const name = input.trim();
  if (!name || branches === null) return true;
  return branches.includes(name);
}

/** Where a team starts its sessions, chosen in the agent dialog: a project folder,
 * one of its repository's worktrees, a folder from the system's dialog, or a
 * new worktree. */
export type AgentLocation =
  | { kind: "main"; folderId: string }
  | { kind: "existing"; folderId: string; path: string; registration: LinkedKey }
  /** As the lifecycle checked it: what was shown is what is sent. It may name
   * a folder to add to the project with the team. */
  | { kind: "checked"; checked: CheckedTeamTarget; users: LocationUser[] }
  | {
      kind: "new";
      path: string;
      branch: string;
      /** The local branch the new one forks from. Absent = the repository's
       * HEAD at create time. */
      baseBranch?: string;
      /** What the lifecycle gave with this place: the folder it is made from. */
      source: TreeSource;
      /** The place a standing team leaves, read with this one. */
      previous?: PreviousTeamTarget;
    };

/** The dialog's "Start from" choice: a fresh conversation, or an existing
 * session of the SELECTED agent continued in place (resume) or copied into
 * a new one (fork) ([F8] spawn-time continuation). */
export type SessionStartMode = "new" | "resume" | "fork";

/** Whether Create is allowed for the "Start from" choice. New sessions
 * always pass; continuing needs a picked session, and resume additionally a
 * resumable one. Pure. */
export function canStartFromSession(
  mode: SessionStartMode,
  picked: boolean,
  resumable: boolean,
): boolean {
  if (mode === "new") return true;
  if (!picked) return false;
  return mode === "fork" || resumable;
}

/** One row of the dialog's session picker: the handle the flows consume
 * plus what the row renders. */
export interface SessionPickRow {
  handle: SessionHandle;
  /** Store mtime (ms) — the row's recency stamp. */
  mtime: number;
  /** Whether the session ran in YOLO, when KeepDeck ran it; undefined for
   * a session only the agent's own store knows. A row of its own, not the
   * handle's sparse `yolo`, whose absence means "ran without" on a journal
   * record and "never heard of" on a search hit. */
  ranYolo?: boolean;
}

/** Where the dialog's YOLO toggle stands until the person flips it. With a
 * session picked to continue, it stands as that session ran. Starting fresh,
 * with nothing picked yet, or on a session KeepDeck never ran, it stands at
 * the global preference ([`startingYolo`]). */
export function dialogStartingYolo(
  globalDefault: boolean,
  mode: SessionStartMode,
  pick: SessionPickRow | null,
): boolean {
  return startingYolo(globalDefault, mode === "new" ? undefined : pick?.ranYolo);
}

/** What the agent dialog returns — for a new team, or for one new member. */
export interface AgentDialogResult {
  /** The agent picked — null only for a new team opened while no agent is
   * installed: a team is a name and a directory and needs none. A member
   * always has one (its Create waits for the catalog). */
  agentType: AgentType | null;
  /** Optional custom display name; blank falls back to the derived title. */
  name: string;
  /** Where the team starts. Never set for a member. */
  location?: AgentLocation;
  /** Run with permission prompts disabled — only ever true for an agent
   * whose plugin declares YOLO support (the dialog gates the toggle). */
  yolo: boolean;
  /** When set, the pane's agent runs against a REMOTE native-server endpoint
   * (a local thin-client attached to a server on a VPS). Only ever set for an
   * agent whose plugin declares remote support (the dialog gates the option),
   * and only for a fresh session — remote resume/fork is a later step. */
  remoteEndpoint?: string;
  /** The model a fresh local member starts on; null = picked to go by its
   * CLI's own settings. Absent = no model was asked about. */
  modelChoice?: ModelChoice | null;
  /** Continue an existing session instead of starting fresh: resume runs it
   * in its recorded cwd, fork copies it into the team's directory. Absent = a fresh conversation. */
  session?: { mode: "resume" | "fork"; handle: SessionHandle };
  /** The name of the team this agent starts — set only by the "+ Team"
   * door, where the agent is the team's first. Absent for a member joining
   * a team that exists, and for a continuation. */
  teamName?: string;
  /** The role — the address teammates use — the agent takes on its team,
   * picked in the dialog and minted free against the team's roster, for a
   * continuation as for a fresh start. Absent only for "+ Team", which
   * lands no agent. */
  role?: string;
}

/**
 * What the dialog is opened FOR: a new team — a name and a directory, no
 * agent yet — a standing team's next directory (`team-place`), or a member joining a team that exists, in that team's
 * directory, so the dialog has no location to ask about. `cwd` is the
 * team's directory, or null while its create is still out: a continuation
 * needs a directory to resume in or fork into, so none is offered then.
 */
export type AgentDialogTarget =
  | { kind: "new-team"; suggestedName: string }
  | { kind: "team-place"; teamId: string; teamName: string }
  | { kind: "member"; teamId: string; teamName: string; cwd: string | null };
