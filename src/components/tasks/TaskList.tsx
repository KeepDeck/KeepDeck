import { useId, type ReactNode, type PointerEvent as ReactPointerEvent } from "react";
import { IntoIcon, LockIcon } from "@keepdeck/ui-kit/icons";
import { DisclosureChevron } from "@keepdeck/ui-kit/DisclosureChevron";
import { pictureProps } from "@keepdeck/ui-kit/pictureProps";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import type { ListPlace } from "@keepdeck/ui-kit/useListPlace";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { headingAt } from "@keepdeck/ui-kit/listHeading";
import type { FocusHow } from "@keepdeck/ui-kit/focusShown";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { TipLines } from "../../ui/TipLines";
import { Tooltip } from "../../ui/Tooltip";
import { EpicChip } from "./EpicMarks";
import { SubtasksBar } from "./SubtasksBar";
import { Marked } from "../../ui/Marked";
import { Holder, PriorityMark } from "./RowMarks";
import { TaskGlance } from "./TaskGlance";
import type { GlanceSource } from "../../app/tasks/useGlance";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import {
  headingNote,
  levelClassName,
  isListHeading,
  isListWork,
  listHeadingDropClassName,
  listRowClassName,
  listWorkDropClassName,
  rowGrip,
  workAt,
  LIST_HEAD_ESTIMATE_PX,
  listItemEstimate,
  listItemKey,
  QUERY_WORDS,
  TREE_WORDS,
  type AgentAt,
  type HoldSign,
  type RowGrip,
  type DragState,
  type DropEcho,
  type CardShown,
  type ListClosed,
  type ListHeading,
  type ListItem,
  type ListWork,
  type RowLead,
  type TaskRowView,
} from "../../presentation/tasks";

/** What the controls of a tree do. */
export interface TreeActs {
  /** The subtasks of the task `uid`, folded or unfolded. */
  onFold(uid: string): void;
  /** A line of closed tasks, opened or shut. */
  onFoldClosed(key: string): void;
  /** The list to start at the task `uid`. */
  onDown(uid: string): void;
}

interface TaskListProps {
  items: ListItem[];
  /** The drag in flight: a row is picked up, and a group — its heading or
   * any of its rows — is a drop target. */
  drag: DragState;
  /** The group the pointer is over while a task is in flight. */
  hover: TaskStatus | null;
  /** Where the task dropped last went, said in the heading of its group. */
  echo: DropEcho | null;
  /** Row `id` pressed by `event`, held at `grip`. */
  onPress(event: PointerEvent, id: string, grip: RowGrip): void;
  onHover(status: TaskStatus | null): void;
  /** The task open, or left for the form over its card: its row is brought
   * into view as this becomes another. */
  placedAt: string | null;
  /** …but not now: it was opened by its name in the list. */
  stays: boolean;
  /** Where the list was when the open task was left, on the way back to it:
   * the list goes there over showing the row; null once it stands there. */
  returnTo: ListPlace | null;
  onPlace(place: ListPlace): void;
  onSelect(id: string): void;
  /** A blocker was pressed in the box of a row's sign, or the sign, which
   * opens the row's own task to `show` them; or the heading of a piece of
   * work, which opens its topmost parent. */
  onOpen(id: string, show?: CardShown): void;
  onFold(status: TaskStatus): void;
  /** The items are a tree's, with no groups: nothing is pinned over them.
   * One list is a tree, or is not, for its life. */
  tree: TreeActs | null;
  /** A label clicked on a row: narrow the view to it. */
  onLabel(label: string): void;
  /** Where a role of a row's team works. */
  agentAt(role: string, teamId: string): AgentAt;
  /** The parent a work's heading names, at a glance. */
  glances: GlanceSource;
  /** What the list is called, for a reader. */
  label: string;
  /** The person's folds as one token: a change of
   * it, and only that, eases the list and holds the folded row in place
   * (VirtualList easeKey). Only the person's folds write it. */
  folds: unknown;
  /** A panel lies over the rows' ends: their labels and signs are no Tab
   * stops. */
  covered: boolean;
  /** The row to give the keyboard; `onRowFocused` once it has it. */
  focusRow: { key: string; how: FocusHow } | null;
  onRowFocused(): void;
}

/** The tracker's list: a heading per status, in it one per piece of work —
 * both pinned while their rows scroll — and one line per task; or the tasks
 * under one another. Windowed. */
export function TaskList({ label, items, placedAt, stays, returnTo, onPlace, drag, hover, echo, folds, onSelect, onOpen, onFold, tree, onLabel, agentAt, glances, onPress, onHover, covered, focusRow, onRowFocused }: TaskListProps) {
  // A group answers the pointer wherever it is under it: its heading, or
  // one of its rows. A release drops on the group it last named.
  // It names itself too, for a list that scrolls under a still pointer.
  const dropTarget = (status: TaskStatus | null) =>
    status !== null && {
      "data-drop-group": status,
      onPointerOver: () => onHover(status),
      onPointerLeave: () => onHover(null),
    };
  return (
    <VirtualList
      items={items}
      itemKey={listItemKey}
      estimate={listItemEstimate}
      className="tasks__list"
      // A list for a reader: Safari takes a list's role from one with no
      // marks, so it is said.
      spacer={{ as: "ul", className: "tasks__list-rows" }}
      item={{ as: "li", className: "tasks__list-item" }}
      role="list"
      ariaLabel={label}
      revealKey={placedAt}
      revealStays={stays}
      goTo={returnTo}
      onPlace={onPlace}
      focusItem={focusRow}
      onItemFocused={onRowFocused}
      easeKey={folds}
      sticky={tree ? undefined : [{
        className: "tasks__list-pinned",
        height: LIST_HEAD_ESTIMATE_PX,
        heads: isListHeading,
        // The pinned heading stands over the group's own: it takes a drop
        // as the group does, and is the pointer's alone — the real heading
        // is the one the keyboard and a reader reach, never a second.
        render: (first) => {
          const heading = headingAt(items, first, isListHeading);
          return (
            heading && (
              <GroupHeading
                // A status's own button: scrolled to another group under a
                // still pointer, the heading is a new element, not this
                // one relabelled with the old group's hover.
                key={heading.status}
                heading={heading}
                note={headingNote(heading, echo)}
                className={listHeadingDropClassName(heading, drag, hover)}
                onFold={onFold}
                pinned
                {...dropTarget(heading.status)}
              />
            )
          );
        },
      }, {
        className: "tasks__work-pinned",
        heads: isListWork,
        render: (first) => {
          const work = workAt(items, first);
          return work && <WorkHeading key={work.key} work={work} className={listWorkDropClassName(work, drag, hover)} onOpen={onOpen} glances={glances} pinned {...dropTarget(work.status)} />;
        },
      }]}
      render={(item) =>
        item.kind === "head" ? (
          <GroupHeading
            heading={item}
            note={headingNote(item, echo)}
            className={listHeadingDropClassName(item, drag, hover)}
            onFold={onFold}
            {...dropTarget(item.status)}
          />
        ) : item.kind === "work" ? (
          <WorkHeading work={item} className={listWorkDropClassName(item, drag, hover)} onOpen={onOpen} glances={glances} {...dropTarget(item.status)} />
        ) : item.kind === "closed" ? (
          <ClosedLine line={item} onFold={tree?.onFoldClosed} />
        ) : (
          // The row's own control takes a press anywhere on it (tasks.css);
          // its labels and blockers are controls beside it, over its ground —
          // never a button inside a button.
          <div
            className={listRowClassName(item, drag, hover)}
            {...dropTarget(item.status)}
          >
            {item.branch?.lead && tree && <RowLeadButton id={item.line.id} lead={item.branch.lead} tree={tree} />}
            <TaskRowLine
              line={item.line}
              mark={item.mark}
              open={{
                pressed: item.open,
                onPointerDown: item.status === null ? undefined : (event) => {
                  // The ghost is the row whole: measured from the row, not
                  // from its open control.
                  const row = event.currentTarget.closest(".tasks__row") ?? event.currentTarget;
                  onPress(event.nativeEvent, item.line.id, rowGrip(row.getBoundingClientRect(), event.clientX, event.clientY));
                },
                onClick: () => onSelect(item.line.id),
              }}
              onLabel={onLabel}
              onOpen={onOpen}
              agentAt={agentAt}
              covered={covered}
            />
          </div>
        )
      }
    />
  );
}

function GroupHeading({
  heading,
  note,
  className,
  onFold,
  pinned = false,
  ...drop
}: {
  heading: ListHeading;
  note: string | null;
  className: string;
  onFold(status: TaskStatus): void;
  pinned?: boolean;
  "data-drop-group"?: TaskStatus;
  onPointerOver?(): void;
  onPointerLeave?(): void;
}) {
  // A heading for a reader; the pinned one is a picture of it.
  const Box = pinned ? "div" : "h3";
  return (
    <Box className="tasks__group-box" {...drop}>
      <button
        type="button"
        className={className}
        // Where the walk by keys goes on from, as on a row.
        data-item-focus={pinned ? undefined : heading.key}
        aria-expanded={pinned ? undefined : !heading.folded}
        aria-hidden={pinned || undefined}
        tabIndex={pinned ? -1 : undefined}
        onClick={() => onFold(heading.status)}
      >
        <DisclosureChevron open={!heading.folded} />
        <StatusRing {...heading.ring} />
        <span className="tasks__group-label">{heading.label}</span>
        <span className="tasks__group-count">{heading.count}</span>
        {note !== null && <span className="tasks__group-note kd-one-line">{note}</span>}
      </button>
    </Box>
  );
}

/** The control in a tree row's indent: it folds what is under the task, or
 * makes the task the top of the list. */
function RowLeadButton({ id, lead, tree }: { id: string; lead: RowLead; tree: TreeActs }) {
  const button = (label: string, act: () => void, picture: ReactNode, expanded?: boolean) => (
    <button type="button" className="tasks__row-lead" aria-label={label} title={label} aria-expanded={expanded} onClick={act}>
      {picture}
    </button>
  );
  return lead.kind === "fold"
    ? button(TREE_WORDS.fold(id), () => tree.onFold(lead.uid), <DisclosureChevron open={lead.open} />, lead.open)
    : button(TREE_WORDS.down(id), () => tree.onDown(lead.uid), <IntoIcon />);
}

/** The closed tasks of one place in a tree, in a line that opens them. */
function ClosedLine({ line, onFold }: { line: ListClosed; onFold?(key: string): void }) {
  return (
    <button type="button" className={`tasks__closed ${levelClassName(line.level)}`} data-item-focus={line.key} aria-expanded={!line.folded} onClick={() => onFold?.(line.key)}>
      <span className="tasks__row-lead">
        <DisclosureChevron open={!line.folded} />
      </span>
      {line.label}
    </button>
  );
}

/** The heading of a piece of work inside a group: a press opens its topmost
 * parent, and the pointer rested on it shows that one at a glance. */
function WorkHeading({
  work,
  className,
  onOpen,
  glances,
  pinned = false,
  ...drop
}: {
  work: ListWork;
  className: string;
  onOpen(id: string): void;
  glances: GlanceSource;
  pinned?: boolean;
  "data-drop-group"?: TaskStatus;
  onPointerOver?(): void;
  onPointerLeave?(): void;
}) {
  // As a group's: a heading for a reader, the pinned one a picture of it.
  const Box = pinned ? "div" : "h4";
  const { opens } = work;
  const words = (
    <>
      <span className="tasks__work-title" dir="auto">
        {work.title}
      </span>
      {work.count && (
        // The glance is the one tip here.
        <span className="tasks__work-count" {...pictureProps(work.count.label)} title={undefined}>
          {work.count.text}
        </span>
      )}
      {work.team !== null && <span className="tasks__work-team">{work.team}</span>}
    </>
  );
  return (
    <Box className="tasks__group-box" {...drop}>
      {opens === null ? (
        <span className={className} aria-hidden={pinned || undefined}>
          {words}
        </span>
      ) : (
        <button type="button" className={className} data-item-focus={pinned ? undefined : work.key} aria-hidden={pinned || undefined} tabIndex={pinned ? -1 : undefined} onClick={() => onOpen(opens)}>
          <Tooltip className="tasks__work-words" hold tipClassName="tasks__glance" delayMs={BAR_TIP_DELAY_MS} tip={<TaskGlance id={opens} glances={glances} />}>
            {words}
          </Tooltip>
        </button>
      )}
    </Box>
  );
}

/**
 * What a row shows: priority, status, id, title and every label, then what
 * holds it, how far its tasks have come, who has it and how long it has
 * stood in its status. The list draws it
 * with its labels and blockers as controls; the drag's ghost draws the
 * same line as a picture (no handlers) — the row in flight IS the row.
 */
export function TaskRowLine({
  line,
  mark = null,
  open,
  onLabel,
  onOpen,
  agentAt,
  covered = false,
}: {
  line: TaskRowView;
  /** Why it stands where it does, when that is not its place. */
  mark?: string | null;
  /** The row's own control — absent on the ghost, a picture. */
  open?: {
    pressed: boolean;
    /** Absent on one that is not dragged. */
    onPointerDown?(event: ReactPointerEvent<HTMLButtonElement>): void;
    onClick(): void;
  };
  onLabel?(label: string): void;
  onOpen?: TaskListProps["onOpen"];
  agentAt(role: string, teamId: string): AgentAt;
  /** Its labels and signs lie under a panel. */
  covered?: boolean;
}) {
  const tabIndex = covered ? -1 : undefined;
  const head = (
    <>
      <span className="tasks__row-mark">{line.priority && <PriorityMark mark={line.priority} />}</span>
      <StatusRing {...line.ring} />
      <code className="tasks__row-id">{line.id}</code>
      {line.chip !== null && <EpicChip text={line.chip} />}
      {/* Before the title: the open card lies over the row's other end. */}
      {mark !== null && <span className="tasks__row-now">{mark}</span>}
      <span className="tasks__row-text">
        <span className="tasks__row-title" dir="auto">
          {line.found?.title ? <Marked pieces={line.found.title} /> : line.title}
        </span>
        {line.found?.text && (
          <span className="tasks__row-found">
            <span className="tasks__row-place">{line.found.text.place}</span> <bdi><Marked pieces={line.found.text.pieces} /></bdi>
          </span>
        )}
      </span>
    </>
  );
  return (
    <>
      <span className="tasks__row-main">
        {open ? (
          <button
            type="button"
            className="tasks__row-open"
            data-item-focus={line.id}
            aria-pressed={open.pressed}
            onPointerDown={open.onPointerDown}
            onClick={open.onClick}
          >
            {head}
          </button>
        ) : (
          <span className="tasks__row-open">{head}</span>
        )}
        {(line.team !== null || line.labels.length > 0) && (
          <span className="tasks__row-labels">
            {line.team !== null && <span className="tasks__row-team">{line.team}</span>}
            {line.labels.map((name) =>
              onLabel ? (
                <button key={name} type="button" tabIndex={tabIndex} className="kd-tag tasks__row-label" aria-label={QUERY_WORDS.pickLabel(name)} onClick={() => onLabel(name)}>
                  {name}
                </button>
              ) : (
                <span key={name} className="kd-tag tasks__row-label">
                  {name}
                </span>
              ),
            )}
          </span>
        )}
      </span>
      {line.signs.length > 0 && (
        <span className="tasks__row-control tasks__row-signs">
          {line.signs.map((sign) => {
            const { className, picture } = SIGN_LOOK[sign.by];
            return onOpen ? (
              <Tooltip key={sign.by} hold tipClassName="tasks__blockers" tip={<HoldBox sign={sign} onOpen={onOpen} />} delayMs={BAR_TIP_DELAY_MS}>
                <button type="button" tabIndex={tabIndex} className={className} aria-label={sign.label} onClick={() => onOpen(line.id, sign.shows)}>
                  {picture ?? sign.text}
                </button>
              </Tooltip>
            ) : (
              <span key={sign.by} className={className}>
                {picture ?? sign.text}
              </span>
            );
          })}
        </span>
      )}
      {line.progress && <SubtasksBar progress={line.progress} />}
      <Holder holder={line.holder} agent={line.agent === null ? null : agentAt(line.agent, line.teamId)} />
      <Tooltip className="tasks__row-control tasks__row-age" tip={<TipLines lines={line.age.lines} />} delayMs={BAR_TIP_DELAY_MS}>
        <span role="img" aria-label={line.age.said}>
          {line.age.text}
        </span>
      </Tooltip>
    </>
  );
}

/** How each sign is drawn: the blockers in words, the parent's hold as a quiet
 * lock. */
const SIGN_LOOK: Record<HoldSign["by"], { className: string; picture: ReactNode }> = {
  blockers: { className: "kd-tag kd-tag--outline tasks__tag--blocking", picture: null },
  parent: { className: "tasks__row-lock", picture: <LockIcon /> },
};

/** Every task the sign folds, each opened by a press. The pointer's alone:
 * by the keyboard the sign's own press leads to them on the card. */
function HoldBox({ sign, onOpen }: { sign: HoldSign; onOpen(id: string): void }) {
  const headId = useId();
  return (
    <div role="group" aria-labelledby={headId}>
      <p id={headId} className="tasks__blockers-head">
        {sign.head}
      </p>
      {sign.rows.map((row) => (
        <button key={row.id} type="button" tabIndex={-1} className="tasks__link-open" onClick={() => onOpen(row.id)}>
          <StatusRing {...row.ring} untitled />
          <code className="tasks__row-id">{row.id}</code>
          <span className="tasks__row-title" dir="auto">
            {row.title}
          </span>
          <Holder holder={row.holder} untitled />
        </button>
      ))}
    </div>
  );
}
