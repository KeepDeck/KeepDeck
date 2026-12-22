import { Fragment, useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { DisclosureChevron, Dropdown, MenuButton, PlusIcon, StatusBar, StatusRing } from "@keepdeck/ui-kit";
import type { CommentDraft } from "../../app/tasks/boardMemory";
import type { TaskSessionReads } from "../../app/tasks/useTaskSessions";
import type { CappedField } from "../../ipc/generated/tasks/CappedField";
import type { LabelMeasure } from "../../ipc/generated/tasks/LabelMeasure";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import {
  DIALOG_WORDS,
  FIELD_WORDS,
  TASK_DETAIL_WORDS,
  pickedPriority,
  pickedStatus,
  taskDetailClassName,
  briefChangesOnce,
  renamedTitle,
  cardRowEstimate,
  menuActionDisabled,
  cardRowKey,
  commentRowKey,
  cardRows,
  SESSIONS_ROW_KEY,
  TASK_SESSIONS_WORDS,
  type AgentAt,
  type CardField,
  type CardLayer,
  type CardRow,
  type FeedChange,
  type FeedRun,
  type HandInWords,
  type PaletteKind,
  type Piece,
  type RefusalView,
  type ReturnPlace,
  type ShownLayer,
  type TaskAction,
  type TaskDetailView,
  type TaskSessionsView,
  type TrailPlace,
  type TrailStep,
  type TrailView,
  type Written,
} from "../../presentation/tasks";
import { Button } from "../../ui/Button";
import { TipButton } from "../../ui/TipButton";
import { BackIcon, CloseIcon, ForwardIcon, GoToIcon, MaximizeIcon, RestoreIcon } from "@keepdeck/ui-kit/icons";
import { BY_KEY } from "@keepdeck/ui-kit/focusShown";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { BoardLine } from "./BoardLine";
import { EpicChip } from "./EpicMarks";
import { MomentText } from "./MomentText";
import type { TeamSeat } from "../../domain/mail";
import { HolderLine } from "./HolderDot";
import { HandOverWords, TellButton } from "./TellButton";
import { Holder, PriorityMark } from "./RowMarks";
import { TaskLine, TaskRefs } from "./TaskRef";
import { TaskText } from "./TaskText";
import { PickField } from "../../ui/PickField";
import { RemoveButton } from "../../ui/RemoveButton";
import { useInlineRename } from "../../ui/useInlineRename";
import { useGrowingField } from "../../ui/useGrowingField";
import { TaskSessions } from "./TaskSessions";
import { TaskWindows } from "./TaskWindows";
import { TitleRename } from "./TitleRename";
import { TranscriptWindow } from "./TranscriptWindow";
import { useComposer } from "./useComposer";
import { useNewComments } from "./useNewComments";
import { placeOf, useReturn } from "./useReturn";
import { useReveal } from "./useReveal";

interface TaskDetailProps {
  view: TaskDetailView;
  /** The comment being written on this task, kept above the card. */
  commentDraft: CommentDraft;
  /** A capped field as it is typed, as the board measures it. */
  measure(field: CappedField, text: string): Promise<Measure>;
  /** A label as it is typed, as the board would keep it. */
  measureLabel(text: string): Promise<LabelMeasure>;
  /** Where a role of the team works, and the way there: Tasks closed, that
   * pane in front of the person. Not while a question or a notice of the
   * app stands over Tasks. */
  agentAt(role: string): AgentAt;
  onGoToPane(paneId: string): void;
  canGo: boolean;
  /** The task's number, typed for `role`, who runs the board of `seats`. */
  seats: readonly TeamSeat[];
  onTell(taskId: string, role: string, paneId: string): void;
  telling: boolean;
  /** The sessions the task is named in, more than fit unasked shown when
   * `open`; null when there are none. */
  sessionsOf(open: boolean): TaskSessionsView | null;
  /** A page of a session's transcript. */
  transcript: TaskSessionReads["index"]["transcript"];
  /** Whom a task just made is for, while nobody was told of it: what to do
   * next is said. */
  handOver: { assignee: string | null } | null;
  /** Whether the task fills the stage; the head offers the way there and back. */
  wide: boolean;
  onToggleWide(): void;
  /** What is open over the task, if anything. */
  layer: ShownLayer | null;
  onOpenLayer(taskId: string, layer: CardLayer): void;
  onCloseLayer(): void;
  /** Back to the spotlight, from a window opened there; else null. */
  onBack: (() => void) | null;
  /** Copy this task as a fresh one, and open the copy. */
  onDuplicate(taskId: string): void;
  /** A copy is on its way: the control waits. */
  copying: boolean;
  /** Hand this task to another team. */
  onTransfer(taskId: string, teamId: string): void;
  /** It is on its way: its confirm waits for what the board says. */
  transferring: boolean;
  /** Put the task's key on the clipboard. */
  onCopyId(taskId: string): void;
  /** Give the task a new title. */
  onRename(taskId: string, title: string): Promise<Written>;
  /** The activity's heading: shut ⇄ open. */
  onToggleActivity(): void;
  /** The act refused last and where it is said, or null. */
  refusal: RefusalView | null;
  onDismissRefusal(): void;
  /** What the panel says first (`saving`), drawn. */
  lead: ReactNode;
  onClose(): void;
  onMove(taskId: string, to: TaskStatus): void;
  onPriority(taskId: string, priority: TaskPriority): void;
  /** The draft is cleared only once it is accepted — a refused comment must
   * not vanish with its refusal. */
  onComment(taskId: string, body: string): Promise<Written>;
  /** The way back and forward among the tasks opened from one another. */
  trail: TrailView | null;
  /** The link this card was left by, when it is come back to. Read as the
   * card mounts. */
  returnTo: ReturnPlace | null;
  onWalk(step: TrailStep): void;
  /** A link to another task was pressed, at `place` on this card. */
  onFollow(taskId: string, place: TrailPlace): void;
  /** A row of a pick pressed, `chosen` as it stood — or the × of what one
   * put on the card, which is a press on a chosen row. */
  onPick(taskId: string, palette: PaletteKind, value: string, chosen: boolean): Promise<Written>;
  onOpenArtifact(taskId: string, slug: string): void;
  /** Open an address a brief or a comment names, in the browser. */
  onOpenUrl(url: string): void;
  /** Open the new-task form with this epic picked. */
  onNewInEpic(epicId: string): void;
}

/** No line of the activity opened yet. */
const NONE_OPEN: ReadonlySet<string> = new Set();

/** The right panel: one task whole. Every word comes from the view; every
 * control emits an intent. */
export function TaskDetail({
  view,
  commentDraft,
  measure,
  measureLabel,
  agentAt,
  onGoToPane,
  canGo,
  seats,
  onTell,
  telling,
  sessionsOf,
  transcript,
  handOver,
  wide,
  onToggleWide,
  layer,
  onOpenLayer,
  onCloseLayer,
  onBack,
  onDuplicate,
  copying,
  onTransfer,
  transferring,
  onCopyId,
  onRename,
  onToggleActivity,
  refusal,
  onDismissRefusal,
  lead,
  onClose,
  onMove,
  onPriority,
  onComment,
  trail,
  returnTo,
  onWalk,
  onFollow,
  onPick,
  onOpenArtifact,
  onOpenUrl,
  onNewInEpic,
}: TaskDetailProps) {
  const composer = useComposer(view.id, commentDraft, measure, onComment);
  const { reveal, show } = useReveal();
  const { news, onFootChange, open: openNews } = useNewComments(view, show);
  const openPalette = (palette: PaletteKind) => onOpenLayer(view.id, { kind: "palette", palette });
  const takeOff = (palette: PaletteKind, value: string) => void onPick(view.id, palette, value, true);
  // Under a field at the card's edge a refusal would come out of sight: into
  // view as it arrives, and never as its row is drawn again by a scroll.
  const refusalLine = useRef<HTMLParagraphElement>(null);
  const refusedField = refusal?.at === "field" ? refusal.field : null;
  useEffect(() => refusalLine.current?.scrollIntoView({ block: "nearest" }), [refusedField, refusal?.words]);
  /** Why the last act in one of these fields was refused, under them. */
  const refusedIn = (...fields: CardField[]) =>
    refusal?.at === "field" && fields.includes(refusal.field) && <BoardLine tone="field" words={refusal.words} onDismiss={onDismissRefusal} lineRef={refusalLine} />;
  const tell = <TellButton seats={seats} agentAt={agentAt} held={!canGo} telling={telling} onTell={(role, paneId) => onTell(view.id, role, paneId)} />;
  const card = useRef<HTMLElement>(null);
  // The title edits in place — a double click on it, or Rename in the menu —
  // by the house's one inline-rename behaviour.
  const rename = useInlineRename((taskId, typed, from) => {
    const title = renamedTitle(from, typed);
    if (title === null) return;
    // Refused (past the cap, say): the field opens again on what was typed,
    // never dropping it, and says why. It is no edit only by the title the
    // task still has: pressed again as it is, it is asked again.
    void onRename(taskId, title).then((written) => {
      if (!written.ok) rename.start(taskId, typed, from);
    });
  });
  // Its field left by a key goes from the page with the keyboard: back to the
  // menu Rename is in.
  useLayoutEffect(() => {
    if (rename.leftByKey > 0) card.current?.querySelector<HTMLElement>(".tasks__detail-menu button")?.focus(BY_KEY);
  }, [rename.leftByKey]);
  /** An act of the menu: its window, or what it does at once. */
  const act = (action: TaskAction) => {
    if (action.opens !== null) onOpenLayer(view.id, action.opens);
    else if (action.id === "rename") rename.start(view.id, view.title);
    else if (action.id === "copy-id") onCopyId(view.id);
  };
  /** Its confirm put away, and with it why it was refused there. */
  const dropTransfer = () => {
    if (refusal?.at === "field" && refusal.field === "transfer") onDismissRefusal();
    onCloseLayer();
  };
  const showComment = (n: number) => show(commentRowKey(n));
  const commentField = useRef<HTMLTextAreaElement>(null);
  const newsBox = useRef<HTMLDivElement>(null);
  const activityId = useId();
  useGrowingField(commentField, composer.draft);
  const detach = view.parent?.detach ?? null;
  const epicDoor = view.parent?.open ?? null;
  const [openLines, setOpenLines] = useState<ReadonlySet<string>>(returnTo?.openLines ?? NONE_OPEN);
  const toggleLine = (key: string) =>
    setOpenLines((open) => {
      const next = new Set(open);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  // Asked while a brief's line is open; a keystroke or a scroll asks again.
  const [changesOf] = useState(briefChangesOnce);
  // Built once per view: a keystroke in the comment field re-renders the
  // card, and must not hand the list a new set of rows each time.
  const rows = useMemo(() => cardRows(view, openLines, sessionsOf(openLines.has(SESSIONS_ROW_KEY))), [view, openLines, sessionsOf]);
  // The rows a person's press moves are eased: the activity's, a run's and a brief's.
  const folds = useMemo(() => ({ activity: view.activity.open, openLines }), [view.activity.open, openLines]);
  useReturn(card, returnTo, view.detailsRead, show);
  const follow = useCallback((taskId: string, pressed: HTMLElement) => onFollow(taskId, { ...placeOf(pressed), openLines }), [onFollow, openLines]);
  const refs = useMemo(() => ({ refOf: view.refOf, onOpen: follow }), [view, follow]);
  const epicSign = useRef<HTMLSpanElement>(null);
  const rowContent = (row: CardRow) => {
    switch (row.kind) {
      case "story":
        return (
          <div className="tasks__card-story">
            {/* Two boxes, for the wide card's two columns. On the narrow one
                they are no boxes at all, and the brief is drawn between the
                key line and the other properties (tasks.css). */}
            <div className="tasks__card-props">
              {/* What a person changes most, on one line: what may be picked is
                  the transition table's answer, carried in the view. */}
              <dl className="tasks__keys">
                <div className="tasks__key">
                  <dt className="tasks__prop-label">{FIELD_WORDS.status}</dt>
                  <dd>
                    <Dropdown
                      ariaLabel={FIELD_WORDS.status}
                      options={view.statusOptions.map((option) => ({
                        value: option.value,
                        disabled: option.refusal !== null,
                        label: (
                          <span className="tasks__status-choice">
                            <StatusRing {...option.ring} />
                            {option.label}
                          </span>
                        ),
                      }))}
                      note={view.statusNote}
                      maxHeight={Infinity}
                      value={view.status}
                      onChange={(value) => {
                        const to = pickedStatus(view.status, value, view.statusOptions);
                        if (to !== null) onMove(view.id, to);
                      }}
                      variant="inline"
                    />
                  </dd>
                </div>
                <div className="tasks__key">
                  <dt className="tasks__prop-label">{FIELD_WORDS.assignee}</dt>
                  <dd className="tasks__holding">
                    <PickField name={FIELD_WORDS.assignee} value={view.assignee} look="inline" onOpen={() => openPalette("assignee")} />
                    {view.agent !== null && <HolderLine holder={agentAt(view.agent)} canGo={canGo} onGo={onGoToPane} />}
                  </dd>
                </div>
                <div className="tasks__key">
                  <dt className="tasks__prop-label">{FIELD_WORDS.priority}</dt>
                  <dd>
                    <Dropdown
                      ariaLabel={FIELD_WORDS.priority}
                      options={view.priorityOptions}
                      value={view.priority}
                      onChange={(value) => {
                        const to = pickedPriority(view.priority, value, view.priorityOptions);
                        if (to !== null) onPriority(view.id, to);
                      }}
                      variant="inline"
                    />
                  </dd>
                </div>
              </dl>
              {refusedIn("status", "assignee", "priority")}
              {/* The other properties: label on the left, the value — with its
                  picker and its adds — on the right. */}
              <dl className="tasks__props">
                {view.handIn?.place === "props" && (
                  <>
                    <dt className="tasks__prop-label">{view.handIn.words.label}</dt>
                    <dd className="tasks__hand-in">
                      <HandInLine words={view.handIn.words} onShowComment={showComment} />
                    </dd>
                  </>
                )}
                {view.parent && (
                  <>
                    <dt className="tasks__prop-label">{FIELD_WORDS.epic}</dt>
                    <dd className="tasks__epic-pick">
                      {view.parent.picks ? (
                        <PickField name={FIELD_WORDS.epic} value={view.parent.words} look="inline" onOpen={() => openPalette("epic")} />
                      ) : (
                        <span className="dropdown-text kd-one-line" title={view.parent.words}>
                          {view.parent.words}
                        </span>
                      )}
                      {view.parent.closed && <span className="tasks__epic-closed">{view.parent.closed}</span>}
                      {epicDoor && (
                        <span ref={epicSign} className="tasks__epic-door" data-task={epicDoor.id}>
                          <TipButton variant="ghost" size="sm" tip={epicDoor.label} onClick={() => epicSign.current && follow(epicDoor.id, epicSign.current)}>
                            <GoToIcon />
                          </TipButton>
                        </span>
                      )}
                      {detach && <RemoveButton label={detach.label} onClick={() => void onPick(view.id, "epic", detach.to, false)} />}
                    </dd>
                    {refusal?.at === "field" && refusal.field === "epic" && <dd className="tasks__props-refusal">{refusedIn("epic")}</dd>}
                  </>
                )}

                <dt className="tasks__prop-label">{TASK_DETAIL_WORDS.labels}</dt>
                <dd className="tasks__chips">
                  {view.labels.map((item) => (
                    <span key={item.label} className="kd-tag tasks__label--edit">
                      <span className="kd-one-line" title={item.label}>
                        {item.label}
                      </span>
                      <RemoveButton size="sm" label={item.removeLabel} onClick={() => takeOff("label", item.label)} />
                    </span>
                  ))}
                  <AddButton label={TASK_DETAIL_WORDS.addLabel} onClick={() => openPalette("label")} />
                  {refusedIn("label")}
                </dd>

                <dt className="tasks__prop-label">{TASK_DETAIL_WORDS.blockers}</dt>
                <dd className="tasks__chips">
                  {view.blockersEmpty ? (
                    <span className="tasks__muted">{view.blockersEmpty}</span>
                  ) : (
                    view.blockers.map((blocker) => (
                      <span key={blocker.id} className={`${blocker.className} tasks__blocker--edit`}>
                        {/* The chip opens the blocker; the cross lets it go. */}
                        <button type="button" className="tasks__link" data-task={blocker.id} title={blocker.title} onClick={(e) => follow(blocker.id, e.currentTarget)}>
                          <StatusRing {...blocker.ring} />
                          <LinkedTaskWords task={blocker} />
                        </button>
                        <RemoveButton size="sm" label={blocker.removeLabel} onClick={() => takeOff("blocked-by", blocker.id)} />
                      </span>
                    ))
                  )}
                  {view.canAddBlocker && <AddButton label={TASK_DETAIL_WORDS.addBlocker} onClick={() => openPalette("blocked-by")} />}
                  {refusedIn("blocked-by")}
                </dd>

                {view.unblocksShown && (
                  <>
                    <dt className="tasks__prop-label">{TASK_DETAIL_WORDS.unblocks}</dt>
                    <dd className="tasks__chips">
                      {view.unblocksEmpty && <span className="tasks__muted">{view.unblocksEmpty}</span>}
                      {view.unblocks.map((other) => (
                        <LinkedTaskTag key={other.id} task={other} onFollow={follow} />
                      ))}
                      {view.canAddDependant && <AddButton label={TASK_DETAIL_WORDS.addDependant} onClick={() => openPalette("blocks")} />}
                      {refusedIn("blocks")}
                    </dd>
                  </>
                )}

                {view.copies.map((row) => (
                  <Fragment key={row.label}>
                    <dt className="tasks__prop-label">{row.label}</dt>
                    <dd className="tasks__chips">
                      {row.tasks.map((other) => (
                        <LinkedTaskTag key={other.id} task={other} onFollow={follow} />
                      ))}
                      {row.gone && <span className="tasks__muted">{row.gone}</span>}
                    </dd>
                  </Fragment>
                ))}

                <dt className="tasks__prop-label">{TASK_DETAIL_WORDS.artifacts}</dt>
                <dd className="tasks__chips">
                  {view.artifacts.map((artifact) => (
                    <span key={artifact.slug} className="kd-tag kd-tag--outline tasks__tag--artifact">
                      {/* The title opens it; the slug is the durable half a
                          teammate is given. One the registry does not hold
                          still reads, and has nothing to open: it stays in the
                          keyboard's and a reader's way, as its tip says why. */}
                      <button
                        type="button"
                        className={artifact.className}
                        aria-disabled={!artifact.known}
                        title={artifact.openTitle}
                        onClick={artifact.known ? () => onOpenArtifact(view.id, artifact.slug) : undefined}
                      >
                        <span className="kd-two-lines">{artifact.title}</span>
                      </button>
                      {artifact.version !== null && <span className="tasks__artifact-version">{artifact.version}</span>}
                      <RemoveButton size="sm" label={artifact.detachLabel} onClick={() => takeOff("artifact", artifact.slug)} />
                    </span>
                  ))}
                  {view.canAttach ? (
                    <AddButton label={TASK_DETAIL_WORDS.addArtifact} onClick={() => openPalette("artifact")} />
                  ) : (
                    view.attachEmpty && (
                      <span className="tasks__muted" title={view.attachEmpty.title}>
                        {view.attachEmpty.text}
                      </span>
                    )
                  )}
                  {view.named !== null && (
                    <div className="tasks__named" role="group" aria-label={view.named.heading}>
                      <span className="tasks__muted">{view.named.heading}</span>
                      {view.named.artifacts.map((artifact) => (
                        <span key={artifact.slug} className="tasks__named-artifact">
                          <button type="button" className="tasks__link" title={artifact.openTitle} onClick={() => onOpenArtifact(view.id, artifact.slug)}>
                            {artifact.title}
                          </button>
                          <Button variant="ghost" size="sm" label={artifact.attachLabel} onClick={() => void onPick(view.id, "artifact", artifact.slug, false)}>
                            + {TASK_DETAIL_WORDS.attach}
                          </Button>
                        </span>
                      ))}
                    </div>
                  )}
                  {refusedIn("artifact")}
                </dd>
              </dl>
            </div>
            <div className="tasks__card-text">
              <div className="tasks__detail-main">
                {view.loading !== null && <p className="tasks__muted">{view.loading}</p>}
                {view.bodyEmpty !== null && <p className="tasks__muted">{view.bodyEmpty}</p>}
                {view.body !== null && <TaskText text={view.body} className="tasks__body" onOpenUrl={onOpenUrl} />}
              </div>
              {view.epic && (
                <section className="tasks__epic" aria-label={view.epic.heading}>
                  <h4 className="tasks__section tasks__epic-head">
                    {view.epic.heading}
                    <span className="tasks__epic-summary">{view.epic.progress.summary}</span>
                  </h4>
                  <StatusBar parts={view.epic.progress.parts} label={view.epic.progress.label} className="tasks__epic-bar tasks__epic-bar--wide" />
                  {view.epic.progress.composition !== null && <p className="tasks__epic-composition">{view.epic.progress.composition}</p>}
                  <div className="tasks__epic-tasks">
                    {view.epic.empty && <p className="tasks__muted">{view.epic.empty}</p>}
                    {view.epic.tasks.map((task) => (
                      <button key={task.id} type="button" className={task.className} data-task={task.id} onClick={(e) => follow(task.id, e.currentTarget)}>
                        <StatusRing {...task.ring} />
                        <code className="tasks__row-id">{task.id}</code>
                        <span className="tasks__row-title" dir="auto">
                          {task.title}
                        </span>
                        {task.priority && <PriorityMark mark={task.priority} />}
                        <Holder holder={task.holder} />
                      </button>
                    ))}
                    <div className="tasks__epic-add">
                      {view.epic.addNew && (
                        <Button size="sm" onClick={() => onNewInEpic(view.id)}>
                          <PlusIcon /> {view.epic.addNew}
                        </Button>
                      )}
                      {view.epic.addExisting && (
                        <Button size="sm" onClick={() => openPalette("epic-task")}>
                          <PlusIcon /> {view.epic.addExisting}
                        </Button>
                      )}
                      {refusedIn("epic-task")}
                    </div>
                  </div>
                </section>
              )}
            </div>
          </div>
        );
      case "comments":
        return (
          <div className="tasks__card-heading">
            {/* A real heading: the comments are rows of the card's one
                list, not a list of their own, so a reader reaches them by it. */}
            <h4 className="tasks__section">{TASK_DETAIL_WORDS.comments}</h4>
            {row.empty && <p className="tasks__muted">{row.empty}</p>}
          </div>
        );
      case "comment":
        return (
          <div className="tasks__card-cell">
            <div className="tasks__comment">
              <span className="tasks__comment-who">
                <b>{row.comment.who}</b> · {row.comment.name} · <MomentText moment={row.comment.at} />
              </span>
              <TaskText text={row.comment.body} className="tasks__comment-body" onOpenUrl={onOpenUrl} />
            </div>
          </div>
        );
      case "sessions":
        return <TaskSessions view={row.view} onToggle={() => toggleLine(cardRowKey(row))} onOpen={(session) => onOpenLayer(view.id, { kind: "session", row: session })} />;
      case "activity":
        return (
          <div className="tasks__card-heading tasks__card-heading--activity">
            <h4 className="tasks__card-heading-title">
              <button
                type="button"
                className="tasks__section tasks__section--toggle"
                aria-expanded={view.activity.open}
                onClick={onToggleActivity}
              >
                {view.activity.label}
                <DisclosureChevron open={view.activity.open} />
              </button>
            </h4>
          </div>
        );
      case "change":
        return <FeedChangeLine change={row.change} open={row.open} className={row.className} onToggle={() => toggleLine(cardRowKey(row))} />;
      case "brief":
        return (
          <div className={row.className}>
            <Segmented
              size="sm"
              className="tasks__brief-faces"
              ariaLabel={TASK_DETAIL_WORDS.briefFace}
              options={[
                { value: false, label: TASK_DETAIL_WORDS.briefChanges },
                { value: true, label: TASK_DETAIL_WORDS.briefVersion(row.brief.v) },
              ]}
              value={row.whole}
              onChange={() => toggleLine(cardRowKey(row))}
            />
            <div className="tasks__brief-was">
              {!row.whole ? (
                <BriefChanges pieces={changesOf(row.brief)} />
              ) : row.brief.was.trim() === "" ? (
                <p className="tasks__muted">{TASK_DETAIL_WORDS.noEarlierBrief(row.brief.v)}</p>
              ) : (
                <TaskText text={row.brief.was} className="" onOpenUrl={onOpenUrl} />
              )}
            </div>
          </div>
        );
      case "run":
        return <FeedRunLine run={row.run} open={row.open} onToggle={() => toggleLine(cardRowKey(row))} />;
    }
  };
  const renderRow = (row: CardRow) => <div data-row={cardRowKey(row)}>{rowContent(row)}</div>;
  return (
    <aside ref={card} className={taskDetailClassName(wide)} aria-label={TASK_DETAIL_WORDS.panel(view.id)}>
      <header className="tasks__detail-head">
        {lead}
        {refusal?.at === "card" && <BoardLine tone="alarm" words={refusal.words} onDismiss={onDismissRefusal} />}
        <div className="tasks__detail-line">
          <div className="tasks__detail-names">
            <StatusRing {...view.statusRing} />
            {view.kindChip && <EpicChip text={view.kindChip} />}
            <span className="tasks__detail-id kd-selectable">{view.id}</span>
            {/* The task's own menu stands with what names the task — its id
                and state, as Linear's beside the issue key — apart from the
                window's controls at the line's end. Bordered, not ghost: a
                ghost glyph went unseen. */}
            <MenuButton
              variant="secondary"
              size="sm"
              className="tasks__detail-menu"
              ariaLabel={view.menu.label}
              actions={view.menu.actions.map((action) => ({
                id: action.id,
                label: action.label,
                disabled: menuActionDisabled(action, copying),
                refusal: action.refusal ?? undefined,
                onSelect: () => act(action),
              }))}
            />
            {/* The line of a task to hand over has its own. */}
            {handOver === null && tell}
          </div>
          <span className="tasks__detail-tools">
            {/* An icon, explained by its tip — beside the close, its kin. */}
            <TipButton
              size="sm"
              tip={DIALOG_WORDS.wideTip(wide)}
              label={DIALOG_WORDS.expand}
              expanded={wide}
              onClick={onToggleWide}
            >
              {wide ? <RestoreIcon /> : <MaximizeIcon />}
            </TipButton>
            <TipButton size="sm" tip={DIALOG_WORDS.closeTip} label={TASK_DETAIL_WORDS.close} onClick={onClose}>
              <CloseIcon />
            </TipButton>
          </span>
        </div>
        <p className="tasks__detail-meta kd-selectable">
          {view.meta} · {view.stamp.words}
          {view.stamp.who && ` ${view.stamp.who}`} <MomentText moment={view.stamp.at} />
        </p>
        {trail && (
          <div className="tasks__trail">
            <TipButton size="sm" tip={trail.back.tip} disabled={trail.back.disabled} onClick={() => onWalk("back")}>
              <BackIcon />
            </TipButton>
            <TipButton size="sm" tip={trail.forward.tip} disabled={trail.forward.disabled} onClick={() => onWalk("forward")}>
              <ForwardIcon />
            </TipButton>
            {trail.from !== null && (
              <span className="kd-one-line" title={trail.from}>
                {trail.from}
              </span>
            )}
          </div>
        )}
        {rename.editing === view.id ? (
          <TitleRename rename={rename} measure={measure} refusal={refusedIn("title")} />
        ) : (
          <>
            <h3
              className={view.titleClassName}
              dir="auto"
              onDoubleClick={() => rename.start(view.id, view.title)}
            >
              {view.title}
            </h3>
            {refusedIn("title")}
          </>
        )}
        {view.handIn?.place === "head" && (
          <p className="tasks__hand-in">
            {view.handIn.words.label} <HandInLine words={view.handIn.words} onShowComment={showComment} />
          </p>
        )}
        {view.readRefusal !== null && (
          <p className="tasks__error kd-selectable" role="alert">
            {view.readRefusal}
          </p>
        )}
        <TaskWindows
          view={view}
          layer={layer}
          onOpenLayer={onOpenLayer}
          onCloseLayer={onCloseLayer}
          onBack={onBack}
          measureLabel={measureLabel}
          agentAt={agentAt}
          onPick={onPick}
          onDuplicate={onDuplicate}
          onTransfer={onTransfer}
          transferring={transferring}
          onDropTransfer={dropTransfer}
          transferRefusal={refusedIn("transfer")}
        />
        {layer?.kind === "session" && (
          <TranscriptWindow row={layer.row} transcript={transcript} back={TASK_SESSIONS_WORDS.back(view.id)} onClose={onCloseLayer} />
        )}
      </header>

      {/* Everything between the head and the comment field is ONE windowed
          list of rows of several kinds (task-280): only what is in view is
          drawn, however long the thread grows. A new task starts at the
          top, its thread read later than it opened or not; at the thread's
          foot, a new comment keeps it in sight. */}
      <TaskRefs value={refs}>
        <VirtualList
          key={view.id}
          items={rows}
          itemKey={cardRowKey}
          estimate={cardRowEstimate}
          render={renderRow}
          className="tasks__detail-body"
          item={{ className: "tasks__card-row" }}
          easeKey={folds}
          followEnd={view.detailsRead}
          onFootChange={onFootChange}
          revealKey={reveal.key}
          revealNth={reveal.nth}
          revealAt="start"
        />
      </TaskRefs>
      <div className="tasks__detail-composer">
        {/* On the seam, over the list's foot: it moves nothing. The box is
            always there, so a reader hears the button arrive. */}
        <div ref={newsBox} className="tasks__news" role="status">
          {news && (
            <Button
              size="sm"
              className="tasks__news-button"
              onClick={() => {
                // Pressed by key, it goes with the focus on it: the field
                // under it is the next stop.
                if (newsBox.current?.contains(document.activeElement)) commentField.current?.focus();
                openNews();
              }}
            >
              {news.words}
            </Button>
          )}
        </div>
        {handOver !== null && (
          <div className="tasks__hand-over">
            <p className="kd-selectable" role="status">
              <HandOverWords taskId={view.id} assignee={handOver.assignee} seats={seats} />
            </p>
            <div className="tasks__hand-over-ways">
              {tell}
              <Button size="sm" onClick={() => onCopyId(view.id)}>
                {TASK_DETAIL_WORDS.copyId(view.id)}
              </Button>
            </div>
          </div>
        )}
        <div className="tasks__composer-row">
          <div className="tasks__field tasks__field--grow">
            <textarea
              ref={commentField}
              rows={1}
              className="form__input tasks__comment-input"
              placeholder={TASK_DETAIL_WORDS.commentPlaceholder}
              aria-label={TASK_DETAIL_WORDS.comment}
              aria-describedby={`${activityId}-count`}
              value={composer.draft}
              onChange={(e) => composer.type(e.target.value)}
            />
            <span id={`${activityId}-count`} className={composer.count?.className}>
              {composer.count?.text}
            </span>
          </div>
          <Button onClick={composer.send} disabled={!composer.sendable}>
            {TASK_DETAIL_WORDS.comment}
          </Button>
        </div>
        {refusedIn("comment")}
      </div>
    </aside>
  );
}

/** A row's + — opens the picker that adds to it. */
function AddButton({ label, onClick }: { label: string; onClick(): void }) {
  return (
    <button type="button" className="tasks__add" aria-label={label} title={label} onClick={onClick}>
      <PlusIcon />
    </button>
  );
}

/** Who handed the task in, when, and what came of it; the comment that went
 * with it is a door to it. */
function HandInLine({ words, onShowComment }: { words: HandInWords; onShowComment(n: number): void }) {
  const { by, comment, at, then } = words;
  return (
    <>
      {by}
      {comment && (
        <>
          ,{" "}
          <button type="button" className="tasks__link tasks__hand-in-comment" onClick={() => onShowComment(comment.n)}>
            {comment.words}
          </button>
        </>
      )}{" "}
      · <MomentText moment={at} />
      {then && ` · ${then}`}
    </>
  );
}

/** One change; an edit of the brief opens the version it replaced. */
function FeedChangeLine({ change, open, className, onToggle }: { change: FeedChange; open: boolean; className: string; onToggle(): void }) {
  return (
    <div className={className}>
      <span className="tasks__log-who">{change.who}</span>{" "}
      {change.brief ? (
        <LineToggle text={change.text} open={open} onToggle={onToggle} />
      ) : (
        <span className="tasks__log-text">
          <TaskLine text={change.text} />
        </span>
      )}{" "}
      <span className="tasks__log-age">
        · <MomentText moment={change.at} />
      </span>
    </div>
  );
}

/** What an edit did to the brief, over its plain text. */
function BriefChanges({ pieces }: { pieces: readonly Piece[] }) {
  return (
    <p className="tasks__brief-changes kd-selectable">
      {pieces.map(({ kind, text }, at) => {
        const Part = kind === "added" ? "ins" : kind === "removed" ? "del" : "span";
        return <Part key={at}>{text}</Part>;
      })}
    </p>
  );
}

/** The words of a line that opens what stands under it. */
function LineToggle({ text, open, onToggle }: { text: string; open: boolean; onToggle(): void }) {
  return (
    <button type="button" className="tasks__log-open" aria-expanded={open} onClick={onToggle}>
      {text}
      <DisclosureChevron open={open} />
    </button>
  );
}

/** A run of edits: its line opens them under it, and folds them again. */
function FeedRunLine({ run, open, onToggle }: { run: FeedRun; open: boolean; onToggle(): void }) {
  return (
    <div className="tasks__log">
      <span className="tasks__log-who">{run.who}</span>{" "}
      <LineToggle text={run.text} open={open} onToggle={onToggle} />{" "}
      <span className="tasks__log-age">
        · <MomentText moment={run.at} />
      </span>
    </div>
  );
}

/** A task this one is linked to, as its field names it: the key, then the
 * title, which is cut after the second line. */
function LinkedTaskWords({ task }: { task: { id: string; title: string } }) {
  return (
    <span className="kd-two-lines">
      <span className="tasks__link-key">{task.id}</span> · {task.title}
    </span>
  );
}

/** A linked task with nothing to take off: the whole tag opens it. */
function LinkedTaskTag({ task, onFollow }: { task: { id: string; title: string }; onFollow(id: string, pressed: HTMLElement): void }) {
  return (
    <button type="button" className="kd-tag kd-tag--outline" data-task={task.id} title={task.title} onClick={(e) => onFollow(task.id, e.currentTarget)}>
      <LinkedTaskWords task={task} />
    </button>
  );
}
