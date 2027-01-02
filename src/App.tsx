import { askForPaneBack } from "./app/resumeOutcome";
import { ArtifactsDialog } from "./components/artifacts/ArtifactsDialog";
import { GoToWindow } from "./components/goTo/GoToWindow";
import { ReviewDialog } from "./components/ReviewDialog";
import { TasksDialog } from "./components/tasks/TasksDialog";
import { artifactsRegistryReads } from "./app/artifacts/registryRead";
import { restartToUpdate } from "./app/updateManager";
import { updateActionView } from "./app/updateAction";
import { useAppController } from "./app/useAppController";
import { closeTitleFor } from "./presentation/closeWords";
import { useDockNavigation } from "./app/useDockNavigation";
import { useStageFrame } from "./app/useStageFrame";
import type { AppRuntime } from "./app/runtime";
import { DeckBar } from "./components/deck/DeckBar";
import { DeckStage } from "./components/DeckStage";
import { DockRegion } from "./components/dock/DockRegion";
import { HintHost } from "./components/HintHost";
import { notificationCenter } from "./app/notificationCenter";
import { PluginOverlays } from "./components/PluginOverlays";
import { SettingsDialog } from "./components/settings/SettingsDialog";
import { SkillsDialog } from "./components/skills/SkillsDialog";
import { McpDialog } from "./components/mcp/McpDialog";
import { StatsDialog } from "./components/stats/StatsDialog";
import { AgentDialog, type AgentDialogProps } from "./components/workspace/AgentDialog";
import { useRoleChoice } from "./app/useRosterAnswers";
import { dialogHeld, dialogPlace, dialogTarget } from "./app/useAgentDialog";
import type { TeamSeat } from "./domain/mail";
import type { WorkspaceRef } from "./domain/workspaceInstance";
import { WorkspaceStrip } from "./components/workspace/WorkspaceStrip";
import { WorkspaceForm } from "./components/workspace/WorkspaceForm";
import { WelcomeStage } from "./components/welcome/WelcomeStage";
import { WorkspacesDialog } from "./components/workspaces/WorkspacesDialog";
import { AllArchivedStage } from "./components/deck/AllArchivedStage";
import {
  DECK_STATE_VERSION,
  findWorkspace,
  findWorkspaceByRef,
} from "./domain/deck";
import { pickFolder } from "./ipc/dialogs";
import { inspectRepo, listLinkedWorktrees } from "./ipc/worktree";
import { storageWarning } from "./presentation/arrangementWords";
import { intentOutcomeText, restartOutcomeText } from "./presentation/lifecycleWords";
import { claimsOn } from "./ipc/lifecycle";
import {
  notifyAgentCrashed,
  notifyAgentSpawnFailed,
} from "./app/notificationProducers";
import { liveOutsideSessions } from "./app/liveSessions";
import { useCallback } from "react";
import { sharedDirectoryAsk } from "./presentation/sharedDirectoryMessage";
import { ConfirmDialog } from "./ui/ConfirmDialog";
import { CloseFailures } from "./components/deck/CloseFailures";
import { ModalOverlay } from "./ui/ModalOverlay";
// The UI font (tokens.css --kd-font-ui) — its @font-face rules, before the
// sheets that name it.
import "@fontsource-variable/inter";
import "./styles/index.css";

/** The registry's reads, bound to IPC here and nowhere else — one object for
 * the life of the process, so the dialog's list effect never sees a new one. */
const registryReads = artifactsRegistryReads();

/** The agent dialog over a team holding `held`: its role picker the role
 * catalog's answer for that team, kept current while the dialog stands. */
function AgentDialogOnTeam({ held, ...props }: Omit<AgentDialogProps, "roles"> & { held: readonly TeamSeat[] }) {
  const roles = useRoleChoice(held);
  return <AgentDialog {...props} roles={roles} />;
}

function App({ runtime }: { runtime: AppRuntime }) {
  const controller = useAppController(runtime);
  // The frames the stage lays its teams in: the stage shows once the deck is
  // ready and they are in for it.
  const frames = useStageFrame(controller.ready);
  useDockNavigation(runtime.paneInputFocus, controller.ready && frames.shows ? controller : null);
  const { spawnPlugins, tasks } = runtime;
  // The resume picker's advisory live-registry ask — handed to the dialog
  // READY-MADE (the same seam the session search uses; a view never
  // touches a plugin). Stable identity: the dialog re-asks per agent, not
  // per render.
  const liveOutside = useCallback(
    (agent: string) => liveOutsideSessions(spawnPlugins, agent),
    [spawnPlugins],
  );
  if (!controller.ready) {
    return (
      <div className="deck">
        {controller.waitingForHost && (
          <div className="deck__overlay deck__waiting" role="status">
            Waiting for KeepDeck to enable saving. If this continues, restart KeepDeck.
          </div>
        )}
      </div>
    );
  }
  const {
    active,
    activeView,
    agentFlow,
    agents,
    agentsLoading,
    alertSeq,
    arrangement,
    barLevel,
    canOpenDialog,
    canCloseDialog,
    closeFlow,
    archiveFlow,
    teamSuspendFlow,
    hintHost,
    markActs,
    workspacesWindow,
    deck,
    dismissAlert,
    setDock,
    dockBlocked,
    dockWindow,
    dockTabs,
    tools,
    dockRequest,
    error,
    failedPanes,
    frozen,
    frozenAck,
    gitHeads,
    goTo,
    handleCreateWorkspace,
    handleSelectWorkspace,
    handleEnterTeam,
    info,
    openNotification,
    orchestrator,
    paneViewActions,
    pluginTopBarActions,
    pushAlert,
    pushReviewAlert,
    strip,
    markOf,
    workspaceCrumb,
    addTeamMember,
    changeTeamDirectory,
    runView,
    browserShared,
    taskSessions,
    setFrozenAck,
    openSettings,
    closeSettings,
    openSkills,
    closeSkills,
    openMcp,
    closeMcp,
    openArtifacts,
    dockControl,
    closeArtifacts,
    review,
    closeReview,
    openTasksFromReview,
    openTaskFromArtifacts,
    openTasks,
    closeTasks,
    tasksOpen,
    tasksFocus,
    tasksTarget,
    openTeamBoard,
    openTask,
    tasksBack,
    goBackFromTasks,
    panesFromTasks,
    stageTeamId,
    boardFolds,
    recentTasks,
    focusTask,
    openStats,
    closeStats,
    selectStatsTab,
    settingsOpen,
    settingsSection,
    showBell,
    needsYou,
    workspaceForm,
    showWelcome,
    allArchived,
    welcome,
    newWorkspace,
    skillsOpen,
    mcpOpen,
    artifactsOpen,
    specByPane,
    statsOpen,
    statsTab,
    statsSessions,
    statsView,
    unavailableReasons,
    updateState,
    usageLiveAgents,
    selectedPaneId,
    keyboardFocusEnabled,
  } = controller;
  // The new team's form removes a folder the way Projects does.
  const folderRemovalFor = (ref: WorkspaceRef) => {
    const project = findWorkspaceByRef(deck.workspaces, ref);
    return project
      ? { project, folderUsage: runtime.folderUsage, onDetachFolder: orchestrator.detachFolder }
      : null;
  };
  // What the update control says and does, or null when there is nothing to
  // say. Derived rather than spelled in the markup: the phase machine is the
  // updater's, and a switch over it belongs somewhere it can be asserted.
  const updateAction = updateActionView(updateState);
  const layoutWarning = storageWarning(arrangement?.storage);
  return (
    <div className="deck">
      <WorkspaceStrip
        view={strip}
        workspacesOpen={workspacesWindow.open}
        onSelect={handleSelectWorkspace}
        onEnterTeam={handleEnterTeam}
        onAdd={newWorkspace}
        onReorder={deck.moveWorkspace}
        markActs={markActs}
        onOpenArchived={workspacesWindow.openArchived}
        version={info?.version ?? null}
      />
      <div className="deck__main">
      <DeckBar
        workspace={workspaceCrumb}
        agents={agents}
        usageLiveAgents={usageLiveAgents}
        updateAction={updateAction}
        onUpdateAction={(action) => {
          if (action.kind === "restart") {
            void restartToUpdate();
          } else {
            openSettings("updates");
          }
        }}
        level={barLevel}
        goTo={goTo.door}
        dock={dockControl}
        pluginActions={pluginTopBarActions}
        canOpenDialog={canOpenDialog}
        onOpenStats={() => void openStats()}
        onOpenSkills={() => void openSkills()}
        onOpenMcp={() => void openMcp()}
        onOpenArtifacts={openArtifacts}
        onOpenTasks={openTasks}
        onOpenSettings={() => void openSettings()}
        needsYou={needsYou}
        notifications={
          showBell
            ? { center: notificationCenter, onOpen: openNotification, places: { workspaces: deck.workspaces, onScreen: deck.activeId } }
            : null
        }
      />
      {layoutWarning && <div className="deck__layout-warning" role="status">{layoutWarning}</div>}
      <CloseFailures closes={runtime.closeResolution} />
      <div className="deck__body">
        <div className="deck__stage">
          {/* No stage until the frames of every workspace on it are in: the
              bar, the strip and the dock stand meanwhile. */}
          {frames.shows && (
            <DeckStage
              workspaces={deck.workspaces}
              activeId={deck.activeId}
              viewByWs={deck.viewByWs}
              frameOf={frames.of}
              selectedPaneId={selectedPaneId}
              keyboardFocusEnabled={keyboardFocusEnabled}
              agents={agents}
              agentsReady={!agentsLoading}
              unavailableAgentReasons={unavailableReasons}
              gitHeads={gitHeads}
              markOf={markOf}
              reachOf={orchestrator.reachOf}
              journal={deck.journal.records}
              onContinueSession={(wsId, teamId, mode, record, role) => {
                const ws = findWorkspace(deck.workspaces, wsId);
                if (ws) agentFlow.continueSession(ws, teamId, mode, record, role);
              }}
              browserShared={browserShared}
              onSelectPane={deck.selectPane}
              onToggleFocus={paneViewActions.toggleMaximize}
              onMinimize={runtime.stageActions.minimize}
              onKeep={paneViewActions.keep}
              onShowPane={runtime.application.showPane}
              onCloseAgent={closeFlow.requestCloseAgent}
              onRenamePane={deck.renamePane}
              onEnterTeam={runtime.stageActions.enterFromCard}
              onOpenTeamBoard={openTeamBoard}
              onOpenTask={openTask}
              onAddTeam={barLevel.kind === "teams" ? barLevel.onAddTeam : null}
              onOpenProjectSettings={markActs.settings}
              onAddTeamMember={addTeamMember}
              onRenameTeam={deck.renameTeam}
              onChangeTeamDirectory={changeTeamDirectory}
              onDisbandTeam={closeFlow.requestDisbandTeam}
              teamActsOf={orchestrator.teamActs}
              onResumeTeam={runtime.application.resumeTeam}
              onSuspendTeam={teamSuspendFlow.request}
              arrangement={arrangement}
              onShapeTeam={runtime.paneViewActions.shapeTeam}
              onRenameTeamStart={runtime.stageActions.renameStarted}
              onPaneTitle={deck.setPaneAutoTitle}
              idleBlocked={runView.blocked}
              wakeFailed={runView.wakeFailed}
              paneActions={runView.paneActions}
              occupiedPanes={runView.occupied}
              onForkOccupied={agentFlow.forkPaneSession}
              onDismissOccupied={orchestrator.dismissOccupied}
              startupPanes={runView.startup}
              onForkStalled={agentFlow.forkPaneSession}
              specByPane={specByPane}
              failedPanes={failedPanes}
              onStartFresh={runtime.application.startFresh}
              onStopAgent={(workspace, paneId) => {
                void orchestrator.stop(workspace, paneId).then((outcome) => {
                  const refused = intentOutcomeText(outcome);
                  if (refused) pushAlert("Can't stop this agent", refused);
                });
              }}
              onResumeAgent={(wsId, paneId) => {
                void askForPaneBack(orchestrator.resume, deck.workspaces, agents, wsId, paneId).then((refused) => {
                  if (refused) pushAlert("Can't resume this agent", refused);
                });
              }}
              onRetryProvision={runtime.application.retryProvisioning}
              onAgentExited={(wsId, paneId, code) => {
                // Activity cleanup is NOT wired here on purpose: the status
                // channel watches the session registry and clears a dead
                // pane's activity itself — before this callback can even
                // fire, and even when the terminal is unmounted.
                void orchestrator.exitObserved(wsId, paneId, code).then((taken) => {
                  if (!taken && code !== 0) {
                    notifyAgentCrashed(deck.workspaces, wsId, paneId, code, agents);
                  }
                });
              }}
              onAgentSpawnFailed={(wsId, paneId, message) =>
                notifyAgentSpawnFailed(
                  deck.workspaces,
                  wsId,
                  paneId,
                  message,
                  agents,
                )
              }
              onStartAgent={orchestrator.start}
              onRestartAgent={async (wsId, paneId, mode, target) => {
                const outcome = await orchestrator.restart(wsId, paneId, mode, target);
                // The exit card reports its own refusals inline.
                if (mode === "resume") {
                  const refused = restartOutcomeText(outcome, mode);
                  if (refused) pushAlert("Can't restart this agent", refused);
                }
                return outcome;
              }}
              restartEpochs={runView.epochs}
              onRetryPlanBuild={orchestrator.retryPlanBuild}
            />
          )}
          {workspacesWindow.open && (
            <WorkspacesDialog
              workspaces={deck.workspaces}
              activeId={deck.activeId}
              focus={workspacesWindow.focus}
              onFocus={workspacesWindow.onFocus}
              onRestore={workspacesWindow.onRestore}
              onArchive={workspacesWindow.onArchive}
              onCloseWorkspace={workspacesWindow.onCloseWorkspace}
              onUpdate={workspacesWindow.onUpdate}
              onAddFolder={orchestrator.addFolder}
              folderUsage={runtime.folderUsage}
              onDetachFolder={orchestrator.detachFolder}
              previewFolderChange={runtime.previewFolderChange}
              onChangeFolder={orchestrator.changeFolder}
              pickFolder={pickFolder}
              inspectRepo={inspectRepo}
              listWorktrees={listLinkedWorktrees}
              claimsOn={claimsOn}
              onRemoveWorktree={workspacesWindow.onRemoveWorktree}
              onNewTeam={workspacesWindow.onNewTeam}
              teamFormOpen={workspacesWindow.teamFormOpen}
              onChangeTeamDirectory={workspacesWindow.onChangeTeamDirectory}
              onOpenTeam={workspacesWindow.onOpenTeam}
              creationOpen={workspacesWindow.creationOpen}
              onNewProject={workspacesWindow.onNewProject}
              onClose={workspacesWindow.onClose}
              canClose={canCloseDialog}
            />
          )}
          {workspaceForm && (
            <ModalOverlay>
              <WorkspaceForm
                onCreate={handleCreateWorkspace}
                save={runtime.deckPersistence}
                {...workspaceForm}
              />
            </ModalOverlay>
          )}
          {allArchived && (
            <div className="deck__overlay">
              <AllArchivedStage onOpenArchived={workspacesWindow.openArchived} onCreate={newWorkspace} />
            </div>
          )}
          {showWelcome && (
            <div className="deck__overlay">
              <WelcomeStage
                flow={welcome}
                agents={agents}
                onCreate={handleCreateWorkspace}
                save={runtime.deckPersistence}
              />
            </div>
          )}
          {agentFlow.dialog && (
            <AgentDialogOnTeam
              key={JSON.stringify([agentFlow.dialog.workspace.instance, agentFlow.dialog.target.kind, "teamId" in agentFlow.dialog.target ? agentFlow.dialog.target.teamId : null])}
              workspace={agentFlow.dialog.workspace}
              journal={deck.journal.records}
              target={dialogTarget(agentFlow.dialog, deck.workspaces)}
              held={dialogHeld(agentFlow.dialog, deck.workspaces)}
              defaultAgentType={agentFlow.dialog.defaultAgentType}
              preset={agentFlow.dialog.preset}
              role={agentFlow.dialog.role}
              defaultYolo={agentFlow.dialog.defaultYolo}
              remoteEnabled={agentFlow.dialog.remoteEnabled}
              newTeam={agentFlow.dialog.newTeam}
              teamPlace={dialogPlace(agentFlow.dialog, deck.workspaces, gitHeads)}
              placeReads={agentFlow.placeReads}
              pickFolder={pickFolder}
              folderRemoval={folderRemovalFor(agentFlow.dialog.workspace)}
              searchSessions={agentFlow.searchSessions}
              sessionClaim={agentFlow.sessionClaim}
              liveOutside={liveOutside}
              models={{ lastModels: agentFlow.dialog.lastModels ?? {}, askModels: agentFlow.askModels }}
              onConfirm={agentFlow.confirm}
              onCancel={agentFlow.cancel}
              onYoloChange={agentFlow.yoloToggled}
            />
          )}
          {agentFlow.sharedAsk && (
            <ConfirmDialog
              {...sharedDirectoryAsk(agentFlow.sharedAsk)}
              onConfirm={agentFlow.sharedAsk.confirm}
              onCancel={agentFlow.sharedAsk.cancel}
            />
          )}
          {error && (
            <ConfirmDialog
              key={alertSeq}
              title={error.title}
              message={error.message}
              confirmLabel="OK"
              onConfirm={dismissAlert}
            />
          )}
          {frozen && !frozenAck && (
            <ConfirmDialog
              title={
                frozen.kind === "newer-build"
                  ? "Deck from a newer KeepDeck"
                  : "Couldn't read your deck"
              }
              message={
                (frozen.kind === "newer-build"
                  ? `deck.json was written by a newer version of KeepDeck ` +
                    `(revision ${frozen.version}; this build reads up to revision ${DECK_STATE_VERSION}). ` +
                    `The file is left untouched.\n\n`
                  : `deck.json could not be read, so its contents are unknown. ` +
                    `The file is left untouched rather than overwritten.\n\n`) +
                `This session starts empty and will not be saved — anything ` +
                `you create here is gone on quit. ` +
                (frozen.kind === "newer-build"
                  ? `Run the newer version to get your projects back.`
                  : `Restart KeepDeck to try reading it again.`)
              }
              confirmLabel="OK"
              onConfirm={() => setFrozenAck(true)}
            />
          )}
          {settingsOpen && (
            <SettingsDialog
              initialSectionId={settingsSection}
              onClose={closeSettings}
              canClose={canCloseDialog}
            />
          )}
          {statsOpen && (
            <StatsDialog
              tab={statsTab}
              onSelectTab={selectStatsTab}
              view={statsView}
              workspaces={deck.workspaces}
              sessions={statsSessions}
              onClose={closeStats}
              canClose={canCloseDialog}
            />
          )}
          {skillsOpen && (
            <SkillsDialog
              activeWs={active ? { id: active.id, name: active.name } : null}
              onClose={closeSkills}
              canClose={canCloseDialog}
            />
          )}
          {mcpOpen && (
            <McpDialog
              activeWs={active ? { id: active.id, name: active.name } : null}
              onClose={closeMcp}
              canClose={canCloseDialog}
            />
          )}
          {artifactsOpen && (
            <ArtifactsDialog
              activeWs={active ? { id: active.id, name: active.name } : null}
              reads={registryReads}
              onOpenTask={openTaskFromArtifacts}
              onClose={closeArtifacts}
              canClose={canCloseDialog}
            />
          )}
          {goTo.window && <GoToWindow key={active?.id} {...goTo.window} tasks={tasks} recent={recentTasks.uids} />}
          {review && (
            <ReviewDialog review={review} workspace={active} onClose={closeReview} canClose={canCloseDialog}
              tasks={tasks} onOpenTask={openTasksFromReview} pushAlert={pushReviewAlert} />
          )}
          {tasksOpen && (
            <TasksDialog
              navigation={goTo.navigation}
              stageTeam={stageTeamId}
              target={tasksTarget}
              boardFolds={boardFolds}
              recentTasks={recentTasks}
              sessions={taskSessions}
              agents={agents}
              tasks={tasks}
              artifactReads={registryReads}
              onOpenUrl={runtime.shell.openUrl}
              workspace={active}
              focus={tasksFocus}
              onFocus={focusTask}
              onClose={closeTasks}
              backTo={tasksBack}
              onBack={goBackFromTasks}
              panes={panesFromTasks}
              canClose={canCloseDialog}
            />
          )}
          {archiveFlow.confirming && (
            // Reversible, so not styled as a destructive act — and Enter
            // means what the button says.
            <ConfirmDialog
              title={archiveFlow.confirming.title}
              message={archiveFlow.confirming.message}
              confirmLabel={archiveFlow.confirming.confirmLabel}
              cancelLabel={archiveFlow.confirming.cancelLabel}
              onConfirm={archiveFlow.confirm}
              onCancel={archiveFlow.cancel}
            />
          )}
          {teamSuspendFlow.confirming && (
            // Reversible — Resume asks each agent back — so, like Archive,
            // not styled as a destructive act.
            <ConfirmDialog
              title={teamSuspendFlow.confirming.title}
              message={teamSuspendFlow.confirming.message}
              confirmLabel={teamSuspendFlow.confirming.confirmLabel}
              cancelLabel={teamSuspendFlow.confirming.cancelLabel}
              onConfirm={teamSuspendFlow.confirm}
              onCancel={teamSuspendFlow.cancel}
            />
          )}
          {closeFlow.closing && (
            <ConfirmDialog
              title={closeTitleFor(closeFlow.closing)}
              message={closeFlow.closeMessage}
              // The last member's primary verb is the team's: disbanding.
              confirmLabel={
                closeFlow.closing.kind === "team" || closeFlow.canCloseAgentOnly
                  ? "Disband team"
                  : "Close"
              }
              cancelLabel="Cancel"
              destructive
              secondaryAction={[
                ...(closeFlow.canSuspendInstead
                  ? [
                      {
                        label: "Suspend",
                        onClick: closeFlow.suspendInstead,
                        disabled: closeFlow.deleteWorktree,
                        hint: "A suspended agent comes back to its worktree — untick the delete to suspend it",
                      },
                    ]
                  : []),
                ...(closeFlow.canCloseAgentOnly
                  ? [{ label: "Close agent only", onClick: closeFlow.closeAgentOnly }]
                  : []),
              ]}
              onConfirm={closeFlow.confirmClose}
              onCancel={closeFlow.cancelClose}
            >
              {closeFlow.worktreeCount > 0 && (
                <label className="confirm__option">
                  <input
                    type="checkbox"
                    checked={closeFlow.deleteWorktree}
                    onChange={(e) =>
                      closeFlow.setDeleteWorktree(e.target.checked)
                    }
                  />
                  <span className="confirm__option-text">
                    {closeFlow.worktreeCount === 1
                      ? "Also delete the worktree and its branches"
                      : `Also delete all ${closeFlow.worktreeCount} worktrees and their branches`}
                    <span className="confirm__option-note">
                      Discards any uncommitted work.
                    </span>
                  </span>
                </label>
              )}
            </ConfirmDialog>
          )}
        </div>
        {dockControl && active && dockTabs && (
          <DockRegion
            control={{
              pinned: activeView.dock ?? false,
              togglePin: () => deck.toggleDock(active.id),
              focusPane: () => { if (selectedPaneId) runtime.paneInputFocus.requestFocus(selectedPaneId); },
            }}
            tools={tools}
            request={dockRequest}
            blocked={dockBlocked}
            popup={dockWindow}
            onDisplay={setDock}
            key={active.instance}
            tabs={dockTabs}
            activeTab={activeView.dockTab ?? null}
            onSelectTab={(id) => deck.setDockTab(active.id, id)}
          />
        )}
        <HintHost channel={runtime.hints} onUndo={hintHost.onUndo} />
      </div>
      </div>
      <PluginOverlays />
    </div>
  );
}

export default App;
