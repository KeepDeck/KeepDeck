import { useId, type PointerEvent as ReactPointerEvent } from "react";
import { DisclosureChevron } from "@keepdeck/ui-kit/DisclosureChevron";
import { MenuButton } from "@keepdeck/ui-kit/MenuButton";
import { pictureProps } from "@keepdeck/ui-kit/pictureProps";
import { StatusBar } from "@keepdeck/ui-kit/StatusBar";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import type { ListPlace } from "@keepdeck/ui-kit/useListPlace";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { headingAt } from "@keepdeck/ui-kit/listHeading";
import type { FocusHow } from "@keepdeck/ui-kit/focusShown";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { TipLines } from "../../ui/TipLines";
import { Tooltip } from "../../ui/Tooltip";
import { EpicChip } from "./EpicMarks";
import { Marked } from "../../ui/Marked";
import { Holder, PriorityMark } from "./RowMarks";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import {
  headingNote,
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
  type AgentAt,
  type BlockerSign,
  type RowGrip,
  type DragState,
  type DropEcho,
  type LinksShown,
  type ListHeading,
  type ListItem,
  type ListWork,
  type TaskRowView,
} from "../../presentation/tasks";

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
  /** The open task's row, kept in view as the walk moves it. */
  openId: string | null;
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
  onOpen(id: string, show?: LinksShown): void;
  onFold(status: TaskStatus): void;
  /** A label clicked on a row: narrow the view to it. */
  onLabel(label: string): void;
  /** Where a role of a row's team works. */
  agentAt(role: string, teamId: string): AgentAt;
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
 * both pinned while their rows scroll — and one line per task. Windowed. */
export function TaskList({ label, items, openId, stays, returnTo, onPlace, drag, hover, echo, folds, onSelect, onOpen, onFold, onLabel, agentAt, onPress, onHover, covered, focusRow, onRowFocused }: TaskListProps) {
  // A group answers the pointer wherever it is under it: its heading, or
  // one of its rows. A release drops on the group it last named.
  // It names itself too, for a list that scrolls under a still pointer.
  const dropTarget = (status: TaskStatus) => ({
    "data-drop-group": status,
    onPointerOver: () => onHover(status),
    onPointerLeave: () => onHover(null),
  });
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
      revealKey={openId}
      revealStays={stays}
      goTo={returnTo}
      onPlace={onPlace}
      focusItem={focusRow}
      onItemFocused={onRowFocused}
      easeKey={folds}
      sticky={[{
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
          return work && <WorkHeading key={work.key} work={work} className={listWorkDropClassName(work, drag, hover)} onOpen={onOpen} pinned {...dropTarget(work.status)} />;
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
          <WorkHeading work={item} className={listWorkDropClassName(item, drag, hover)} onOpen={onOpen} {...dropTarget(item.status)} />
        ) : (
          // The house row (the artifacts dialog's): the row's own control
          // opens it, and its labels and blockers are controls BESIDE it —
          // never a button inside a button, never one laid under another.
          <div
            className={listRowClassName(item, drag, hover)}
            {...dropTarget(item.status)}
          >
            <TaskRowLine
              line={item.line}
              open={{
                pressed: item.open,
                onPointerDown: (event) => {
                  // The ghost is the row whole: measured from the row, not
                  // from its open control.
                  const row = event.currentTarget.parentElement ?? event.currentTarget;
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

/** The heading of a piece of work inside a group: a press opens its topmost
 * parent. */
function WorkHeading({
  work,
  className,
  onOpen,
  pinned = false,
  ...drop
}: {
  work: ListWork;
  className: string;
  onOpen(id: string): void;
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
        <span className="tasks__work-count" {...pictureProps(work.count.label)}>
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
          {words}
        </button>
      )}
    </Box>
  );
}

/**
 * What a row shows, in its columns: priority, status, id, title, labels,
 * what holds it, who has it, how long it has stood in its status. The list draws it
 * with its labels and blockers as controls; the drag's ghost draws the
 * same line as a picture (no handlers) — the row in flight IS the row.
 */
export function TaskRowLine({
  line,
  open,
  onLabel,
  onOpen,
  agentAt,
  covered = false,
}: {
  line: TaskRowView;
  /** The row's own control — absent on the ghost, a picture. */
  open?: {
    pressed: boolean;
    onPointerDown(event: ReactPointerEvent<HTMLButtonElement>): void;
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
      {line.team !== null && <span className="tasks__row-team">{line.team}</span>}
      {line.epic && <EpicChip text={line.epic.chip} />}
      <span className="tasks__row-text">
        <span className="tasks__row-title" dir="auto">
          {line.found?.title ? <Marked pieces={line.found.title} /> : line.title}
        </span>
        {line.found?.text && (
          <span className="tasks__row-found kd-one-line">
            <span className="tasks__row-place">{line.found.text.place}</span> <bdi><Marked pieces={line.found.text.pieces} /></bdi>
          </span>
        )}
      </span>
    </>
  );
  return (
    <>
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
      {line.labels.length > 0 && (
        <span className="tasks__row-labels">
          {line.labels.map(({ name, className }) =>
            onLabel ? (
              <button key={name} type="button" tabIndex={tabIndex} className={className} title={name} aria-label={QUERY_WORDS.pickLabel(name)} onClick={() => onLabel(name)}>
                <span className="kd-one-line">{name}</span>
              </button>
            ) : (
              <span key={name} className={className}>
                <span className="kd-one-line">{name}</span>
              </span>
            ),
          )}
        </span>
      )}
      {line.moreLabels &&
        (onLabel ? (
          <MenuButton
            className="tasks__row-control tasks__row-more"
            ariaLabel={line.moreLabels.label}
            title={line.moreLabels.label}
            size="sm"
            untabbed={covered}
            actions={line.moreLabels.names.map((name) => ({ id: name, label: name, onSelect: () => onLabel(name) }))}
          >
            {line.moreLabels.text}
          </MenuButton>
        ) : (
          <span className="kd-tag tasks__row-control tasks__row-more">{line.moreLabels.text}</span>
        ))}
      {line.blockerSigns.map((sign) =>
        onOpen ? (
          <Tooltip key={sign.kind} className="tasks__row-control" hold tipClassName="tasks__blockers" tip={<BlockersBox sign={sign} onOpen={onOpen} />} delayMs={BAR_TIP_DELAY_MS}>
            <button type="button" tabIndex={tabIndex} className={sign.className} aria-label={sign.label} onClick={() => onOpen(line.id, sign.shows)}>
              <BlockerSignFace sign={sign} />
            </button>
          </Tooltip>
        ) : (
          <span key={sign.kind} className={`${sign.className} tasks__row-control`}>
            <BlockerSignFace sign={sign} />
          </span>
        ),
      )}
      {line.epic && (
        <span className="tasks__epic-progress" {...pictureProps(line.epic.label)}>
          <StatusBar parts={line.epic.parts} label={line.epic.label} decorative className={line.barClassName} />
          {line.epic.count}
        </span>
      )}
      <Holder holder={line.holder} agent={line.agent === null ? null : agentAt(line.agent, line.teamId)} />
      <Tooltip className="tasks__row-control tasks__row-age" tip={<TipLines lines={line.age.lines} />} delayMs={BAR_TIP_DELAY_MS}>
        <span role="img" aria-label={line.age.said}>
          {line.age.text}
        </span>
      </Tooltip>
    </>
  );
}

/** Every blocker a sign folds, each opened by a press. The pointer's alone:
 * by the keyboard the sign's own press leads to the same list, on the card. */
function BlockersBox({ sign, onOpen }: { sign: BlockerSign; onOpen(id: string): void }) {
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

/** What a blockers' sign shows — on the list's control and the ghost alike. */
function BlockerSignFace({ sign }: { sign: BlockerSign }) {
  return (
    <>
      {sign.ring && <StatusRing {...sign.ring} />}
      <span className={sign.wordsClassName ?? undefined}>{sign.text}</span>
    </>
  );
}
