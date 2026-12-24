import type { AgreedLinks } from "../../ipc/generated/tasks/AgreedLinks";
import type { BlockerSide } from "../../ipc/generated/tasks/BlockerSide";
import type { Candidates } from "../../ipc/generated/tasks/Candidates";
import type { Links } from "../../ipc/generated/tasks/Links";
import type { NotRead } from "../../ipc/generated/tasks/NotRead";
import type { TaskComment } from "../../ipc/generated/tasks/TaskComment";
import type { Plan } from "../../ipc/generated/tasks/Plan";
import type { TaskDetails } from "../../ipc/generated/tasks/TaskDetails";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { versionWords } from "../artifacts/rowMeta";
import { activityLines, type FeedChange, type FeedRun } from "./activity";
import { artifactsNamedIn } from "./artifactsNamed";
import { headsOf, taskByKey, type HeldBoard } from "./boardView";
import { handInWords, type HandInWords } from "./handInWords";
import { droppedLinksViewOf, type DroppedLinksView } from "./droppedLinksView";
import { NOTHING_CHOSEN, linksViewOf, subtasksOf, type LinksChoice, type LinksView, type MentionsRead } from "./linksView";
import { agentOn } from "./holderView";
import { LINK_PICK, linkKindsOf, linkViewOf, type LinkAs, type LinkKindView, type LinkMaking, type LinkView } from "./linkView";
import { momentOf, type Moment } from "./moment";
import { pathViewOf, type PathView } from "./pathView";
import type { PaletteView } from "./palette";
import {
  NO_LABEL_TYPED,
  artifactPick,
  assigneePick,
  blockerPick,
  labelPick,
  priorityPick,
  statusPick,
  type CardPalette,
  type TypedLabel,
  transferPick,
} from "./picks";
import { copyWords, transferWords } from "./planWords";
import { PERSON, notReadWords, refusalWords } from "./refusalWords";
import type { CardLayer } from "./screenState";
import { taskRefOf, type TaskRefView } from "./taskRef";
import { epicChipOf, statusMark, statusRing } from "./taskRowView";
import {
  boardTellsNoOne,
  BOARD_ORDER,
  FIELD_WORDS,
  NONE,
  STATUS_LABEL,
  LOADING,
  authorName,
  commentWords,
  assigneeWords,
  priorityOptions,
  shownName,
  type ChoiceView,
  statusTone,
  type StatusTone,
  statusInSentence,
  teamNameIn,
} from "./words";

/** A status the person may pick — where the task stands, and every rung
 * the transition table lets them move it to from here. */
export interface StatusChoiceView extends ChoiceView {
  value: TaskStatus;
  tone: StatusTone;
  /** The status's ring beside the label. */
  ring: StatusRingProps;
  /** Why it is shown and refused, whatever holds the task there. Null for one
   * that may be picked. */
  refusal: string | null;
}

export interface TaskDetailView {
  id: string;
  /** Why the board would not be read for the task, said in the panel;
   * null while nothing is refused. */
  readRefusal: string | null;
  title: string;
  /** Struck through on a cancelled task, as on its row. */
  titleClassName: string;
  status: TaskStatus;
  priority: TaskPriority;
  /** `by you` — under the line that names the task, before what happened last. */
  meta: string;
  /** What it ends with: `updated`, or how it was closed and by whom —
   * `done by`, `lead,` — and when. Only a name may be cut. */
  stamp: { words: string; who: string | null; at: Moment };
  /** The task's last hand-in, and where it is said: in the head while the
   * task waits for the verdict, among the properties after. Null for a task
   * with none, and until its details are read. */
  handIn: { place: "head" | "props"; words: HandInWords } | null;
  /** The status's ring in the head: alone there, it says the status. */
  statusRing: StatusRingProps;
  /** `EPIC` on a task that has others under it (`epicChipOf`). */
  chip: string | null;
  /** Whether the task's details are read: only then has the card a thread
   * — its rows are drawn, and a new comment is followed at its foot. A
   * thread that arrives in a card already open must not be: that card is
   * read from its start. */
  detailsRead: boolean;
  /** Said in the brief's place until the details are read; null once they
   * are, and when the board refused to read them (`readRefusal` says why). */
  loading: string | null;
  /** The brief; null while there is none to show — not read, or empty. */
  body: string | null;
  bodyEmpty: string | null;
  /** Who has it, as its field says it. */
  assignee: string;
  /** The role whose agent is told of beside it, or null. */
  agent: string | null;
  priorityOptions: (ChoiceView & { value: TaskPriority })[];
  /** What the status picker offers: where the task stands, then where the
   * PERSON may move it — the transition table's answer, in ladder order,
   * never a list spelled in markup. */
  statusOptions: StatusChoiceView[];
  /** Why the refused ones are, said in the picker, a reason each. */
  statusNotes: StatusNoteView[];
  /** Its parents and the steps beside it, over the title (`pathViewOf`);
   * null for a task under nothing. */
  path: PathView | null;
  /** The tasks it is linked to, over the brief (`linksViewOf`). */
  links: LinksView;
  /** What it may be linked as, and why not as the others. */
  linkKinds: LinkKindView[];
  /** The window that links it with another, for the text in it and what was
   * made there (`linkViewOf`). */
  linking(as: LinkAs, text: string, making: LinkMaking): LinkView;
  /** The picker the task opens, of each kind (`picks.ts`). Built when asked —
   * when one is open — not on every render of the panel. The labels' depends
   * on what is `typed` in it. */
  palette(kind: CardPalette, typed?: TypedLabel): PaletteView;
  /** The task a text on the card names by `key`, or null for a key that
   * stays the text it is (`taskRefOf`). */
  refOf(key: string): TaskRefView | null;
  /** Where it was copied from, and the copies made of it — one row each,
   * only when there is something to say. A source no longer on the board
   * is said to be gone. */
  copies: CopyRow[];
  /** Attached artifacts, titled when the registry knows them; a slug the
   * registry no longer holds is still shown — the task said so. */
  artifacts: {
    slug: string;
    title: string;
    /** Its version and age; null for one the registry does not know. */
    version: string | null;
    known: boolean;
    className: string;
    openTitle: string;
    detachLabel: string;
  }[];
  /** What the brief and the comments name of the workspace's artifacts and
   * the task does not hold, each to be opened or attached; null with none. */
  named: { heading: string; artifacts: { slug: string; title: string; openTitle: string; attachLabel: string }[] } | null;
  /** The task's labels, each with the name of its × . */
  labels: { label: string; removeLabel: string }[];
  /** Whether the board has said what the task could be linked to. */
  linksRead: boolean;
  /** Whether any artifact is left to attach — the + is offered then. */
  canAttach: boolean;
  /** Said where nothing can be attached: artifacts are off or cannot be
   * read, or none is published and the task has none. Null while the chips
   * say it all, and before the registry answers. */
  attachEmpty: { text: string; title: string } | null;
  /** The task's menu (⋯): what else may be done with it, in order. */
  menu: { label: string; actions: TaskAction[] };
  /** Copying it: the confirm's words — a copy is one more task on the
   * board, never made by a stray click. */
  duplicate: ActConfirm;
  /** Handing it to another team: the teams it may go to, their pick, and
   * the confirm on the one picked. */
  transfer: {
    options: ChoiceView[];
    pick: PaletteView;
    /** The live links it would drop now. */
    links: AgreedLinks;
    /** `opened`: the `links` there were as the confirm opened. */
    confirm: (team: string, opened: AgreedLinks) => TransferConfirm;
  };
  /** What was said, oldest first — the task's substance, always shown,
   * the composer under it (`commentItems`). */
  comments: CommentItem[];
  commentsEmpty: string | null;
  /** What was done to it, from its making on, under its heading, shut
   * until opened (`activityLines`). */
  activity: { label: string; open: boolean };
  changes: (FeedChange | FeedRun)[];
  }

/** The confirm of an act on the task, saying what the board would do now. */
export interface ActConfirm {
  title: string;
  message: string;
  confirm: string;
  cancel: string;
  /** The board said what it would do: until then nothing can be agreed to. */
  ready: boolean;
}

/** The confirm of a transfer: with live links in the way, it lists them, and
 * a yes agrees to drop these and no other. */
export interface TransferConfirm extends ActConfirm {
  dropped: DroppedLinksView | null;
  /** The links listed, as the board is told them. */
  agreed: AgreedLinks | null;
}

/** Whether the menu's action is out of reach now: refused by the board, or
 * — a copy on its way — a second copy. */
export function menuActionDisabled(action: TaskAction, copying: boolean): boolean {
  return action.refusal !== null || (action.id === "duplicate" && copying);
}

/** An action the task's menu offers — the component binds each to its
 * intent. A refused one is shown, greyed, with why. */
export interface TaskAction {
  id: "copy-id" | "rename" | "blocks" | "duplicate" | "transfer";
  label: string;
  refusal: string | null;
  /** The window it opens over the task; null for one done at once. */
  opens: CardLayer | null;
}

export interface CommentItem {
  /** Its number on the task: it grows, and is never used again. */
  n: number;
  /** "comment 6", as the card names it elsewhere. */
  name: string;
  /** Written by the person at the screen. */
  mine: boolean;
  who: string;
  at: Moment;
  body: string;
}

/** Every word the panel says that is not the task's own — the component
 * maps these and spells nothing. */
export const TASK_DETAIL_WORDS = {
  briefFace: "Brief version",
  briefChanges: "Changes",
  briefVersion: (v: number) => `v${v}`,
  noEarlierBrief: (v: number) => `v${v} had no brief`,
  panel: (id: string) => `Task ${id}`,
  /** The key itself onto the clipboard, to be named to an agent. */
  copyId: (id: string) => `Copy ${id}`,
  /** What to do next with a task just made, for `assignee` or nobody, on
   * the board `runner` runs. */
  handOver: boardTellsNoOne,
  close: "Close",
  updated: "updated",
  /** Null for a task that was made closed: nobody closed it. */
  closedBy: (as: TaskStatus | null) => `${as === null ? "created" : statusInSentence(as)} by`,
  copiedFromLabel: "Copied from",
  copiesLabel: "Copies",
  copyGone: "a task no longer on the board",
  artifacts: FIELD_WORDS.artifacts,
  labels: FIELD_WORDS.labels,
  addLabel: "Add a label",
  comments: "Comments",
  commentsEmpty: "Nothing said yet",
  newComments: (count: number) => (count === 1 ? "1 new comment" : `${count} new comments`),
  activity: "Activity",
  rename: "Rename",
  renameField: "Task title",
  duplicate: "Duplicate",
  duplicateTitle: (id: string) => `Duplicate ${id}`,
  transfer: "Transfer",
  transferTitle: (id: string) => `Transfer ${id}`,
  transferMove: "Move",
  transferDropping: "Remove links and transfer",
  cancel: "Cancel",
  transferNoTeam: "No other team in this workspace",
  menu: (id: string) => `More for ${id}`,
  detach: "Detach",
  none: NONE,
  blocksAction: "Blocks…",
  nothingWaitsOn: "No task on its team could wait on it",
  addArtifact: "Attach an artifact",
  attach: "Attach",
  namedInText: "Named in the text",
  openArtifact: "Open in the browser",
  artifactGone: "No longer published",
  noArtifacts: "Nothing published in this workspace yet",
  artifactsOff: "Artifacts are off",
  artifactsUnread: "Artifacts cannot be read",
  artifactsUnreadHint: "The artifacts dialog says why",
  artifactsOffHint: "Turn on Fleet artifacts in Settings → General",
  commentPlaceholder: "Add a comment — it stays with the task",
  comment: "Comment",
} as const;

/** What a pick asks for among `options`: the one picked, or nothing when
 * it is where the task already stands — or is none the picker offers. */
function picked<T extends string>(current: T, value: string, options: readonly { value: T }[]): T | null {
  const option = options.find((one) => one.value === value);
  return option === undefined || option.value === current ? null : option.value;
}

/** What a pick in the status picker asks for: a move to a status it
 * offers, or nothing when the person picked where the task already stands. */
export function pickedStatus(current: TaskStatus, value: string, options: readonly { value: TaskStatus }[]): TaskStatus | null {
  return picked(current, value, options);
}

/** Why some of the statuses offered are refused: those with one reason share
 * its words. */
export interface StatusNoteView {
  of: TaskStatus[];
  /** Whose reason it is, `To do, Backlog`; null for the only one. */
  heading: string | null;
  words: string;
}

function statusNotesOf(options: readonly StatusChoiceView[]): StatusNoteView[] {
  const reasons = new Map<string, StatusChoiceView[]>();
  for (const option of options) {
    if (option.refusal !== null) reasons.set(option.refusal, [...(reasons.get(option.refusal) ?? []), option]);
  }
  return [...reasons].map(([words, refused]) => ({
    of: refused.map(({ value }) => value),
    heading: reasons.size === 1 ? null : refused.map(({ label }) => label).join(", "),
    words,
  }));
}

/** What a pick in the priority picker asks for: a priority it offers, or
 * nothing when it is the one the task has. */
export function pickedPriority(current: TaskPriority, value: string, options: readonly { value: TaskPriority }[]): TaskPriority | null {
  return picked(current, value, options);
}

/** The width inside the card from which the wide layout has room. */
const ROOMY_PX = 720;

export function roomyCard(width: number): boolean {
  return width >= ROOMY_PX;
}

/** The panel's classes: wide while the task fills the stage, roomy while it
 * is laid out for the room it has. */
export function taskDetailClassName(wide: boolean, roomy: boolean): string {
  return `tasks__detail${wide ? " tasks__detail--wide" : ""}${roomy ? " tasks__detail--roomy" : ""}`;
}

/** How the head's line ends. A closed task says who closed it, from its
 * last move: a comment written since changes `updated`, not that. */
function stampOf(task: Pick<TaskHead, "status" | "updated" | "moved">, open: readonly TaskStatus[], now: number): TaskDetailView["stamp"] {
  if (open.includes(task.status)) return { words: TASK_DETAIL_WORDS.updated, who: null, at: momentOf(task.updated, now) };
  const { at, by, created } = task.moved;
  return { words: TASK_DETAIL_WORDS.closedBy(created ? null : task.status), who: `${authorName(by)},`, at: momentOf(at, now) };
}

/** The last hand-in as the card says it. */
function handInOf(
  task: Pick<TaskHead, "status" | "moved">,
  details: Pick<TaskDetails, "handIn"> | null,
  open: readonly TaskStatus[],
  now: number,
): TaskDetailView["handIn"] {
  const handIn = details?.handIn ?? null;
  if (handIn === null) return null;
  const closedAt = open.includes(task.status) ? null : task.moved.at;
  return { place: handIn.then === null ? "head" : "props", words: handInWords(handIn, closedAt, now) };
}

/** An artifact as the registry lists it — the facts a task needs. */
export interface ArtifactRef {
  id: string;
  title: string;
  versionCount: number;
  updatedAt: number;
}

/** The workspace's artifacts registry as the page has it: switched off, its
 * answer not here yet, refused (another KeepDeck may hold the store), or
 * read. Only one that was read says what is published. */
export type ArtifactsRegistry = { kind: "off" | "reading" | "failed" } | { kind: "read"; artifacts: readonly ArtifactRef[] };

/** The pickers of a task the board is asked for the rows of. */
export type TaskPick = BlockerSide | "parent" | "subtask";

/** What the person has open of a task beyond its view: its details and what
 * it could be linked to, as the board answered (`openTask`) — none while not
 * read — and what it said of the pickers that are up. */
export interface OpenRead {
  details: TaskDetails | null;
  links: Links | null;
  /** The tasks that name it; null while they are not read. */
  mentions: MentionsRead | null;
  /** Why the board would not be read for the task; null while it is. */
  refused: NotRead | null;
  /** What the board answered each open picker with; `failed` when it did not,
   * and had not before. */
  candidates: Partial<Record<TaskPick, Candidates | "failed">>;
  /** What the act a confirm asks about would do; null until it is read. */
  plan: Plan | null;
}

/** The open task's panel over the board as its machine publishes it: the
 * task's view and its facts, what was read of it, and the board's facts. */
export function taskDetailViewOf(
  view: TaskView,
  read: OpenRead,
  board: HeldBoard,
  roster: readonly string[],
  now: number,
  registry: ArtifactsRegistry,
  /** The activity opened under its heading. */
  activityOpen: boolean,
  /** The workspace's live teams — where a transfer may go (the deck's). */
  teams: readonly { id: string; name: string }[],
  /** The list beside it has tasks of several teams: the card says whose
   * this one is. */
  amongTeams = false,
  /** What the person chose of its links. */
  linksChoice: LinksChoice = NOTHING_CHOSEN,
  /** The tasks opened last, by uid, the latest first. */
  recent: readonly string[] = [],
): TaskDetailView {
  const { head: task, facts } = view;
  const { person } = board.facts;
  const heads = (keys: readonly string[]) => headsOf(board, keys);
  const others = teams.filter((team) => team.id !== task.teamId);
  // A move the board refuses the person is shown, greyed, with why: no
  // status is missing without a word.
  const refusalOf = (problem: TaskRefusal | undefined) => (problem === undefined ? null : refusalWords(problem, PERSON));
  const refusedMoves = new Map(facts.refusedMoves.map((move) => [move.to, move.refusal] as const));
  const statusOptions = BOARD_ORDER.filter((to) => to === task.status || facts.moves.includes(to) || refusedMoves.has(to)).map((to) => ({
    value: to,
    label: STATUS_LABEL[to],
    tone: statusTone(to),
    ring: statusMark(to),
    refusal: refusalOf(refusedMoves.get(to)),
  }));
  const canAddDependant = read.links?.canAddDependant ?? false;
  const subtasks = () => {
    const { open, closed } = subtasksOf(board, task.id);
    return [...open, ...closed].map((under) => under.head);
  };
  const dependants = read.candidates.blocks;
  /** Whether the task `id` is under the open task's own parent. */
  const inEpic = (id: string) => facts.epic !== null && taskByKey(board, id)?.facts.epic === facts.epic;
  const source = facts.copiedFrom;
  const body = read.details?.body ?? null;
  const noBrief = body !== null && body.trim() === "";
  const comments = read.details?.comments ?? null;
  const log = read.details?.log ?? null;
  const artifacts = registry.kind === "read" ? registry.artifacts : [];
  const plan = read.plan;
  const tied = tiesOf(facts.transferRefusal);
  /** A confirm whose words are the board's plan of the act. */
  const confirmOf = (title: string, confirm: string, message: string | null): ActConfirm => ({
    title,
    confirm,
    message: message ?? LOADING,
    cancel: TASK_DETAIL_WORDS.cancel,
    ready: message !== null,
  });
  const attachable = artifacts.filter((artifact) => !task.artifacts.includes(artifact.id));
  const named = artifactsNamedIn([body ?? "", ...(comments ?? []).map((comment) => comment.body)].join("\n"), attachable);
  return {
    id: task.id,
    readRefusal: read.refused === null ? null : notReadWords(read.refused, PERSON),
    title: task.title,
    titleClassName: `tasks__detail-title${task.status === "cancelled" ? " tasks__detail-title--cancelled" : ""} kd-selectable`,
    status: task.status,
    priority: task.priority,
    meta: `${amongTeams ? `${teamNameIn(teams, task.teamId)} · ` : ""}by ${shownName(task.author, person)}`,
    stamp: stampOf(task, board.facts.open, now),
    handIn: handInOf(task, read.details, board.facts.open, now),
    statusRing: statusRing(task.status),
    chip: epicChipOf(facts),
    detailsRead: read.details !== null,
    loading: read.details === null && read.refused === null ? LOADING : null,
    body: noBrief ? null : body,
    bodyEmpty: noBrief ? "No brief — the title is all there is" : null,
    assignee: assigneeWords(task.assignee),
    agent: agentOn(view, board.facts),
    priorityOptions: priorityOptions(board.facts.priorities),
    statusOptions,
    statusNotes: statusNotesOf(statusOptions),
    path: pathViewOf(view, board),
    links: linksViewOf(view, read.links, read.mentions, board, linksChoice),
    linkKinds: linkKindsOf(board.facts.open.includes(task.status)),
    linking: (as, text, making) => linkViewOf({ task: view, as, text, board, answered: read.candidates[LINK_PICK[as]] ?? null, recent, making }),
    refOf: (key) => taskRefOf(key, task, board, teams),
    copies: copyRows(source === null ? null : source.kind === "gone" ? "gone" : (heads([source.id])[0] ?? "gone"), heads(facts.copies)),
    palette: (kind, typed = NO_LABEL_TYPED) => {
      switch (kind) {
        case "label":
          return labelPick(task.id, task.labels, board.teams[task.teamId]?.labels ?? [], board.facts.caps.labels, typed);
        case "status":
          return statusPick(task.id, task.status, statusOptions);
        case "priority":
          return priorityPick(task.id, task.priority, priorityOptions(board.facts.priorities));
        case "assignee":
          return assigneePick(task.id, task.assignee, roster, board, {
            id: task.teamId,
            name: teamNameIn(teams, task.teamId),
          });
        case "artifact":
          return artifactPick(task.id, task.artifacts, registry.kind === "read" ? registry.artifacts : null);
        case "blocks":
          return blockerPick(task.id, kind, { chosen: heads(facts.unblocks), offered: dependants === undefined || dependants === "failed" ? null : heads(dependants.offered), failed: dependants === "failed" }, inEpic, person);
      }
    },
    labels: task.labels.map((label) => ({ label, removeLabel: `Remove ${label}` })),
    artifacts: task.artifacts.map((slug) => {
      const known = artifacts.find((artifact) => artifact.id === slug);
      return {
        slug,
        title: known?.title ?? slug,
        version: known === undefined ? null : versionWords(known, now),
        known: known !== undefined,
        // Struck where it is gone; a registry not read does not know.
        className: registry.kind === "read" && known === undefined ? "tasks__link tasks__link--gone" : "tasks__link",
        openTitle: artifactTitle(registry.kind, slug, known),
        detachLabel: `${TASK_DETAIL_WORDS.detach} ${slug}`,
      };
    }),
    named:
      named.length === 0
        ? null
        : {
            heading: TASK_DETAIL_WORDS.namedInText,
            artifacts: named.map((artifact) => ({
              slug: artifact.id,
              title: artifact.title,
              openTitle: artifactTitle(registry.kind, artifact.id, artifact),
              attachLabel: `${TASK_DETAIL_WORDS.attach} ${artifact.id}`,
            })),
          },
    linksRead: read.links !== null,
    canAttach: attachable.length > 0,
    attachEmpty: attachEmptyOf(registry, task.artifacts),
    menu: {
      label: TASK_DETAIL_WORDS.menu(task.id),
      actions: [
        { id: "copy-id", label: TASK_DETAIL_WORDS.copyId(task.id), refusal: null, opens: null },
        { id: "rename", label: TASK_DETAIL_WORDS.rename, refusal: null, opens: null },
        {
          id: "blocks",
          label: TASK_DETAIL_WORDS.blocksAction,
          refusal: canAddDependant ? null : TASK_DETAIL_WORDS.nothingWaitsOn,
          opens: { kind: "palette", palette: "blocks" },
        },
        { id: "duplicate", label: TASK_DETAIL_WORDS.duplicate, refusal: null, opens: { kind: "duplicate" } },
        { id: "transfer", label: TASK_DETAIL_WORDS.transfer, refusal: transferOff(facts.transferRefusal, others.length), opens: { kind: "transfer", team: null } },
      ],
    },
    duplicate: confirmOf(
      TASK_DETAIL_WORDS.duplicateTitle(task.id),
      TASK_DETAIL_WORDS.duplicate,
      plan?.act === "copy" ? copyWords(plan, { openBlockers: facts.openBlockers, tasks: subtasks().length }) : null,
    ),
    transfer: {
      options: others.map((team) => ({ value: team.id, label: team.name })),
      pick: transferPick(task.id, others, board),
      links: tied ?? { blockers: [], dependants: [] },
      confirm: (team, opened) => ({
        ...confirmOf(
          TASK_DETAIL_WORDS.transferTitle(task.id),
          tied === null ? TASK_DETAIL_WORDS.transferMove : TASK_DETAIL_WORDS.transferDropping,
          plan?.act === "transfer" ? transferWords(plan, task, team, person) : null,
        ),
        dropped: tied && droppedLinksViewOf(tied, opened, board),
        agreed: tied,
      }),
    },
    comments: comments === null ? [] : commentItems(comments, now, person),
    commentsEmpty: comments !== null && comments.length === 0 ? TASK_DETAIL_WORDS.commentsEmpty : null,
    activity: { label: TASK_DETAIL_WORDS.activity, open: activityOpen },
    changes: log === null ? [] : activityLines(task, log, { artifact: (slug) => artifacts.find((one) => one.id === slug)?.title ?? slug }, (v) => briefTextOf(read.details, v), person, now),
  };
}

/** The brief's version `v`: the one it has, or an earlier one. */
function briefTextOf(details: Pick<TaskDetails, "body" | "bodyV" | "briefs"> | null, v: number): string | undefined {
  return details?.bodyV === v ? details.body : details?.briefs.find((brief) => brief.v === v)?.body;
}

/** A task as the panel names it: its key and title. */
type Named = Pick<TaskHead, "id" | "title">;

/** The title a rename commits, or null when there is nothing to change:
 * the typed text trimmed — empty keeps the title (a task has no automatic
 * name to fall back to; the field's own rule, like Escape), and the title
 * the edit BEGAN with is no edit — so a rename left untouched never writes
 * back over a title an agent changed meanwhile. */
export function renamedTitle(from: string, typed: string): string | null {
  const title = typed.trim();
  return title === "" || title === from ? null : title;
}

/** An attached artifact's tooltip: what a press does or why there is none,
 * the whole title — the chip cuts it — and the slug, the durable half a
 * teammate is given. */
function artifactTitle(registry: ArtifactsRegistry["kind"], slug: string, known: ArtifactRef | undefined): string {
  if (known) return `${TASK_DETAIL_WORDS.openArtifact} — ${known.title === slug ? slug : `${known.title} (${slug})`}`;
  switch (registry) {
    case "off":
      return `${TASK_DETAIL_WORDS.artifactsOff} — ${slug}`;
    case "reading":
      return slug;
    case "failed":
      return `${TASK_DETAIL_WORDS.artifactsUnread} — ${slug}`;
    case "read":
      return `${TASK_DETAIL_WORDS.artifactGone} — ${slug}`;
  }
}

/** What stands where the + to attach one would. */
export function attachEmptyOf(registry: ArtifactsRegistry, attached: readonly string[]): TaskDetailView["attachEmpty"] {
  switch (registry.kind) {
    case "off":
      return { text: TASK_DETAIL_WORDS.artifactsOff, title: TASK_DETAIL_WORDS.artifactsOffHint };
    case "reading":
      return null;
    case "failed":
      return { text: TASK_DETAIL_WORDS.artifactsUnread, title: TASK_DETAIL_WORDS.artifactsUnreadHint };
    case "read":
      if (registry.artifacts.length > 0 || attached.length > 0) return null;
      return { text: TASK_DETAIL_WORDS.none, title: TASK_DETAIL_WORDS.noArtifacts };
  }
}

/** Why the person may not hand this task to another team now, in words —
 * the board's answer for the person, plus the one thing only the deck
 * knows: that there is another team to hand it to. Its links are no reason:
 * the confirm asks whether to drop them. */
function transferOff(problem: TaskRefusal | null, otherTeams: number): string | null {
  if (otherTeams === 0) return TASK_DETAIL_WORDS.transferNoTeam;
  return problem === null || tiesOf(problem) !== null ? null : refusalWords(problem, PERSON);
}

/** The live links a transfer would drop, when nothing else is in its way. */
function tiesOf(problem: TaskRefusal | null): AgreedLinks | null {
  return problem?.kind === "transfer-linked" ? { blockers: problem.blockers, dependants: problem.dependants } : null;
}

/** One row of a task's copy links: what it names, the tasks it links to
 * (each opens), and what to say of an end no longer on the board. */
export interface CopyRow {
  label: string;
  tasks: { id: string; title: string }[];
  gone: string | null;
}

/** A task's copy links as rows: its source, then its copies. */
function copyRows(source: Named | "gone" | null, copies: readonly Named[]): CopyRow[] {
  return [
    ...(source === null
      ? []
      : [
          {
            label: TASK_DETAIL_WORDS.copiedFromLabel,
            tasks: source === "gone" ? [] : [{ id: source.id, title: source.title }],
            gone: source === "gone" ? TASK_DETAIL_WORDS.copyGone : null,
          },
        ]),
    ...(copies.length === 0
      ? []
      : [
          {
            label: TASK_DETAIL_WORDS.copiesLabel,
            tasks: copies.map((copy) => ({ id: copy.id, title: copy.title })),
            gone: null,
          },
        ]),
  ];
}

/** What was said, oldest first (the order the board keeps). */
function commentItems(comments: readonly TaskComment[], now: number, person: string): CommentItem[] {
  return comments.map((comment) => ({
    n: comment.n,
    name: commentWords(comment.n),
    mine: comment.from === person,
    who: shownName(comment.from, person),
    at: momentOf(comment.at, now),
    body: comment.body,
  }));
}
