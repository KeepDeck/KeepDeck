import { useRef, useState, type MouseEvent as ReactMouseEvent, type PointerEvent as ReactPointerEvent } from "react";
import {
  PANE_HEADER_WORDS,
  headerPressAct,
  opensHeaderMenu,
  paneTitleClass,
  paneWindowView,
  type HeaderPress,
  type KeyboardMark,
  type PaneHeaderView,
} from "../../presentation/paneHeaderView";
import type { PaneTaskView } from "../../presentation/tasks/paneTaskView";
import type { PaneStartView } from "../../presentation/sessionStartView";
import type { MinimizeRefusal } from "../../presentation/stage/minimize";
import { RenameInput } from "../../ui/RenameInput";
import { useInlineRename } from "../../ui/useInlineRename";
import { MaximizeIcon, MinimizeIcon, RestoreIcon } from "../../ui/icons";
import { YoloBadge } from "../../ui/badges";
import { CloseButton } from "../../ui/CloseButton";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { AgentGlyph, type AgentGlyphIcon } from "../../ui/AgentGlyph";
import { SubtasksBar } from "../tasks/SubtasksBar";
import { TaskBoxTip } from "../tasks/TaskBox";
import { PaneHeaderMenu } from "./PaneHeaderMenu";

export interface AgentPaneHeaderProps {
  /** Rename key — the editor survives a title change to the same pane. */
  paneId: string;
  title: string;
  start: PaneStartView;
  agentIcon?: AgentGlyphIcon | null;
  agentLabel?: string;
  focused: boolean;
  solo: boolean;
  /** What the header shows — status, state word, role, context — settled
   * by paneHeaderView; this header only maps it. */
  view: PaneHeaderView;
  yolo?: boolean;
  /** The task its agent is on, or null. */
  task: PaneTaskView | null;
  onOpenTask(taskId: string): void;
  /** The keyboard goes back to the pane: its task has gone from under it. */
  onGiveBack(): void;
  /** False while a modal or covering dock owns keyboard interaction — an
   * inline rename must not be left in flight underneath one. */
  keyboardFocusEnabled: boolean;
  /** How the title says where the keys go (`keyboardMark`). */
  mark: KeyboardMark;
  /** Why the pane may not be minimized (`minimizeRefusal`) — null when it
   * may. */
  minimize: MinimizeRefusal | null;
  /** On loan to the maximize the stage shows (`onShownLoan`): Keep on the
   * stage is offered. */
  keep: boolean;
  onRename(name: string): void;
  onStop?(): void;
  onRestartRunning?(): void;
  onMinimize(): void;
  onKeep(): void;
  onToggleFocus(): void;
  onClose(): void;
  /** The tile selected: a click on the bar that grabbed it, let go where
   * it was pressed. */
  onSelect(): void;
  /** The tile grabbed, to be moved: a press on the bar that grabs it. */
  onGrab(event: ReactPointerEvent): void;
}

/** The class of the field the name is renamed in. */
const RENAME_FIELD = "pane__rename";

/** A press on the bar as `headerPressAct` reads it: its button, whether
 * Control is held, and where it fell — on one of the bar's controls, or in
 * the field its name is renamed in. */
function pressOf(event: ReactMouseEvent): HeaderPress {
  const at = event.target instanceof Element ? event.target : null;
  return {
    button: event.button,
    ctrlKey: event.ctrlKey,
    onControl: at !== null && at.closest("button") !== null,
    inRename: at !== null && at.closest(`.${RENAME_FIELD}`) !== null,
  };
}

/** The press that opens the menu is the menu's alone: on a control, its
 * click does not do the control's act as well. */
function keepFromControls(event: ReactMouseEvent): void {
  if (!opensHeaderMenu(event)) return;
  event.preventDefault();
  event.stopPropagation();
}

/**
 * One pane's header bar: the status dot, identity (glyph, inline-renamable
 * title, the role after a quiet separator, then the task it is on, which a
 * press opens, and how many more, which opens the box of them all), and the cluster — the
 * state in words when it needs a person, context as plain text, YOLO, and
 * the window actions — and, at any width, the same acts in the menu a right
 * click on the bar opens (`paneWindowView`). A press on the bar selects
 * nothing and leaves the keys where they are; one that grabs the tile is
 * handed on to move it, and selects it once let go in place, as a click
 * (`headerPressAct`). Dumb by contract — the view arrives settled; the only
 * state here is the rename editor and where the menu was opened, which mean
 * nothing while the header is unmounted.
 */
export function AgentPaneHeader({
  paneId,
  title,
  start,
  agentIcon,
  agentLabel,
  focused,
  solo,
  view,
  yolo,
  task,
  onOpenTask,
  onGiveBack,
  keyboardFocusEnabled,
  mark,
  minimize,
  keep,
  onRename,
  onStop,
  onRestartRunning,
  onMinimize,
  onKeep,
  onToggleFocus,
  onClose,
  onSelect,
  onGrab,
}: AgentPaneHeaderProps) {
  // Inline rename of the header title ([F11]); empty commit = back to auto.
  const rename = useInlineRename(
    (_key, name) => onRename(name),
    keyboardFocusEnabled,
  );
  // A menu that survives a new run still names the one it opened for.
  const [menuAt, setMenuAt] = useState<{ x: number; y: number; restart?: () => void } | null>(null);
  const windowView = paneWindowView({
    canStop: !!onStop,
    canResumeOnRestart: !!menuAt?.restart && !!onRestartRunning,
    title, focused, solo, minimize, keep, task: task?.id ?? null, renaming: rename.editing !== null,
  });
  const { controls } = windowView;
  // The box of its tasks stands by the first of them.
  const taskRef = useRef<HTMLSpanElement | null>(null);
  // The browser's own tip only where the box does not come.
  const taskTip = task && task.box === null ? task.tip.join("\n") : undefined;
  return (
    <header
      className="pane__bar"
      title={start.title}
      // What a press on the bar does is `headerPressAct`'s: one that grabs
      // the tile hands it on to be moved.
      onPointerDown={(event) => {
        if (headerPressAct(pressOf(event)) === "grab") onGrab(event);
      }}
      // A press on the bar selects nothing and moves no focus — the keys
      // stay where they are; the menu, let go, puts the focus back where it
      // found it. Only the name's field takes it, as a field does.
      onMouseDown={(event) => {
        if (headerPressAct(pressOf(event)) !== "rename") event.preventDefault();
      }}
      // A grab let go where it was pressed is a click, which selects the
      // tile; one that moved it ends in a drop, whose click the drag
      // manager swallows.
      onClick={(event) => {
        if (headerPressAct(pressOf(event)) === "grab") onSelect();
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        if (windowView.menuOpens) setMenuAt({ x: event.clientX, y: event.clientY, restart: onRestartRunning });
      }}
    >
      <div className="pane__identity" onClickCapture={keepFromControls}>
        <span
          className={`pane__status pane__status--${view.status.tone}`}
          role="img"
          aria-label={view.status.label}
          title={view.status.tooltip}
        />
        <span className="pane__agent" title={agentLabel}>
          <AgentGlyph icon={agentIcon} />
        </span>
        {rename.editing !== null ? (
          <RenameInput
            rename={rename}
            className={RENAME_FIELD}
            label={PANE_HEADER_WORDS.renameField}
            contained
          />
        ) : (
          <span
            className={paneTitleClass(mark)}
            title={PANE_HEADER_WORDS.renameHint}
            onDoubleClick={() => rename.start(paneId, title)}
          >
            {title}
          </span>
        )}
        {view.role && (
          <span className="pane__role" title={view.role.title}>
            {/* A real, silent separator INSIDE the role: generated content
                would be read aloud, and a sibling would be one more fixed
                item the collapse ladder has to count. */}
            <span className="pane__sep" aria-hidden>
              {PANE_HEADER_WORDS.separator}
            </span>
            <span className="pane__role-text">{view.role.text}</span>
          </span>
        )}
        {task && (
          // The key, the count and the bar are one place for the pointer: it
          // shows the box of all its tasks, or, with the one, the tip.
          <TaskBoxTip view={task.box} onOpen={onOpenTask} className="pane__task-place" by={taskRef} giveBack={onGiveBack}>
            {(opener) => (
              <>
                <span ref={taskRef} className="pane__task">
                  <button type="button" className="pane__task-open" title={taskTip} aria-label={task.label} onClick={() => onOpenTask(task.id)}>
                    <StatusRing {...task.ring} />
                    <span className="pane__task-key kd-one-line">{task.id}</span>
                  </button>
                  {task.more && (
                    <button type="button" className="pane__task-more" aria-label={task.more.label} {...opener}>
                      {task.more.text}
                    </button>
                  )}
                </span>
                {task.progress && (
                  // For the pointer alone: the task's own button is the one the
                  // keys reach, and says all of it to a reader.
                  <span className="pane__task-done" aria-hidden>
                    <button type="button" className="pane__task-bar" tabIndex={-1} title={taskTip} onClick={() => onOpenTask(task.id)}>
                      <SubtasksBar progress={task.progress} untitled={task.box !== null} />
                    </button>
                  </span>
                )}
              </>
            )}
          </TaskBoxTip>
        )}
        {rename.editing === null && (
          <span className="pane__start">
            <span>{start.label}</span>
            <span className="pane__start-path"><bdi dir="ltr">{start.value}</bdi></span>
          </span>
        )}
      </div>
      <div className="pane__actions" onClickCapture={keepFromControls}>
        {view.stateWord && (
          <span className={`pane__state pane__state--${view.status.tone}`} title={view.status.tooltip}>
            {view.stateWord}
          </span>
        )}
        {view.ctx && (
          <span className={`pane__ctx pane__ctx--${view.ctx.level}`} title={view.ctx.title}>
            {view.ctx.label}
          </span>
        )}
        {yolo && <YoloBadge className="pane__yolo" />}
        {controls.minimize && (
          <button
            type="button"
            // The modifier is load-bearing: the narrow-header cascade hides
            // minimize by this class (pane.css) while maximize stays.
            className="pane__action pane__action--minimize"
            onClick={onMinimize}
            title={controls.minimize.tip}
            aria-label={controls.minimize.label}
          >
            <MinimizeIcon />
          </button>
        )}
        {controls.keep && (
          <button
            type="button"
            className="pane__action pane__action--keep"
            onClick={onKeep}
            title={controls.keep.tip}
          >
            {controls.keep.label}
          </button>
        )}
        {controls.spotlight && (
          <button
            type="button"
            className="pane__action"
            onClick={onToggleFocus}
            title={controls.spotlight.tip}
            aria-label={controls.spotlight.label}
          >
            {controls.spotlight.restore ? <RestoreIcon /> : <MaximizeIcon />}
          </button>
        )}
        <CloseButton label={controls.close.label} onClick={onClose} />
      </div>
      {menuAt && (
        <PaneHeaderMenu
          view={windowView}
          at={menuAt}
          acts={{
            openTask: () => task && onOpenTask(task.id),
            maximize: onToggleFocus,
            minimize: onMinimize,
            stop: () => onStop?.(),
            restart: () => menuAt.restart?.(),
            close: onClose,
          }}
          onClose={() => setMenuAt(null)}
        />
      )}
    </header>
  );
}
