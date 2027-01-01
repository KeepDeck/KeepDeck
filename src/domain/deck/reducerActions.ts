import type { ModelChoice } from "@keepdeck/plugin-api";
import type { JournalEvent, JournalRecords } from "../journal";
import type { WorkspaceInstance } from "../workspaceInstance";
import type { Pane, PaneSession } from "./panes";
import type { DeckState } from "./reducer";
import type { Team, TeamLocation, TeamSource } from "./teams/model";
import type { TasksBy } from "./workspaceView";
import type { ArchiveWarnings, Workspace, WorkspacePlace } from "./workspaces";
import type { WorkspaceRef } from "../workspaceInstance";

export type DeckAction =
  | { type: "selectWorkspace"; id: string }
  | { type: "createWorkspace"; workspace: Workspace; at: string }
  | { type: "addAgentPane"; id: string; pane: Pane }
  | { type: "applyWorkspaceEdit"; workspace: Workspace }
  | { type: "rememberModel"; ref: WorkspaceRef; agentType: string; choice: ModelChoice | null }
  | { type: "moveWorkspace"; id: string; place: WorkspacePlace }
  /** `sealTitle` is the title the pane's journal record freezes with — what
   * its header showed, named by the dispatcher, which can see the agent
   * catalog the reducer cannot. Like `at`, minted at the dispatch boundary. */
  | { type: "closeAgent"; wsId: string; paneId: string; at: string; sealTitle?: string }
  | { type: "closeWorkspace"; id: string; at: string }
  /** Put the workspace away, suspending `panes` and parking the clients
   * in `park` in the same change. */
  | { type: "archiveWorkspace"; id: string; at: string; panes: readonly string[]; park?: readonly string[] }
  /** The archive's stop pass is done, owing `warnings`. */
  | { type: "settleArchive"; id: string; warnings: ArchiveWarnings }
  /** Bring an archived workspace back, and into view. */
  | { type: "restoreWorkspace"; id: string }
  | { type: "toggleFocus"; wsId: string; paneId: string }
  | { type: "toggleMinimize"; wsId: string; paneId: string }
  | { type: "restoreSuspendedPane"; wsId: string; paneId: string }
  /** Highlight `paneId` — none, when absent. */
  | { type: "selectPane"; wsId: string; paneId?: string }
  /** Drill into a team on the stage. */
  | { type: "openTeam"; wsId: string; teamId: string }
  /** Back to the workspace's team cards; nothing is highlighted there. */
  | { type: "closeTeam"; wsId: string }
  | { type: "toggleDock"; wsId: string }
  | { type: "setDockTab"; wsId: string; tabId: string }
  /** The tasks whose subtasks the Tasks list folds on a workspace's board,
   * whole. */
  | { type: "setFoldedEpics"; wsId: string; uids: readonly string[] }
  /** What the Tasks list on a workspace's board is grouped by. */
  | { type: "setTasksBy"; wsId: string; by: TasksBy }
  /** The team is on screen: the latest of `recentTeams`. */
  | { type: "teamShown"; teamId: string }
  | { type: "setRecentTasks"; wsId: string; uids: readonly string[] }
  /** The status groups folded on one team's board, by its id, or in the list
   * of all, by `ALL_TEAMS`; whole. */
  | { type: "setFoldedGroups"; wsId: string; list: string; groups: readonly string[] }
  | { type: "renamePane"; wsId: string; paneId: string; name: string }
  | { type: "setPaneAutoTitle"; wsId: string; paneId: string; title: string }
  /** Settle a team's roster — its name and every member's role — as ONE
   * change, so no address is ever held twice and a rename moves nobody. */
  | {
      type: "settleRoster";
      wsId: string;
      teamId: string;
      name: string;
      members: readonly { paneId: string; role: string; roleId: string | null }[];
    }
  | { type: "identifyAssignments"; assignments: Readonly<Record<string, string | undefined>> }
  | { type: "hydrate"; state: DeckState }
  | { type: "clearPaneIdle"; wsId: string; paneId: string }
  /** Suspend exactly these panes — one, or a team's cohort — each by
   * suspendPane's own guard, in one change. */
  | { type: "suspendPanes"; wsId: string; paneIds: readonly string[]; at: string }
  /** Put a SUSPENDED pane in the workspace's tray — the view's half of a
   * suspend, its own transition (the marker is `suspendPanes`'s), undone by
   * `restoreSuspendedPane`. A pane that is not suspended stays where it is. */
  | { type: "moveSuspendedToTray"; wsId: string; paneId: string }
  /** Ask for exactly these panes back — one, or a team's cohort — in one
   * change, and take the woken ones off the suspended tray with it. */
  | { type: "requestPanesWake"; wsId: string; paneIds: readonly string[] }
  | { type: "failPaneWake"; wsId: string; paneId: string }
  | { type: "parkPane"; wsId: string; paneId: string; reason: "stop" | "restore" }
  | { type: "resetPaneSession"; wsId: string; paneId: string }
  | {
      type: "setPaneSession";
      wsId: string;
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
      type: "setWorkspacePluginSlot";
      wsId: string;
      workspaceInstance: WorkspaceInstance;
      pluginId: string;
      value: unknown;
    }
  | { type: "hydrateJournal"; records: JournalRecords; recovered?: JournalEvent[]; complete?: boolean; at: string }
  | { type: "journalFlushed"; count: number }
  // The team's life — see `teams/lifecycle`. Each is the transform's
  // arguments and nothing more; the refusals live in the transform.
  | {
      type: "createTeam";
      wsId: string;
      team: Team & { location: TeamLocation };
    }
  | {
      type: "resolveTeamProvisioning";
      wsId: string;
      teamId: string;
      cwd: string;
      branch: string;
      source?: TeamSource | null;
    }
  | { type: "setTeamProvisioningError"; wsId: string; teamId: string; error: string | null }
  | { type: "renameTeam"; wsId: string; teamId: string; name: string }
  | { type: "joinTeam"; wsId: string; paneId: string; teamId: string; role: string; roleId: string | null }
  | { type: "dissolveTeam"; wsId: string; teamId: string };
