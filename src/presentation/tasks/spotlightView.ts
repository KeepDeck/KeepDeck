/**
 * What the board's spotlight (⌘K) offers for a text: the tasks it leads to
 * and what can be made of it, in sections whose order never changes, with
 * their words. It holds no text and asks nothing: the search's answer comes
 * in, and a row says what its pick does.
 */
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import type { Match } from "../../ipc/generated/tasks/Match";
import type { MatchPiece } from "../../ipc/generated/tasks/MatchPiece";
import type { TaskKind } from "../../ipc/generated/tasks/TaskKind";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { taskByKey, type HeldBoard } from "./boardView";
import { FOUND_WORDS, type TextAnswer } from "./foundView";
import { QUERY_WORDS } from "./queryView";
import { isTaskKey } from "./taskKeys";
import { epicMarkOf, rowFoundOf, statusRing } from "./taskRowView";
import { POOL_LABEL, shownName, teamNameIn } from "./words";

/** The rows a section shows at most. */
export const SECTION_ROWS = 8;

export const SPOTLIGHT_WORDS = {
  label: "Find or create",
  placeholder: "Find a task or create one…",
  /** The head's button, and its tip. */
  button: "⌘K",
  tip: "Find a task or create one (⌘K)",
  recent: "Recent",
  exact: "Exact match",
  ofTeam: (team: string) => `Tasks of ${team}`,
  ofOthers: "Tasks of other teams",
  inText: "Said in the text",
  list: "This list",
  showInList: (text: string) => `Show “${text}” in the list`,
  inList: (count: number, more: boolean) => `${count}${more ? " or more" : ""} ${count === 1 && !more ? "task" : "tasks"}`,
  create: "Create",
  newTask: (text: string) => (text === "" ? "New task…" : `New task “${text}”…`),
  newInEpic: (text: string) => (text === "" ? "New task in this epic…" : `New task “${text}” in this epic…`),
  newEpic: (text: string) => (text === "" ? "New epic…" : `New epic “${text}”…`),
  goOn: "Go on with the new task",
  failed: "The search was not answered.",
} as const;

/** What the pick of a row does. */
export type SpotlightPick =
  | { kind: "open"; id: string }
  /** The text narrows the list on screen. */
  | { kind: "list"; text: string }
  /** The form comes up for new work: `title` in it, "" for none. */
  | { kind: "compose"; as: TaskKind; epic: string | null; title: string }
  /** The form comes up on the task that is being written. */
  | { kind: "goOn" };

export interface SpotlightRow {
  /** What the row is known by while others come and go around it. */
  value: string;
  pick: SpotlightPick;
  name: string;
  /** The name as the search marked it, or null. */
  marked: readonly MatchPiece[] | null;
  key?: string;
  ring?: StatusRingProps;
  /** It makes what it names: a plus before it. */
  makes?: true;
  aside?: string;
  /** Where in the task's text it was found, when its title does not say. */
  under: { place: string; pieces: readonly MatchPiece[] } | null;
  /** It is what the text asks for, whatever the search still finds. */
  sure: boolean;
}

export interface SpotlightView {
  sections: readonly { title: string; items: readonly SpotlightRow[] }[];
  /** The search of this text is not answered yet: the rows found are an
   * older text's, and better ones may come over the first. */
  pending: boolean;
  /** What the foot says, or null. */
  note: string | null;
}

/** The task's key a text is: `task-1050`, or its number alone; or null. */
function keyIn(text: string): string | null {
  const named = text.toLowerCase();
  const key = named.startsWith("task-") ? named : `task-${named}`;
  return isTaskKey(key) ? key : null;
}

/** The epic work may be put in from its open card, or null. */
export function epicForNew(board: HeldBoard, teamId: string, openId: string | null): string | null {
  return openId !== null && board.teams[teamId]?.newTaskEpics.includes(openId) ? openId : null;
}

export function spotlightView(asked: {
  text: string;
  board: HeldBoard;
  teamId: string;
  teams: readonly { id: string; name: string }[];
  /** The tasks opened last, by uid, the latest first. */
  recent: readonly string[];
  /** The task on screen: there is no way to it but where they are. */
  openId: string | null;
  /** The title of the task being written, or null for none begun. */
  writing: string | null;
  answer: TextAnswer | null;
}): SpotlightView {
  const { board, teamId, teams, answer } = asked;
  const text = asked.text.trim();
  const matches = (text !== "" && answer?.matches) || { hits: [], more: false };
  const pending = text !== "" && answer?.text !== text;

  const taskRow = ({ head, facts }: TaskView, hit?: Match, sure = false): SpotlightRow => {
    const found = rowFoundOf(hit, head.title);
    const state = facts.epicTasks === null ? shownName(head.assignee ?? POOL_LABEL, board.facts.person) : epicMarkOf(facts.epicTasks).summary;
    return {
      value: head.uid,
      pick: { kind: "open", id: head.id },
      name: head.title,
      marked: found?.title ?? null,
      key: head.id,
      ring: statusRing(head.status),
      aside: head.teamId === teamId ? state : `${teamNameIn(teams, head.teamId)} · ${state}`,
      under: found?.text ?? null,
      sure,
    };
  };

  const key = keyIn(text);
  const exact = key === null ? undefined : taskByKey(board, key);
  const found = matches.hits.flatMap((hit) => {
    const task = taskByKey(board, hit.id);
    return task ? [{ hit, task }] : [];
  });
  const others = found.filter(({ task }) => task.head.uid !== exact?.head.uid);
  const isOpen = (task: TaskView) => board.facts.open.includes(task.head.status);
  const ofTeam = (task: TaskView) => task.head.teamId === teamId;
  const titled = others.filter(({ hit }) => hit.title.length > 0);
  const own = titled.filter(({ task }) => ofTeam(task));
  const rows = (tasks: readonly { hit: Match; task: TaskView }[]) => tasks.slice(0, SECTION_ROWS).map(({ hit, task }) => taskRow(task, hit));

  const inList = found.filter(({ task }) => ofTeam(task)).length;
  const row = (value: string, pick: SpotlightPick, name: string, aside?: string, makes?: true): SpotlightRow => ({ value, pick, name, marked: null, aside, makes, under: null, sure: false });
  const make = (value: string, as: TaskKind, epic: string | null, name: string) =>
    row(value, { kind: "compose", as, epic, title: text }, name, epic ?? teamNameIn(teams, teamId), true);
  const epic = epicForNew(board, teamId, asked.openId);
  const recent = text !== "" ? [] : asked.recent.flatMap((uid) => board.tasks[uid] ?? []).filter((task) => task.head.id !== asked.openId);

  const sections = [
    { title: SPOTLIGHT_WORDS.recent, items: recent.map((task) => taskRow(task)) },
    { title: SPOTLIGHT_WORDS.exact, items: exact ? [taskRow(exact, matches.hits.find((hit) => hit.id === exact.head.id), true)] : [] },
    { title: SPOTLIGHT_WORDS.ofTeam(teamNameIn(teams, teamId)), items: rows([...own.filter(({ task }) => isOpen(task)), ...own.filter(({ task }) => !isOpen(task))]) },
    { title: SPOTLIGHT_WORDS.ofOthers, items: rows(titled.filter(({ task }) => !ofTeam(task))) },
    { title: SPOTLIGHT_WORDS.inText, items: rows(others.filter(({ hit }) => hit.title.length === 0)) },
    // Of this text's own answer: an older one's count would be another's.
    {
      title: SPOTLIGHT_WORDS.list,
      items: pending || inList === 0 ? [] : [row("list", { kind: "list", text }, SPOTLIGHT_WORDS.showInList(text), SPOTLIGHT_WORDS.inList(inList, matches.more))],
    },
    {
      title: SPOTLIGHT_WORDS.create,
      // What is typed there is lost by no other's title.
      items:
        asked.writing !== null
          ? [row("go-on", { kind: "goOn" }, SPOTLIGHT_WORDS.goOn, asked.writing, true)]
          : [
              make("new-task", "task", null, SPOTLIGHT_WORDS.newTask(text)),
              ...(epic === null ? [] : [make("new-in-epic", "task", epic, SPOTLIGHT_WORDS.newInEpic(text))]),
              make("new-epic", "epic", null, SPOTLIGHT_WORDS.newEpic(text)),
            ],
    },
  ];
  return { sections: sections.filter(({ items }) => items.length > 0), pending, note: pending || text === "" ? null : noteOf(text, answer, exact !== undefined || found.length > 0) };
}

function noteOf(text: string, answer: TextAnswer | null, any: boolean): string | null {
  if (answer?.matches == null) return SPOTLIGHT_WORDS.failed;
  if (!any) return QUERY_WORDS.nothing(text, null);
  return answer.matches.more ? FOUND_WORDS.more : null;
}
