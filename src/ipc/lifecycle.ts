/**
 * The lifecycle machine's doors, as the page reaches them — stateless: each
 * call is one Rust command, and nothing here decides anything. Intents are
 * the closed set Rust names (`Intent`); the machine's own events — a
 * session appearing, a timer, a journal write — have no door here, so the
 * page cannot send them.
 *
 * The page hears the machine on ONE channel: the versioned snapshot. Its
 * commands to the data owners ride inside it, so there is no second channel
 * whose order against the first could matter.
 */
import { Channel, invoke } from "@tauri-apps/api/core";
import type { BindingFacts } from "./generated/lifecycle/BindingFacts";
import type { Claim } from "./generated/lifecycle/Claim";
import type { CommandId } from "./generated/lifecycle/CommandId";
import type { DeckFacts } from "./generated/lifecycle/DeckFacts";
import type { Dir } from "./generated/lifecycle/Dir";
import type { ExistingTeamTarget } from "./generated/lifecycle/ExistingTeamTarget";
import type { ExitReport } from "./generated/lifecycle/ExitReport";
import type { FolderChange } from "./generated/lifecycle/FolderChange";
import type { FolderUsage } from "./generated/lifecycle/FolderUsage";
import type { FolderUsageRead } from "./generated/lifecycle/FolderUsageRead";
import type { Heard } from "./generated/lifecycle/Heard";
import type { Intent } from "./generated/lifecycle/Intent";
import type { LeaseAsk } from "./generated/lifecycle/LeaseAsk";
import type { Load } from "./generated/lifecycle/Load";
import type { Location } from "./generated/lifecycle/Location";
import type { McpTeamSite } from "./generated/lifecycle/McpTeamSite";
import type { OpId } from "./generated/lifecycle/OpId";
import type { Outcome } from "./generated/lifecycle/Outcome";
import type { PermitId } from "./generated/lifecycle/PermitId";
import type { Place } from "./generated/lifecycle/Place";
import type { Preview } from "./generated/lifecycle/Preview";
import type { ProjectFolder } from "./generated/lifecycle/ProjectFolder";
import type { Reply } from "./generated/lifecycle/Reply";
import type { ResumeCandidate } from "./generated/lifecycle/ResumeCandidate";
import type { ResumeIssue } from "./generated/lifecycle/ResumeIssue";
import type { Site } from "./generated/lifecycle/Site";
import type { TeamShareCheck } from "./generated/lifecycle/TeamShareCheck";
import type { StartFacts } from "./generated/lifecycle/StartFacts";
import type { TeamId } from "./generated/lifecycle/TeamId";
import type { TeamTargetPreview } from "./generated/lifecycle/TeamTargetPreview";
import type { Revision } from "./generated/lifecycle/Revision";
import type { WorkspaceId } from "./generated/lifecycle/WorkspaceId";

/** The snapshot now, then each change — and that the machine stopped, if it
 * does. */
export async function subscribeLifecycle(onHeard: (heard: Heard) => void): Promise<void> {
  const channel = new Channel<Heard>();
  channel.onmessage = onHeard;
  await invoke("lifecycle_subscribe", { onHeard: channel });
}

/** The deck as loaded, and how it loaded, with the page's first facts
 * about its panes: the barrier comes down on it. */
export function bootHandshake(page: number, deck: DeckFacts, load: Load, starts: StartFacts, bindings?: BindingFacts): Promise<Reply> {
  return invoke<Reply>("lifecycle_boot_handshake", { page, deck, load, starts, bindings });
}

export function sendIntent(intent: Intent): Promise<Reply> {
  return invoke<Reply>("lifecycle_intent", { intent });
}

export function askLease(lease: LeaseAsk): Promise<Reply> {
  return invoke<Reply>("lifecycle_lease", { lease });
}

/** The page's facts of its panes, a whole newer set: which set the machine
 * took, its snapshot says. */
export function sendStartFacts(page: number, facts: StartFacts): Promise<void> {
  return invoke("lifecycle_start_facts", { page, facts });
}

/** A pane's process ended, as the page saw it: what the machine makes of
 * it. */
export function reportExit(report: ExitReport): Promise<Reply> {
  return invoke<Reply>("lifecycle_exit_observed", { report });
}

export function releaseLease(permit: PermitId): Promise<void> {
  return invoke("lifecycle_release", { permit });
}

/** An owner's answer to a command of the snapshot. */
export function reportApplied(page: number, id: CommandId, outcome: Outcome): Promise<void> {
  return invoke("lifecycle_applied", { page, id, outcome });
}

/** The fork step's hook call has ended — its outcome or not. */
export function reportHookEnded(op: OpId): Promise<void> {
  return invoke("lifecycle_hook_ended", { op });
}

/** A deck at this revision is on disk. */
export function reportDeckSaved(page: number, revision: Revision): Promise<void> {
  return invoke("lifecycle_deck_saved", { page, revision });
}

export function previewIntent(intent: Intent): Promise<Preview> {
  return invoke<Preview>("lifecycle_preview", { intent });
}

export function resumeOffers(workspace: WorkspaceId, team: TeamId, rows: ResumeCandidate[]): Promise<(ResumeIssue | null)[]> {
  return invoke("lifecycle_resume_offers", { workspace, team, rows });
}

export function beginDetach(id: CommandId, read: FolderUsageRead): Promise<Reply> {
  return invoke<Reply>("lifecycle_begin_detach", { id, read });
}

export function readFolderUsage(read: FolderUsageRead): Promise<FolderUsage> {
  return invoke<FolderUsage>("lifecycle_folder_usage", { read });
}

export function previewFolderChange(read: FolderUsageRead, from: ProjectFolder, path: string): Promise<FolderChange> {
  return invoke<FolderChange>("lifecycle_preview_folder_change", { read, from, path });
}

export function previewTeamTarget(read: FolderUsageRead, team: TeamId | null, target: ExistingTeamTarget): Promise<TeamTargetPreview> {
  return invoke<TeamTargetPreview>("lifecycle_preview_team_target", { read, team, target });
}

export function mcpWorktrees(read: FolderUsageRead, folders: readonly ProjectFolder[]): Promise<Dir[] | null> {
  return invoke("lifecycle_mcp_worktrees", { read, folders });
}

export function previewMcpTeam(read: FolderUsageRead, folders: readonly ProjectFolder[], directory: string): Promise<McpTeamSite> {
  return invoke<McpTeamSite>("lifecycle_preview_mcp_team", { read, folders, directory });
}

/** What holds a folder: the operations of the machine that name it. */
export function claimsOn(path: Dir): Promise<Claim[]> {
  return invoke<Claim[]>("lifecycle_claims", { path });
}

export function checkTeamShare(site: Site, shared: boolean, confirmation: string | undefined): Promise<TeamShareCheck> {
  return invoke<TeamShareCheck>("lifecycle_check_team_share", { site, shared, confirmation });
}

/** The place hint for a new worktree of a project folder, or the verdict on
 * one typed by hand. Without `folderId` there is no repository to offer a
 * place in. With `team`, the answer also names the place it would leave. */
export function locationFor(workspace: WorkspaceId, candidate: Place | null, folderId?: string, team?: TeamId): Promise<Location> {
  return invoke<Location>("lifecycle_location", {
    workspace, candidate, ...(folderId !== undefined && { folderId }), ...(team !== undefined && { team }),
  });
}
