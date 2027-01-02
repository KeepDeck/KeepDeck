import type { ModelChoice } from "@keepdeck/plugin-api";
import type { JournalEvent, JournalRecords } from "../journal";
import type { ProjectInstance } from "../projectInstance";
import type { Pane, PaneSession } from "./panes";
import type { DeckState } from "./reducer";
import type { Team, TeamLocation, TeamSource } from "./teams/model";
import type { TasksBy } from "./projectView";
import type { ArchiveWarnings, Project, ProjectPlace } from "./projects";
import type { ProjectRef } from "../projectInstance";

export type DeckAction =
  | { type: "selectProject"; id: string }
  | { type: "createProject"; project: Project; at: string }
  | { type: "addAgentPane"; id: string; pane: Pane }
  | { type: "applyProjectEdit"; project: Project }
  | { type: "rememberModel"; ref: ProjectRef; agentType: string; choice: ModelChoice | null }
  | { type: "moveProject"; id: string; place: ProjectPlace }
  /** `sealTitle` is the title the pane's journal record freezes with — what
   * its header showed, named by the dispatcher, which can see the agent
   * catalog the reducer cannot. Like `at`, minted at the dispatch boundary. */
  | { type: "closeAgent"; projectId: string; paneId: string; at: string; sealTitle?: string }
  | { type: "closeProject"; id: string; at: string }
  /** Put the project away, suspending `panes` and parking the clients
   * in `park` in the same change. */
  | { type: "archiveProject"; id: string; at: string; panes: readonly string[]; park?: readonly string[] }
  /** The archive's stop pass is done, owing `warnings`. */
  | { type: "settleArchive"; id: string; warnings: ArchiveWarnings }
  /** Bring an archived project back, and into view. */
  | { type: "restoreProject"; id: string }
  | { type: "toggleFocus"; projectId: string; paneId: string }
  | { type: "toggleMinimize"; projectId: string; paneId: string }
  | { type: "restoreSuspendedPane"; projectId: string; paneId: string }
  /** Highlight `paneId` — none, when absent. */
  | { type: "selectPane"; projectId: string; paneId?: string }
  /** Drill into a team on the stage. */
  | { type: "openTeam"; projectId: string; teamId: string }
  /** Back to the project's team cards; nothing is highlighted there. */
  | { type: "closeTeam"; projectId: string }
  | { type: "toggleDock"; projectId: string }
  | { type: "setDockTab"; projectId: string; tabId: string }
  /** The tasks whose subtasks the Tasks list folds on a project's board,
   * whole. */
  | { type: "setFoldedEpics"; projectId: string; uids: readonly string[] }
  /** What the Tasks list on a project's board is grouped by. */
  | { type: "setTasksBy"; projectId: string; by: TasksBy }
  /** The team is on screen: the latest of `recentTeams`. */
  | { type: "teamShown"; teamId: string }
  | { type: "setRecentTasks"; projectId: string; uids: readonly string[] }
  /** The status groups folded on one team's board, by its id, or in the list
   * of all, by `ALL_TEAMS`; whole. */
  | { type: "setFoldedGroups"; projectId: string; list: string; groups: readonly string[] }
  | { type: "renamePane"; projectId: string; paneId: string; name: string }
  | { type: "setPaneAutoTitle"; projectId: string; paneId: string; title: string }
  /** Settle a team's roster — its name and every member's role — as ONE
   * change, so no address is ever held twice and a rename moves nobody. */
  | {
      type: "settleRoster";
      projectId: string;
      teamId: string;
      name: string;
      members: readonly { paneId: string; role: string; roleId: string | null }[];
    }
  | { type: "identifyAssignments"; assignments: Readonly<Record<string, string | undefined>> }
  | { type: "hydrate"; state: DeckState }
  | { type: "clearPaneIdle"; projectId: string; paneId: string }
  /** Suspend exactly these panes — one, or a team's cohort — each by
   * suspendPane's own guard, in one change. */
  | { type: "suspendPanes"; projectId: string; paneIds: readonly string[]; at: string }
  /** Put a SUSPENDED pane in the project's tray — the view's half of a
   * suspend, its own transition (the marker is `suspendPanes`'s), undone by
   * `restoreSuspendedPane`. A pane that is not suspended stays where it is. */
  | { type: "moveSuspendedToTray"; projectId: string; paneId: string }
  /** Ask for exactly these panes back — one, or a team's cohort — in one
   * change, and take the woken ones off the suspended tray with it. */
  | { type: "requestPanesWake"; projectId: string; paneIds: readonly string[] }
  | { type: "failPaneWake"; projectId: string; paneId: string }
  | { type: "parkPane"; projectId: string; paneId: string; reason: "stop" | "restore" }
  | { type: "resetPaneSession"; projectId: string; paneId: string }
  | {
      type: "setPaneSession";
      projectId: string;
      paneId: string;
      session: PaneSession | null;
      transcriptPath?: string;
      at: string;
      /** The outgoing session's journal title, as for `closeAgent`. */
      sealTitle?: string;
    }
  /** The pane's agent says what its conversation runs on now. */
  | { type: "conversationRan"; paneId: string; sessionId: string; choice: ModelChoice; at: string }
  | {
      type: "setProjectPluginSlot";
      projectId: string;
      projectInstance: ProjectInstance;
      pluginId: string;
      value: unknown;
    }
  | { type: "hydrateJournal"; records: JournalRecords; recovered?: JournalEvent[]; complete?: boolean; at: string }
  | { type: "journalFlushed"; count: number }
  // The team's life — see `teams/lifecycle`. Each is the transform's
  // arguments and nothing more; the refusals live in the transform.
  | {
      type: "createTeam";
      projectId: string;
      team: Team & { location: TeamLocation };
    }
  | {
      type: "resolveTeamProvisioning";
      projectId: string;
      teamId: string;
      cwd: string;
      branch: string;
      source?: TeamSource | null;
    }
  | { type: "setTeamProvisioningError"; projectId: string; teamId: string; error: string | null }
  | { type: "renameTeam"; projectId: string; teamId: string; name: string }
  | { type: "joinTeam"; projectId: string; paneId: string; teamId: string; role: string; roleId: string | null }
  | { type: "dissolveTeam"; projectId: string; teamId: string };
