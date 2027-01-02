import { useMemo } from "react";
import type { AgentInfo, AgentRestartMode } from "../domain/agents";
import type { SpawnPlan } from "../app/spawnSpecs";
import type { AgentRunView, FailedPlan } from "../app/agentOrchestrator";
import {
  paneDisplayTitle,
  paneExecutionCwd,
  idleReadsAsStopped,
  paneIsStuck,
  paneResumeSessionId,
  type AgentLifecycle,
  type GitPosition,
  type Pane,
  type TeamActs,
  type Project,
  type ProjectView,
  paneBody,
  paneProvisioning,
  stagePanes,
  visibleProjects,
} from "../domain/deck";
import type { MarkOf } from "../presentation/agentMark";
import { teamNamesIn, teamOf } from "../domain/mail";
import { Button } from "../ui/Button";
import { gitBadge } from "../ui/gitBadge";
import { AgentPane, type UnavailableAgent } from "./agent/AgentPane";
import { Corner } from "./deck/Corner";
import { Divider } from "./deck/Divider";
import { DropPreview, MoveChip } from "./deck/DropPreview";
import { GestureLabels } from "./deck/GestureLabels";
import { MinimizedTray, type MinimizedTrayEntry } from "./deck/MinimizedTray";
import { TeamCards } from "./deck/TeamCards";
import { TRAY_LABELS, trayChips, trayEntryLabel, trayRuns, type TrayRun } from "../presentation/trayView";
import { teamShapeOf } from "../presentation/teamMenuView";
import type { JournalRecords, SessionHandle } from "../domain/journal";
import type { BrowserSharedSeam } from "../app/useSessionsBrowser";
import { PROJECT_SETUP_WORDS, stageContent } from "../presentation/stageView";
import { BAR_WORDS } from "../presentation/barView";
import { paneStartView } from "../presentation/sessionStartView";
import type { ShapeAsk } from "../presentation/stage/afterShape";
import { aloneOnGrid, type StageFrame } from "../presentation/stage/frameKey";
import { dropPreview } from "../presentation/stage/dropZones";
import { minimizeRefusal } from "../presentation/stage/minimize";
import { onShownLoan, visiblePanes } from "../presentation/stage/onStage";
import { boundaryStyle, cornerPlaces, dividerStyle, OFF_GRID, placesOf } from "../presentation/stage/stageCss";
import { CORNER_WORDS, DIVIDER_WORDS } from "../presentation/arrangementWords";
import { useRuntimePart } from "../app/runtimeContext";
import { useHeldBoard } from "../app/tasks/useHeldBoard";
import { useWindowFocused } from "../app/useWindowFocused";
import { useDividerDrag } from "../app/useDividerDrag";
import { useHeaderMove } from "../app/useHeaderMove";
import { paneTasksOf } from "../presentation/tasks/paneTaskView";
import { paneYoloStart } from "../presentation/paneYolo";
import { TeamSessions } from "./deck/TeamSessions";
import type { IntentOutcome } from "../domain/lifecycle";
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";
import type { RestartTarget } from "../ipc/generated/lifecycle/RestartTarget";
import type { RunId } from "../ipc/generated/lifecycle/RunId";

/** A pane of a project's `panes` by the name its header gives it; one
 * that is none of them by its id. Titles number by the pane's ORIGINAL
 * position, so minimizing one doesn't renumber the rest ("Claude 3" stays
 * "Claude 3"). */
const nameIn =
  (panes: readonly Pane[], agents: AgentInfo[]) =>
  (paneId: string): string => {
    const at = panes.findIndex((pane) => pane.id === paneId);
    return at < 0 ? paneId : paneDisplayTitle(panes[at], at, agents);
  };

interface DeckStageProps {
  projects: Project[];
  activeId: string;
  /** Per-project view state — read for each project's maximized pane and
   * its minimized set. */
  viewByProject: Record<string, ProjectView>;
  /** The frame each project's open team is laid in, as its view shows it —
   * the arrangement's, in before the deck it is for was written; null at the
   * cards level, or while it is not in. */
  frameOf(project: Project, view: ProjectView | undefined): StageFrame | null;
  /** The active project's highlighted pane (pane ids are app-unique). */
  selectedPaneId: string | null;
  /** Whether a terminal may receive keyboard focus above global UI surfaces. */
  keyboardFocusEnabled: boolean;
  /** Agent catalog, for pane commands and derived titles. */
  agents: AgentInfo[];
  /** The catalog reflects the booted plugin system — only then can a pane's
   * agent be judged missing (before boot, EVERY id is absent from it). */
  agentsReady: boolean;
  /** agentId → gate reason for agents whose plugin is enabled but
   * `unavailable` (CLI not installed) — lets the pane card tell "install the
   * CLI" apart from "no plugin provides this agent". */
  unavailableAgentReasons: ReadonlyMap<string, string>;
  /** What each agent's dot shows. */
  markOf: MarkOf;
  /** Where a pane's agent stands now; null for one the machine does not
   * show. */
  reachOf(paneId: string): AgentLifecycle | null;
  /** Runtime git HEAD observations, keyed by pane execution cwd. */
  gitHeads: ReadonlyMap<string, GitPosition>;
  /** The session journal's folded records — an empty team's sessions. */
  journal: JournalRecords;
  /** Continue a recorded session onto an empty team, under the role picked
   * there — resumed, or forked into the team's directory. */
  onContinueSession(
    projectId: string,
    teamId: string,
    mode: "resume" | "fork",
    record: SessionHandle,
    role: string,
  ): void;
  /** The browser seam's shared half (keyed enrichment + freshness +
   * transcript dispatch) — one instance app-wide; each browser builds its
   * own folder-scoped engines on top of it. */
  browserShared: BrowserSharedSeam;
  onSelectPane(projectId: string, paneId: string): void;
  onToggleFocus(projectId: string, paneId: string): void;
  /** Minimize a pane out of the grid — its header's control and its menu's
   * line alike; the way back is a show. */
  onMinimize(projectId: string, paneId: string): void;
  /** Keep a pane on loan to its grid's maximize on the stage — its
   * header's offer. */
  onKeep(projectId: string, paneId: string): void;
  /** Show a pane to the person — a tray chip's one act, whatever put the
   * pane on the shelf. It is not resumed. */
  onShowPane(projectId: string, paneId: string): void;
  /** Ask to close a pane; `label` is its display title for the confirm. */
  onCloseAgent(projectId: string, paneId: string, label: string): void;
  onRenamePane(projectId: string, paneId: string, name: string): void;
  /** Drill into a team from its card — the stage's level moves. */
  onEnterTeam(projectId: string, teamId: string): void;
  /** Open a team's board, from its card's line. */
  onOpenTeamBoard(projectId: string, teamId: string): void;
  /** Open a task of a project, from its agent's pane. */
  onOpenTask(projectId: string, taskId: string): void;
  /** The bar's New team action for the active project. */
  onAddTeam: (() => void) | null;
  onOpenProjectSettings(projectId: string): void;
  /** Put another agent on a team, from its card's menu. */
  onAddTeamMember(projectId: string, teamId: string): void;
  onRenameTeam(projectId: string, teamId: string, name: string): void;
  onChangeTeamDirectory(projectId: string, teamId: string): void;
  /** Ask to disband a team — the close flow's own question. */
  onDisbandTeam(projectId: string, teamId: string): void;
  /** Whom a team's Suspend and Resume would take right now — the
   * orchestrator's answer, which its menu offers. */
  teamActsOf(projectId: string, teamId: string): TeamActs | null;
  /** Ask a team's stopped agents back. */
  onResumeTeam(projectId: string, teamId: string): void;
  /** Ask to stop a team's running agents — through its confirm. */
  onSuspendTeam(projectId: string, teamId: string): void;
  /** The arrangement's last snapshot — each team's shape, which a card's
   * menu offers the shape's lines by — or null before the first. */
  arrangement: Snapshot | null;
  /** Ask a team's arrangement what a line of its card's shape asks. */
  onShapeTeam(projectId: string, teamId: string, ask: ShapeAsk): void;
  /** A rename started on one of the project's team cards. */
  onRenameTeamStart(projectId: string): void;
  /** Terminal title changed (OSC) — feeds auto-naming ([F11]). */
  onPaneTitle(projectId: string, paneId: string, title: string): void;
  /** Idle panes blocked from waking: paneId → the missing directory
   * ([F7] restore reconcile). */
  idleBlocked: Record<string, string>;
  /** Panes whose user-requested resume could not be prepared: paneId → why.
   * They stayed stopped; their cards explain instead of coming up as a
   * different conversation. */
  wakeFailed: Record<string, string>;
  paneActions: AgentRunView["paneActions"];
  /** Panes whose refused resume holds a LIVE outside session: paneId → the
   * note their cards offer a choice on (fork a copy, leave it). The binding
   * is intact; nothing was erased. */
  occupiedPanes: Record<
    string,
    { registry: "live" | "unknown"; name: string | null; run: RunId }
  >;
  /** Fork the occupied card's live session — the member dialog, the session
   * picked, the role to choose. */
  onForkOccupied(projectId: string, paneId: string): void;
  /** Panes waiting on a continuation to paint: paneId → when the wait began
   * and whether it has already outlasted a healthy start. */
  startupPanes: Record<string, { since: number; slow: boolean }>;
  /** Fork the session of a pane whose start has gone quiet — the member
   * dialog, the session picked, nothing killed. */
  onForkStalled(projectId: string, paneId: string): void;
  /** Stop offering the occupied choice (pane stays visible and bound) — the
   * offer of attempt `run`, the one the card showed. */
  onDismissOccupied(paneId: string, run: RunId): void;
  /** Spawn plan per live pane — args + env carrying its session identity
   * ([F7]/[F8] v2: assigned id or armed reporter, resume recipe). */
  specByPane: Record<string, SpawnPlan>;
  /** Panes whose spawn plan failed to build, as the machine holds them —
   *  the deck shows them an error tile (with retry) instead of "Waking
   *  up…": paneId → the attempt the retry names. */
  failedPanes: Record<string, FailedPlan>;
  onStartFresh(projectId: string, paneId: string): void;
  onStopAgent(project: Project, paneId: string): void;
  /** Wake a suspended or parked pane from its idle card. */
  onResumeAgent(projectId: string, paneId: string): void;
  /** Re-issue a failed pane's worktree create (the failed card's Retry). */
  /** Re-issue the failed create behind a card — the TEAM's card. */
  onRetryProvision(projectId: string, teamId: string): void;
  /** A pane's PTY exited (the resume-failure detector lives upstream). */
  onAgentExited(projectId: string, paneId: string, code: number | null): void;
  /** A pane's spawn failed — feeds the notification center. */
  onAgentSpawnFailed(projectId: string, paneId: string, message: string): void;
  onStartAgent(projectId: string, paneId: string): Promise<IntentOutcome>;
  onRestartAgent(
    projectId: string,
    paneId: string,
    mode: AgentRestartMode,
    target: RestartTarget | null,
  ): Promise<IntentOutcome>;
  /** Bumped after the old PTY entry is retired to remount the same pane. */
  restartEpochs: Record<string, number>;
  /** Retry a pane whose spawn plan failed to build (no PTY was spawned) —
   *  its attempt `run`, the one the tile showed. */
  onRetryPlanBuild(paneId: string, failed: FailedPlan): void;
}

/**
 * The stage: every project's panes, stacked, only the active one visible.
 *
 * Every pane stays MOUNTED at all times — across project switches,
 * maximize, and minimize — so a PTY's terminal is never torn down and
 * re-attached (which would flicker and replay its scrollback). What changes is
 * only CSS and props: the tiles take the places of a new frame, a pane is
 * hidden (display:none). Nothing unmounts, so switching any of it is
 * seamless.
 *
 * The tiles stand where the open team's frame puts them — the arrangement's,
 * as CSS (`stageCss`): the grid's box holds the frame's lines, each tile its
 * edges over them, so the box's size is CSS's alone and a resize renders
 * nothing. An agent can be minimized out of the grid (its tile goes and the
 * frame lays the rest over the space); it's shown as a chip in the tray
 * below, which shows it again. Maximize spotlights one tile, and the tiles
 * it hides are listed in that same tray, behind it — showing one of them
 * brings it into the spotlight instead of exiting maximize.
 * In each gap the frame lays between two parts of the open team's split
 * stands a divider's handle, and where the gaps of two boundaries cross a
 * corner's; their drag (`useDividerDrag`) writes the gesture's lines on the
 * grid's box and the gesture's labels over the tiles of the press's
 * picture, with no render. A tile's header grabs the tile to move it
 * (`useHeaderMove`): while the move lasts the tile moved is dimmed, what a
 * release where it is aimed lays is outlined over the grid, and a chip names
 * it beside the pointer.
 * Under the optional Tray placement, explicitly suspended agents use the
 * same bottom shelf; each chip says why it is there. What goes over the grid — the team cards, an empty
 * team's sessions, a word — is the stage model's answer ([`stageContent`]).
 */
export function DeckStage({
  projects,
  activeId,
  viewByProject,
  frameOf,
  selectedPaneId,
  keyboardFocusEnabled,
  agents,
  agentsReady,
  unavailableAgentReasons,
  gitHeads,
  markOf,
  reachOf,
  journal,
  onContinueSession,
  browserShared,
  onSelectPane,
  onToggleFocus,
  onMinimize,
  onKeep,
  onShowPane,
  onCloseAgent,
  onRenamePane,
  onEnterTeam,
  onOpenTeamBoard,
  onOpenTask,
  onAddTeam,
  onOpenProjectSettings,
  onAddTeamMember,
  onRenameTeam,
  onChangeTeamDirectory,
  onDisbandTeam,
  teamActsOf,
  onResumeTeam,
  onSuspendTeam,
  arrangement,
  onShapeTeam,
  onRenameTeamStart,
  onPaneTitle,
  idleBlocked,
  wakeFailed,
  paneActions,
  occupiedPanes,
  onForkOccupied,
  startupPanes,
  onForkStalled,
  onDismissOccupied,
  specByPane,
  failedPanes,
  onStartFresh,
  onStopAgent,
  onResumeAgent,
  onRetryProvision,
  onAgentExited,
  onAgentSpawnFailed,
  onStartAgent,
  onRestartAgent,
  restartEpochs,
  onRetryPlanBuild,
}: DeckStageProps) {
  const shown = visibleProjects(projects);
  // Whether the person is in the window, for every title's keyboard mark.
  const windowFocused = useWindowFocused();
  // A divider's drag, and a corner's, and a tile's move by its header, on
  // the stage in front: its open team as the stage shows it, each member by
  // its header's name.
  const front = shown.find((project) => project.id === activeId);
  // The board of the project on screen, asked once here and handed down by
  // pane: a pane that asked for its own would open the boards of projects
  // nobody looks at.
  const frontBoard = useHeldBoard(useRuntimePart("tasks").feed, front?.id ?? null);
  const frontPanes = front?.panes;
  const paneTasks = useMemo(() => paneTasksOf(frontBoard, frontPanes ?? []), [frontBoard, frontPanes]);
  const frontFrame = front === undefined ? null : frameOf(front, viewByProject[front.id]);
  const frontName = nameIn(front?.panes ?? [], agents);
  const drag = useDividerDrag(activeId, frontFrame?.ask ?? null, frontName);
  const move = useHeaderMove(activeId, frontFrame, frontName, drag.grid);
  return (
    <>
      {/* An archived project is not on the stage, not even hidden: nothing
          in it runs, so there is no terminal to keep mounted. */}
      {shown.map((project) => {
        const isActive = project.id === activeId;

        const view = viewByProject[project.id];
        // ── The slice. ────────────────────────────────────────────────────
        // The open team's members are what the stage lays out. Every other
        // team's panes stay MOUNTED — a terminal is never torn down for a
        // change of level — and merely are not on the grid, the shelf, or
        // the empty-grid word: each of those reads the slice, never the
        // project. The live (not minimized) panes tile; the minimized
        // ones — and the panes of teams that are not open — are hidden but
        // stay mounted.
        const panes = stagePanes(project, view);
        const live = visiblePanes(panes, view);
        // What goes over the grid, asked once.
        const content = stageContent(project, view, live.length, (teamId) => teamActsOf(project.id, teamId));
        // The empty grid's door, when the model offers one.
        const gridResume = content.kind === "word" ? content.resume : null;

        if (content.kind === "no-teams") {
          return (
            <div
              key={project.id}
              className={`deck__setup${isActive ? "" : " deck__project--hidden"}`}
              aria-hidden={!isActive}
            >
              <div className="deck__grid-empty">
                <span className="deck__grid-empty-title">{PROJECT_SETUP_WORDS.title}</span>
                <span className="deck__grid-empty-sub" role="status">{content.folders}</span>
                {isActive && (
                  <div className="deck__setup-actions">
                    <Button variant="primary" disabled={onAddTeam === null} onClick={() => onAddTeam?.()}>
                      {BAR_WORDS.addTeam}
                    </Button>
                    <Button onClick={() => onOpenProjectSettings(project.id)}>
                      {PROJECT_SETUP_WORDS.settings}
                    </Button>
                  </div>
                )}
              </div>
            </div>
          );
        }

        /** A member by the name its header gives it. */
        const nameOf = nameIn(project.panes, agents);
        const titleOf = (pane: Pane) => nameOf(pane.id);
        const badgeOf = (pane: Pane) => {
          const cwd = paneExecutionCwd(project, pane);
          return gitBadge(cwd ? gitHeads.get(cwd) : undefined);
        };

        // ── Where each pane stands, from the open team's frame. ───────────
        // A pane the frame gives no tile — minimized, asleep in the tray,
        // behind a maximized one, on a team that is not open — is hidden,
        // still mounted. A project whose frame is not in shows no tile:
        // an empty grid, never a hole or another deck's frame.
        const shown = frameOf(project, view);
        const places = placesOf(shown, isActive);
        // The press's picture of a divider's or a corner's gesture, and a
        // tile's move, while one is pinned on this stage.
        const picture = drag.pinnedOn(project.id);
        const moving = move.pinnedOn(project.id);
        const maximized = shown?.ask.view.maximized ?? null;
        // No minimizing the last agent on the grid — that would leave it
        // empty: the rule's answer, which each header shows by.
        const minimize = shown === null ? null : minimizeRefusal(shown.ask);
        // Alone on the grid, as the same rule counts it: a title marks
        // where the keys go only among two or more.
        const alone = shown === null || aloneOnGrid(shown.ask);

        // ── Tray entries. ─────────────────────────────────────────────────
        // Whether the shelf stands is the frame's word (`frame.tray`): its
        // row is what every tile's hole gave up, so the shelf is drawn
        // exactly where the holes left it room. Who is on the shelf, why and
        // in what order — the team's places, as the arrangement's snapshot
        // says them — is the projection's answer; a chip, whatever the
        // reason, asks for one thing — its pane shown to the person.
        const shape = shown === null ? null : teamShapeOf(arrangement, shown.ask.team);
        const chips = trayChips(panes, view, maximized, shape?.places ?? null);
        // "Reads as stopped", decided once per pane and shared by the tile and
        // the tray stand-in. A pane on its way up is excluded (it resolves in
        // milliseconds and would only flicker) — but one BLOCKED on a missing
        // folder is stuck until the user relocates it, and when it is also
        // minimized the chip is the only thing left to say the agent is dead.
        const stoppedById = new Map(
          project.panes.map((pane) => [
            pane.id,
            idleReadsAsStopped(pane.idle, paneIsStuck(pane.id, { blocked: idleBlocked, wakeFailed })),
          ]),
        );
        const entryOf = (
          pane: Pane,
          run: TrayRun,
          onShow: () => void,
        ): MinimizedTrayEntry => {
          const title = titleOf(pane);
          const team = teamOf(project, pane);
          const agent = agents.find((a) => a.id === pane.agentType);
          return {
            id: pane.id,
            title,
            icon: agent?.icon ?? null,
            failureLabels: agent?.failureLabels,
            gitBadge: badgeOf(pane),
            team,
            yolo: paneYoloStart(pane.yolo, specByPane[pane.id]),
            stopped: stoppedById.get(pane.id) ?? false,
            label: trayEntryLabel(TRAY_LABELS.show, title, team),
            run,
            onShow,
          };
        };
        const paneById = new Map(project.panes.map((pane) => [pane.id, pane]));
        const runs = trayRuns(chips, nameOf);
        // The shelf was read off these panes, so every chip finds its own.
        const trayEntries = chips.flatMap((chip, at) => {
          const pane = paneById.get(chip.paneId);
          return pane ? [entryOf(pane, runs[at], () => onShowPane(project.id, chip.paneId))] : [];
        });

        // Asked once for the deck, not once per pane: a role is only an
        // identity while ONE team holds it, and with a second team running
        // every badge needs to say which one it belongs to. The pane itself
        // cannot see that — from where it stands, `lead` looks unique.
        const teamsHere = teamNamesIn(project).length;

        // Resolve one pane into a full AgentPane. The catalog / spec / badge
        // resolution lives in ONE place; `place` carries positioning.
        const renderPane = (pane: Pane) => {
          const place = places.get(pane.id) ?? OFF_GRID;
          const agentType = pane.agentType;
          const agentInfo = agents.find((a) => a.id === agentType);
          const spec = specByPane[pane.id];
          const unavailableAgent: UnavailableAgent | null =
            agentsReady && !agentInfo
              ? (() => {
                  const reason = unavailableAgentReasons.get(agentType);
                  return reason !== undefined
                    ? { kind: "bin-missing", agent: agentType, reason }
                    : { kind: "no-plugin", agent: agentType };
                })()
              : null;
          // The attempt each offer is shown for: its click names that one,
          // never a newer one published since.
          const actions = paneActions[pane.id];
          const restart = actions?.restart ?? null;
          // With no recorded conversation, Wake already starts a new session.
          const canStartFresh = restart !== null && (!actions?.canWake || restart.conversation !== null);
          const retry: FailedPlan | undefined = failedPanes[pane.id];
          const offer = occupiedPanes[pane.id] ?? null;
          // One question, one answer — the conjunction used to be spelled
          // out here and again inside the pane.
          const body = paneBody(project, pane, {
            agentAvailable: !unavailableAgent,
            hasPlan: !!spec,
            planFailed: retry !== undefined,
          });
          const displayTitle = titleOf(pane);
          const cwd = paneExecutionCwd(project, pane);
          return (
            <AgentPane
              key={`${pane.id}#${restartEpochs[pane.id] ?? 0}`}
              paneId={pane.id}
              title={displayTitle}
              agentIcon={agentInfo?.icon ?? null}
              agentLabel={agentInfo?.label ?? agentType}
              failureLabels={agentInfo?.failureLabels}
              reach={reachOf(pane.id)}
              unconnected={spec?.unconnected}
              cwd={cwd}
              start={paneStartView(pane, cwd)}
              body={body}
              planError={retry?.why}
              onRetryPlan={retry === undefined ? undefined : () => onRetryPlanBuild(pane.id, retry)}
              yolo={paneYoloStart(pane.yolo, spec)}
              team={teamOf(project, pane)}
              showTeamName={teamsHere > 1}
              task={paneTasks.get(pane.id) ?? null}
              onOpenTask={(taskId) => onOpenTask(project.id, taskId)}
              visible={place.visible}
              focused={place.focused}
              hidden={place.hidden}
              selected={pane.id === selectedPaneId}
              keyboardFocusEnabled={keyboardFocusEnabled}
              windowFocused={windowFocused}
              alone={alone}
              solo={place.solo}
              // Only a pane on the grid can fill the stage: maximized by
              // hand, or the one left on it. Selection stays truthful — a
              // hidden pane is never the selected one, and the ladder's
              // full-bleed gate decides whether it ever wears.
              framePlace={{ selected: pane.id === selectedPaneId, fullBleed: place.fullBleed }}
              idle={pane.idle}
              wakeError={wakeFailed[pane.id] ?? null}
              blockedDir={idleBlocked[pane.id] ?? null}
              occupied={offer}
              onForkOccupied={() => onForkOccupied(project.id, pane.id)}
              onDismissOccupied={offer === null ? undefined : () => onDismissOccupied(pane.id, offer.run)}
              startup={startupPanes[pane.id] ?? null}
              onForkStalled={() => onForkStalled(project.id, pane.id)}
              provisioning={paneProvisioning(project, pane)}
              unavailableAgent={unavailableAgent}
              place={place.style}
              form={place.form}
              onSelect={() => onSelectPane(project.id, pane.id)}
              // A tile is moved only where the move may take it: on the
              // open team's stage in front.
              onGrab={(event) => move.press(event, pane.id)}
              onToggleFocus={() => onToggleFocus(project.id, pane.id)}
              minimize={minimize}
              onMinimize={() => onMinimize(project.id, pane.id)}
              keep={onShownLoan(view, maximized, pane.id)}
              onKeep={() => onKeep(project.id, pane.id)}
              onClose={() => onCloseAgent(project.id, pane.id, displayTitle)}
              onRename={(name) => onRenamePane(project.id, pane.id, name)}
              onTitle={(t) => onPaneTitle(project.id, pane.id, t)}
              onStartFresh={() => onStartFresh(project.id, pane.id)}
              onRestartRunning={restart?.canResume ? () => {
                void onRestartAgent(project.id, pane.id, "resume", restart);
              } : undefined}
              onStop={actions?.canStop ? () => onStopAgent(project, pane.id) : undefined}
              onResume={actions?.canWake ? () => onResumeAgent(project.id, pane.id) : undefined}
              onRetryProvision={() => {
                // The card, and its Retry, are the team's.
                onRetryProvision(project.id, pane.team.teamId);
              }}
              onExited={(code) => onAgentExited(project.id, pane.id, code)}
              onSpawnFailed={(message) =>
                onAgentSpawnFailed(project.id, pane.id, message)
              }
              resumeSessionId={paneResumeSessionId(pane)}
              canStart={actions?.canWake === true}
              onRestart={actions?.canWake || restart ? (mode) => mode === "start"
                ? onStartAgent(project.id, pane.id)
                : onRestartAgent(project.id, pane.id, "fresh", restart) : undefined}
              canStartFresh={canStartFresh}
            />
          );
        };

        return (
          <main
            key={project.id}
            className={`deck__project${isActive ? "" : " deck__project--hidden"}`}
            aria-hidden={!isActive}
          >
            <div className="deck__gridwrap">
              <div
                className="deck__grid"
                ref={isActive ? move.grid : undefined}
                style={shown === null ? undefined : boundaryStyle(shown.frame, picture?.rides)}
              >
                {project.panes.map(renderPane)}
                {/* A handle in each gap the open team's frame lays between
                    two parts, on the stage in front; a frame of one tile —
                    a maximize, one on the grid — lays none. */}
                {isActive &&
                  shown?.frame.dividers.map((divider) => (
                    <Divider
                      key={`${divider.axis}:${divider.between.before}:${divider.between.after}`}
                      style={dividerStyle(divider)}
                      axis={divider.axis}
                      hint={DIVIDER_WORDS.hint}
                      onPointerDown={(event) => drag.press(event, divider)}
                      onDoubleClick={(event) => drag.equalize(event, divider)}
                    />
                  ))}
                {/* A handle where the gaps of two boundaries of the open
                    team's frame cross, after the dividers' — over them in
                    its square — on the stage in front; a frame of one tile
                    lays no corner. A press on any of them belongs to the
                    corner nearest it, whichever handle lies on top. */}
                {isActive &&
                  shown !== null &&
                  cornerPlaces(shown.frame).map(({ corner, key, style }) => (
                    <Corner
                      key={key}
                      style={style}
                      hint={CORNER_WORDS.hint}
                      onPointerDown={(event) => drag.pressCorner(event, shown.frame, corner)}
                      onDoubleClick={(event) => drag.equalizeCorner(event, shown.frame, corner)}
                    />
                  ))}
                {/* What a gesture says on the tiles, while its press's
                    picture is pinned on this stage. */}
                {picture !== null && <GestureLabels frame={picture.frame} lines={picture.lines} labelRef={drag.label} />}
              </div>
              {/* Over the grid, in its box: what a tile's move shows while
                  it lasts on this stage — the tile moved dimmed, and what a
                  release where it is aimed lays. */}
              {moving !== null && <DropPreview view={dropPreview(moving.zones, move.aim, nameOf)} />}
              {content.kind === "word" && (
                <div className="deck__grid-empty" role="status">
                  <span className="deck__grid-empty-title">{content.word.title}</span>
                  <span className="deck__grid-empty-sub">{content.word.sub}</span>
                  {gridResume && (
                    <Button className="deck__grid-empty-act" onClick={() => onResumeTeam(project.id, gridResume.teamId)}>
                      {gridResume.label}
                    </Button>
                  )}
                </div>
              )}
              {content.kind === "team-sessions" && (
                <TeamSessions
                  // One list per team: a role picked on one empty team is
                  // not a pick on the next one opened.
                  key={content.teamId}
                  teamId={content.teamId}
                  project={project}
                  cwd={content.cwd}
                  journal={journal}
                  browserShared={browserShared}
                  agents={agents}
                  agentsReady={agentsReady}
                  onContinue={(mode, record, role) =>
                    onContinueSession(project.id, content.teamId, mode, record, role)
                  }
                />
              )}
              {/* The cards level, laid over the mounted grid while no team
                  is open — the same place the empty-grid word takes, for
                  the same reason: the panes underneath never unmount. Its
                  own component, so ONE status subscription serves every
                  card, and so the pane nodes above keep their container
                  (and their identity) through every change of level. */}
              {content.kind === "cards" && (
                <TeamCards
                  project={project}
                  markOf={markOf}
                  gitHeads={gitHeads}
                  actsOf={(teamId) => teamActsOf(project.id, teamId)}
                  arrangement={arrangement}
                  keyboardFocusEnabled={keyboardFocusEnabled && isActive}
                  onEnter={(teamId) => onEnterTeam(project.id, teamId)}
                  onOpenBoard={(teamId) => onOpenTeamBoard(project.id, teamId)}
                  onAddMember={(teamId) => onAddTeamMember(project.id, teamId)}
                  onRename={(teamId, name) => onRenameTeam(project.id, teamId, name)}
                  onChangeDirectory={(teamId) => onChangeTeamDirectory(project.id, teamId)}
                  onDisband={(teamId) => onDisbandTeam(project.id, teamId)}
                  onRetry={(teamId) => onRetryProvision(project.id, teamId)}
                  onResume={(teamId) => onResumeTeam(project.id, teamId)}
                  onSuspend={(teamId) => onSuspendTeam(project.id, teamId)}
                  onShapeTeam={(teamId, ask) => onShapeTeam(project.id, teamId, ask)}
                  onRenameStart={() => onRenameTeamStart(project.id)}
                />
              )}
            </div>
            {shown?.frame.tray && (
              <MinimizedTray active={isActive} entries={trayEntries} />
            )}
          </main>
        );
      })}
      {/* The chip naming the tile moved, beside the pointer while the move
          lasts: over the stage's layers. */}
      {move.chip !== null && <MoveChip name={move.chip.name} chipRef={move.chipRef} />}
    </>
  );
}
