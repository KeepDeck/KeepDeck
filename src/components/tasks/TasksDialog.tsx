import { useCallback, useRef } from "react";
import type { ArtifactsRegistryReadPort } from "../../app/artifacts/registryRead";
import type { AgentInfo } from "../../domain/agents";
import { BackIcon } from "@keepdeck/ui-kit/icons";
import { Segmented, type SegmentedOption } from "@keepdeck/ui-kit/Segmented";
import type { TasksBy, Workspace } from "../../domain/deck";
import { DIALOG_WORDS, FIELD_WORDS, QUERY_WORDS, SPOTLIGHT_WORDS, TREE_WORDS, filterOf, saysTransferRefused, taskSessionsView, tasksDialogView, type BoardTarget, type PlaceholderView, type TaskFocus, type TopView } from "../../presentation/tasks";
import { Button } from "../../ui/Button";
import { CloseButton } from "../../ui/CloseButton";
import { ConfirmDialog } from "../../ui/ConfirmDialog";
import { ModalOverlay } from "../../ui/ModalOverlay";
import { PickField } from "../../ui/PickField";
import { SearchField } from "../../ui/SearchField";
import { useEscape } from "../../ui/useEscape";
import { useWallClock } from "../../ui/useWallClock";
import { BoardLine } from "./BoardLine";
import { NewTaskForm } from "./NewTaskForm";
import { PickWindow } from "./PickWindow";
import { SpotlightWindow } from "./SpotlightWindow";
import { TaskDetail } from "./TaskDetail";
import { TaskWindows } from "./TaskWindows";
import { TaskList, TaskRowLine } from "./TaskList";
import type { BoardFolds } from "../../app/tasks/boardDialogParts";
import type { RecentTasks } from "../../app/tasks/useRecentTasks";
import type { PaneDoors } from "../../app/tasks/tasksDoors";
import { useTaskSessions, type TaskSessionReads } from "../../app/tasks/useTaskSessions";
import { useBoardDialog, type BoardAccess } from "../../app/tasks/useBoardDialog";

interface TasksDialogProps {
  /** The boards as the runtime hands them out: the feed and their doors. */
  tasks: BoardAccess;
  /** The workspace whose boards these are; null when none is open. */
  workspace: Workspace | null;
  /** The team the stage has open as the dialog opens — the board it
   * starts on. Read once: the stage moving under the dialog (an agent
   * focusing a pane) does not move the board. */
  stageTeam: string | null;
  /** The team whose board the dialog was opened on, when its door named
   * one: it comes before the stage's, in its own workspace. */
  target: BoardTarget | null;
  /** The task the dialog is on, with its workspace — the modal router's, so
   * a notification and a click select through one seam. */
  focus: TaskFocus | null;
  onFocus(workspaceId: string, taskId: string | null): void;
  onClose(): void;
  panes: PaneDoors;
  /** The workspace a notification took the person from, by name, while there
   * is a way back to it; and that way: the dialog closed, it on screen. */
  backTo: string | null;
  onBack(): void;
  /** False while a transaction is stacked over this dialog. */
  canClose?: boolean;
  /** The artifacts registry's reads, bound once at the composition root. */
  artifactReads: ArtifactsRegistryReadPort;
  /** Opens an address in the user's browser; the same function each time. */
  onOpenUrl(url: string): void;
  /** How the list of this workspace's board is laid out — its view's, kept
   * by the deck — and the writes of it. */
  boardFolds: BoardFolds;
  /** The tasks opened last on it, kept there too. */
  recentTasks: RecentTasks;
  /** The workspace's recorded sessions and the index they are looked up in,
   * for the trace on a task's card. */
  sessions: TaskSessionReads;
  agents: readonly AgentInfo[];
}

/**
 * The Tasks dialog. Another workspace is another board: when the active
 * workspace changes under it (an agent can switch it while the dialog is
 * up), the board opens anew from that workspace's stage instead of
 * keeping a choice that names a team the new one does not have. The open
 * task is the modal router's, and its workspace's: the new board does not
 * open it, and it is open again once its own workspace is back.
 */
export function TasksDialog(props: TasksDialogProps) {
  return <WorkspaceBoard key={props.workspace?.id ?? ""} {...props} />;
}

/**
 * One workspace's boards — the team's list, with one task open on the
 * right. The shell renders and
 * emits; every transition is the hook's and every word the presentation's.
 */
function WorkspaceBoard({
  tasks,
  workspace,
  stageTeam,
  target,
  focus,
  onFocus,
  onClose,
  panes,
  backTo,
  onBack,
  canClose = true,
  artifactReads,
  onOpenUrl,
  boardFolds,
  recentTasks,
  sessions,
  agents,
}: TasksDialogProps) {
  const now = useWallClock(0, true);
  const surface = useRef<HTMLDivElement>(null);
  const board = useBoardDialog(tasks, workspace, { target, stageTeam }, focus, onFocus, onClose, panes, now, artifactReads, boardFolds, recentTasks, surface);
  const mentions = useTaskSessions(board.detail?.id ?? null, sessions);
  const sessionsOf = useCallback((open: boolean) => taskSessionsView(sessions.records, mentions, agents, now, open), [sessions.records, mentions, agents, now]);
  // Escape peels one layer; which one, and whether that is the dialog
  // itself, is the screen machine's call.
  // Scoped to the dialog's own surface: a confirm stacked over it (Duplicate,
  // Transfer) owns its Escape, and one press must not peel two layers.
  useEscape(board.escape, canClose, surface);
  const view = tasksDialogView({
    ladder: board.ladder,
    drag: board.drag,
    inFlight: board.inFlight,
    workspace: workspace?.name ?? null,
    backTo,
    teams: board.teams,
    choice: board.choice,
    composing: board.composing,
    detail: board.detail,
    layer: board.layer,
    found: board.found,
    wide: board.wide,
    nothingFound: board.nothingFound,
    refusal: board.refusal,
    saving: board.saving,
  });
  const saving = view.saving && <BoardLine tone={view.saving.tone} words={view.saving.words} />;
  const refused = (at: "panel" | "head") => view.refusal?.at === at && <BoardLine tone="alarm" words={view.refusal.words} onDismiss={board.dismissRefusal} />;
  const lead = (
    <>
      {refused("panel")}
      {view.saving?.at === "panel" && saving}
    </>
  );
  const panel =
    view.panel === "form" && board.form && board.draft ? (
    <NewTaskForm
      view={board.form}
      kept={board.draft}
      onChange={board.changeDraft}
      measure={board.measure}
      measureLabel={board.measureLabel}
      agentAt={board.agentAt}
      newBlockers={board.newBlockers}
      onCreate={board.create}
      creating={board.creating}
      refusal={view.refusal?.at === "form" ? view.refusal.words : null}
      onDismissRefusal={board.dismissRefusal}
      lead={lead}
      onLeave={board.toggleCompose}
      onDiscard={board.discardDraft}
      pick={board.formPick}
      onOpenPick={board.openFormPick}
      onClosePick={board.closeLayer}
    />
  ) : view.panel === "detail" && board.detail && board.commentDraft ? (
    <TaskDetail
      // Keyed by the task: the panel's own state — what is opened in it, a
      // title being renamed — is not another task's.
      key={board.detail.id}
      view={board.detail}
      commentDraft={board.commentDraft}
      measure={board.measure}
      measureLabel={board.measureLabel}
      agentAt={board.agentAt}
      onGoToPane={board.goToPane}
      canGo={canClose}
      seats={board.seats}
      onTell={board.tell}
      telling={board.telling}
      sessionsOf={sessionsOf}
      transcript={sessions.index.transcript}
      handOver={board.handOver}
      wide={board.wide}
      onToggleWide={board.toggleWide}
      layer={board.layer}
      onOpenLayer={board.openLayer}
      onCloseLayer={board.closeLayer}
      onBack={board.back}
      onDuplicate={board.duplicate}
      copying={board.copying}
      onTransfer={board.transfer}
      transferring={board.transferring}
      onCopyId={board.copyId}
      onRename={board.rename}
      onToggleActivity={board.toggleActivity}
      onChooseLinks={board.chooseLinks}
      asked={board.asked}
      onShows={board.onCardShows}
      refusal={view.refusal}
      onDismissRefusal={board.dismissRefusal}
      lead={lead}
      onClose={board.close}
      onMove={board.move}
      onPriority={board.setPriority}
      onComment={board.comment}
      trail={board.trail}
      onWalk={board.walk}
      returnTo={board.returned?.card ?? null}
      onPlace={board.onCardPlace}
      onFollow={board.follow}
      glances={board.glances}
      onStep={board.stepTo}
      onPick={board.pick}
      onLinkAs={board.linkAs}
      onLink={board.link}
      onMakeLinked={board.makeLinked}
      onOpenArtifact={board.openArtifact}
      onOpenUrl={onOpenUrl}
    />
  ) : null;

  return (
    <ModalOverlay>
      <div ref={surface} className={view.className} role="dialog" aria-modal="true" aria-label={DIALOG_WORDS.title} onKeyDown={board.onTab}>
        {/* The task in flight: the SAME row, drawn by the same component
            from the same view at the same width, under the point where it
            was gripped — the list's own copy stays put, dimmed, until the
            drop moves it. */}
        {view.ghost && (
          <div className="tasks__ghost" style={view.ghost.box}>
            <div className={view.ghost.row.className}>
              <TaskRowLine line={view.ghost.row.line} agentAt={board.rowAgentAt} />
            </div>
          </div>
        )}
        <div className="tasks__head">
          <div className="tasks__head-lead" inert={view.headCover === "all"}>
            <h2 className="form__title tasks__title">{DIALOG_WORDS.title}</h2>
            {view.place && (
              <span className="tasks__place kd-one-line" title={view.place.tip}>
                {view.place.words}
              </span>
            )}
            {view.back !== null && (
              <Button size="sm" className="tasks__back" title={view.back} onClick={onBack}>
                <span className="kd-one-line">{view.back}</span>
              </Button>
            )}
            {view.toolbar && (
              <>
                {view.team.kind === "pick" && (
                  <PickField name={FIELD_WORDS.team} value={view.team.name} look="field" onOpen={board.openTeams} />
                )}
                {view.team.kind === "word" && <span className="tasks__team-name kd-one-line">{view.team.name}</span>}
                <SearchField
                  className="tasks__search"
                  label={QUERY_WORDS.search}
                  title={QUERY_WORDS.searchTip}
                  value={board.searchText}
                  onChange={board.search}
                  onLeave={board.leaveSearch}
                />
                {board.filters.chips.map((chip) => (
                  <Button key={chip.text} size="sm" pressed className="tasks__filter" label={chip.clear} title={chip.clear} onClick={() => board.filterBy(chip.off)}>
                    <span className="kd-one-line">{chip.text}</span>
                  </Button>
                ))}
                {board.filters.add && (
                  <Button size="sm" className="tasks__add-filter" onClick={board.openFilter}>
                    {board.filters.add}
                  </Button>
                )}
              </>
            )}
          </div>
          <div className="tasks__head-trail" inert={view.headCover !== "none"}>
            {view.toolbar && <Segmented size="sm" className="tasks__by" ariaLabel={TREE_WORDS.by} options={LIST_BY} value={board.by} onChange={board.groupBy} />}
            {view.toolbar && (
              <Button size="sm" variant="primary" pressed={board.composing} onClick={board.toggleCompose} disabled={view.newTaskDisabled}>
                {DIALOG_WORDS.newTask}
              </Button>
            )}
            {view.toolbar && (
              <Button size="sm" title={SPOTLIGHT_WORDS.tip} label={SPOTLIGHT_WORDS.tip} onClick={board.openSpotlight}>
                {SPOTLIGHT_WORDS.button}
              </Button>
            )}
            <CloseButton label={DIALOG_WORDS.close} onClick={onClose} />
          </div>
        </div>

        {refused("head")}
        {view.saving?.at === "head" && saving}
        {board.restore !== null && (
          <div className="tasks__restore">
            <Button onClick={board.askRestore}>{board.restore.label}</Button>
          </div>
        )}
        {/* Restoring is the person's act alone, and it is confirmed. */}
        {board.restoreConfirm !== null && (
          <ConfirmDialog
            title={board.restoreConfirm.title}
            message={board.restoreConfirm.message}
            confirmLabel={board.restoreConfirm.confirm}
            cancelLabel={board.restoreConfirm.cancel}
            onConfirm={board.confirmRestore}
            onCancel={board.cancelRestore}
          />
        )}

        {view.toolbar &&
          board.searchNotes.map((note) => (
            <p key={note} className="tasks__muted tasks__search-note" role="status">
              {note}
            </p>
          ))}
        {view.body.kind === "placeholder" ? (
          <Placeholder view={view.body} />
        ) : (
          <div className="tasks__stage">
            {view.body.main?.kind === "empty" && (
              <div className="tasks__main">
                <Placeholder view={view.body.main} onClear={board.clearQuery} />
              </div>
            )}
            {view.body.main?.kind === "list" && (
              <div className="tasks__main tasks__main--list">
                {board.top && <TreeTopLine top={board.top} onUp={board.goUp} />}
                <TaskList
                  // A team's own list, or that of all, in either view and
                  // from either top: another opens at its start, with no row
                  // of this one held and its folds not played.
                  key={board.listedAs}
                  label={view.listLabel}
                  items={board.listItems}
                  placedAt={board.placedAt}
                  stays={board.listStays}
                  returnTo={board.returned?.list ?? null}
                  onPlace={board.onListPlace}
                  drag={board.drag}
                  hover={board.hover}
                  echo={board.dropEcho}
                  folds={board.folds}
                  onSelect={board.select}
                  onOpen={board.openTask}
                  onFold={board.fold}
                  tree={board.by === "parent" ? { onFold: board.foldParent, onFoldClosed: board.foldClosed, onDown: board.startAt } : null}
                  onLabel={board.pickLabel}
                  agentAt={board.rowAgentAt}
                  glances={board.listGlances}
                  onPress={board.pressRow}
                  onHover={board.hoverGroup}
                  covered={view.rowsCovered}
                  focusRow={board.rowFocus}
                  onRowFocused={board.onRowFocused}
                />
              </div>
            )}
          </div>
        )}
        {/* The open task or the form: over the whole dialog's right side,
            its head included — under the dialog's own toolbar it showed a
            second close and a second row of controls beneath the first. */}
        {view.body.kind === "stage" && panel}
        {board.teamPick !== null && (
          <PickWindow
            view={board.teamPick}
            onPick={(team) => {
              board.selectTeam(team);
              return Promise.resolve({ ok: true });
            }}
            onClose={board.closeLayer}
            step={board.back && { of: null, onBack: board.back }}
          />
        )}
        {board.newTaskTeamPick !== null && (
          <PickWindow
            view={board.newTaskTeamPick}
            onPick={(team) => {
              board.pickNewTaskTeam(team);
              return Promise.resolve({ ok: true });
            }}
            onClose={board.closeLayer}
            step={board.back && { of: null, onBack: board.back }}
          />
        )}
        {board.spotlight !== null && <SpotlightWindow tasks={tasks} {...board.spotlight} onPick={board.pickInSpotlight} onClose={board.closeLayer} />}
        {board.found?.acts && (
          <PickWindow key={board.found.card.id} view={board.found.acts} onPick={board.found.pick} startsOn={board.found.startsOn} onClose={board.closeLayer} step={board.back && { of: null, onBack: board.back }} />
        )}
        {board.found && (
          <TaskWindows
            view={board.found.card}
            layer={board.found.layer}
            onOpenLayer={board.found.open}
            onCloseLayer={board.closeLayer}
            onBack={board.back}
            measureLabel={board.measureLabel}
            agentAt={board.found.agentAt}
            onPick={board.pick}
            onLinkAs={board.linkAs}
            onLink={board.link}
            onMakeLinked={board.makeLinked}
            onDuplicate={board.duplicate}
            onTransfer={board.transfer}
            transferring={board.transferring}
            onDropTransfer={() => {
              if (saysTransferRefused(view.refusal)) board.dismissRefusal();
              board.closeLayer();
            }}
            transferRefusal={view.refusal?.at === "confirm" && <BoardLine tone="field" words={view.refusal.words} onDismiss={board.dismissRefusal} />}
          />
        )}
        {board.filterPick !== null && (
          <PickWindow
            view={board.filterPick}
            onPick={(value) => {
              board.filterBy(filterOf(value));
              return Promise.resolve({ ok: true });
            }}
            onClose={board.closeLayer}
            step={board.back && { of: null, onBack: board.back }}
          />
        )}
      </div>
    </ModalOverlay>
  );
}

const LIST_BY: readonly SegmentedOption<TasksBy>[] = [
  { value: "status", label: TREE_WORDS.byStatus },
  { value: "parent", label: TREE_WORDS.byParent },
];

/** Over a tree that starts at a task: the way back up. */
function TreeTopLine({ top, onUp }: { top: TopView; onUp(uid: string | null): void }) {
  const { up } = top;
  return (
    <div className="tasks__top">
      {up && (
        <Button size="sm" className="tasks__top-up" label={up.label} onClick={() => onUp(up.uid)}>
          <BackIcon />
          <span dir="auto">{up.title}</span>
        </Button>
      )}
      <Button size="sm" className="tasks__top-all" onClick={() => onUp(null)}>
        {TREE_WORDS.all}
      </Button>
    </div>
  );
}

/** Words in place of the list: a title, a line under it, and what brings the
 * list back. */
function Placeholder({ view, onClear }: { view: PlaceholderView; onClear?(): void }) {
  return (
    <div className="tasks__placeholder">
      <span className={view.titleClassName} role={view.titleRole}>
        {view.title}
      </span>
      {view.hint && <span>{view.hint}</span>}
      {view.clear !== null && onClear && (
        <Button size="sm" onClick={onClear}>
          {view.clear}
        </Button>
      )}
    </div>
  );
}
