/**
 * What the board's spotlight (⌘K) offers for a text: the tasks it leads to,
 * what it changes of the open one, and what can be made of it, in sections
 * whose order never changes, with their words. It holds no text and asks
 * nothing: the search's answer comes in, and a row says what its pick does.
 */
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import type { Match } from "../../ipc/generated/tasks/Match";
import type { MatchPiece } from "../../ipc/generated/tasks/MatchPiece";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { readAs } from "../rowSearch";
import { otherLayout } from "../typedLayout";
import { AROUND_ROWS, aroundOf, relativeOf } from "./aroundView";
import { taskByKey, type HeldBoard } from "./boardView";
import { FOUND_WORDS, type TextAnswer } from "./foundView";
import { asFilter, chosenAssignee, filterValue, type AssigneeChoice } from "./picks";
import { NOT_NARROWED, QUERY_WORDS, filterName, matchesQuery, type FilterChange, type TaskQuery } from "./queryView";
import { RECENT_BESIDE } from "./recentTasks";
import type { OpenLayer, SpotlightPlace } from "./screenState";
import { beginsSo, type DirectField, type DirectValue, type TaskAct } from "./taskActs";
import { keyIn } from "./taskKeys";
import { progressOf, rowFoundOf, statusRing, type SubtasksProgress } from "./taskRowView";
import { EVERY_TEAM_LABEL, teamKey, type ShownTeam } from "./teamOnScreen";
import { POOL_LABEL, shownName, teamNamesIn } from "./words";

/** Limit the initial list only. A typed query shows every result. */
export const SECTION_ROWS = 8;

export const SPOTLIGHT_WORDS = {
  label: "Find or create",
  placeholder: "Find a task or create one…",
  /** The head's button, and its tip. */
  button: "⌘K",
  tip: "Find a task or create one (⌘K)",
  around: (id: string) => `Around ${id}`,
  recent: "Recent",
  exact: "Exact match",
  ofTeam: (team: string) => `Tasks of ${team}`,
  ofAll: "Tasks of all teams",
  ofOthers: "Tasks of other teams",
  inText: "Said in the text",
  /** The value a text names whole, for the open task. */
  set: (id: string) => `Set on ${id}`,
  change: (id: string) => `Change ${id}`,
  list: "This list",
  switchTeam: "Switch team…",
  onlyAssignee: "Show only one agent's tasks…",
  onlyLabel: "Show only a label…",
  /** An agent named whole. */
  agent: "Agent",
  only: ({ role, name }: AssigneeChoice) => (role === null ? "Show only unassigned tasks" : `Show only ${name}'s tasks`),
  showInList: (text: string) => `Show “${text}” in the list`,
  inList: (count: number, more: boolean, { assignee, label }: Pick<TaskQuery, "assignee" | "label">, teams: readonly ShownTeam[]) =>
    [
      `${count}${more ? " or more" : ""}`,
      assignee?.role === null && POOL_LABEL,
      count === 1 && !more ? "task" : "tasks",
      assignee?.role != null && `of ${filterName(assignee, teams)}`,
      label !== null && `with ${label}`,
    ]
      .filter(Boolean)
      .join(" "),
  create: "Create",
  newTask: (text: string) => (text === "" ? "New task…" : `New task “${text}”…`),
  newUnder: (text: string) => (text === "" ? "New task under this one…" : `New task “${text}” under this one…`),
  goOn: "Go on with the new task",
  failed: "The search was not answered.",
} as const;

/** What the pick of a row does. */
export type SpotlightPick =
  | { kind: "open"; id: string }
  /** The text narrows the list on screen. */
  | { kind: "list"; text: string }
  /** The form comes up for new work: `title` in it, "" for none. A team chosen
   * for it first leads `back`. */
  | { kind: "compose"; parent: string | null; title: string; back: SpotlightPlace }
  /** The form comes up on the task that is being written. */
  | { kind: "goOn" }
  /** The list on screen is narrowed so. */
  | { kind: "only"; by: FilterChange }
  /** Another window comes up in its place, with a way back. */
  | { kind: "step"; open: OpenLayer }
  /** The value is written to the task at once. */
  | { kind: "write"; id: string; field: DirectField; value: string };

export interface SpotlightRow {
  /** What the row is known by while others come and go around it. */
  value: string;
  pick: SpotlightPick;
  name: string;
  /** The name as the search marked it, or null. */
  marked: readonly MatchPiece[] | null;
  key?: string;
  ring?: StatusRingProps;
  /** How far the tasks under it have come, where it has any. */
  progress?: SubtasksProgress;
  /** It makes what it names: a plus before it. */
  makes?: true;
  aside?: string;
  /** Where in the task's text it was found, when its title does not say. */
  under: { place: string; pieces: readonly MatchPiece[] } | null;
  /** It is what the text asks for, whatever the search still finds. */
  sure: boolean;
  /** Why it cannot be picked now. */
  refusal?: string;
  /** A task found can be changed without opening it. */
  more?: SpotlightPick;
}

export interface SpotlightView {
  sections: readonly { title: string; items: readonly SpotlightRow[] }[];
  /** The search of this text is not answered yet: the rows found are an
   * older text's, and better ones may come over the first. */
  pending: boolean;
  /** What the foot says, or null. */
  note: string | null;
}

/** The task a new one may be put under from its open card, or null. */
export function parentForNew(board: HeldBoard, openId: string | null): string | null {
  const open = openId === null ? undefined : taskByKey(board, openId);
  return open?.facts.admitsWork ? open.head.id : null;
}

export function spotlightView(asked: {
  text: string;
  board: HeldBoard;
  /** The teams whose tasks are listed, of all the `teams`. */
  shown: readonly ShownTeam[];
  teams: readonly ShownTeam[];
  /** The tasks opened last, of any team, by uid, the latest first: those of
   * the teams `shown` are offered. */
  recent: readonly string[];
  /** A team's or agent's explicit Show tasks lists every task in that scope. */
  scoped?: boolean;
  /** The task on screen: there is no way to it but where they are. */
  openId: string | null;
  /** What can be changed of it, and the values a text names. */
  acts: readonly TaskAct[];
  values(text: string): readonly DirectValue[];
  /** What the list is narrowed to, whose tasks it may be, and how many
   * labels the team has. */
  query: TaskQuery;
  people: readonly AssigneeChoice[];
  labels: number;
  /** The title of the task being written, or null for none begun. */
  writing: string | null;
  answer: TextAnswer | null;
  /** The board list uses its own full-text search, with a different vocabulary. */
  listAnswer?: TextAnswer | null;
}): SpotlightView {
  const { board, shown, teams, answer, openId } = asked;
  /** The one team on screen, or null for all of them. */
  const shownIds = new Set(shown.map((team) => team.id));
  const nameOf = teamNamesIn(teams);
  const one = shown.length === 1 ? shown[0] : null;
  const text = asked.text.trim();
  const matches = (text !== "" && answer?.matches) || { hits: [], more: false };
  const pending = text !== "" && answer?.text !== text;

  /** `as`: what the task is to the open one, said in place of who has it. */
  const taskRow = ({ head, facts }: TaskView, { hit, sure = false, as }: { hit?: Match; sure?: boolean; as?: string } = {}): SpotlightRow => {
    const found = rowFoundOf(hit, head.title);
    const state = as ?? shownName(head.assignee ?? POOL_LABEL, board.facts.person);
    return {
      value: head.uid,
      pick: { kind: "open", id: head.id },
      name: head.title,
      marked: found?.title ?? null,
      key: head.id,
      ring: statusRing(head.status),
      progress: progressOf(facts) ?? undefined,
      aside: teamKey(head.teamId) === one?.id ? state : `${nameOf(head.teamId)} · ${state}`,
      under: found?.text ?? null,
      sure,
      more: head.id === openId ? undefined : { kind: "step", open: { task: null, layer: { kind: "found", id: head.id, layer: null }, back: { text: asked.text, row: head.uid } } },
    };
  };

  const key = keyIn(text);
  const exact = key === null ? undefined : taskByKey(board, key);
  const found = matches.hits.flatMap((hit) => {
    const task = hit.uid === undefined ? taskByKey(board, hit.id) : board.tasks[hit.uid];
    return task && task.head.id === hit.id ? [{ hit, task }] : [];
  });
  const others = found.filter(({ task }) => task.head.uid !== exact?.head.uid);
  const isOpen = (task: TaskView) => board.facts.open.includes(task.head.status);
  const ofTeam = (task: TaskView) => shownIds.has(teamKey(task.head.teamId));
  const titled = others.filter(({ hit }) => hit.title.length > 0 || !hit.snippet);
  const open = openId === null ? undefined : taskByKey(board, openId);
  // The search's own finds, told apart: a text finds by one rule.
  const relatives = titled
    .flatMap((one) => {
      const relative = open === undefined ? null : relativeOf(open, one.task);
      return relative === null ? [] : [{ ...one, ...relative }];
    })
    .sort((a, b) => a.near - b.near || Number(isOpen(b.task)) - Number(isOpen(a.task)));
  const related = new Set(relatives.map(({ task }) => task.head.uid));
  const further = titled.filter(({ task }) => !related.has(task.head.uid));
  const own = further.filter(({ task }) => ofTeam(task));
  const rows = (tasks: readonly { hit: Match; task: TaskView }[]) => tasks.map(({ hit, task }) => taskRow(task, { hit }));

  // The list keeps its filters: as many as it will show.
  const listAnswer = asked.listAnswer === undefined ? answer : asked.listAnswer;
  const listMatches = listAnswer?.text === text ? listAnswer.matches : null;
  const inList = listMatches?.hits.filter(({ id }) => {
    const task = taskByKey(board, id);
    return task && ofTeam(task) && matchesQuery(task, { ...asked.query, found: null });
  }).length ?? 0;
  const row = (value: string, pick: SpotlightPick, name: string, aside?: string, makes?: true): SpotlightRow => ({ value, pick, name, marked: null, aside, makes, under: null, sure: false });
  const make = (value: string, parent: string | null, name: string) => row(value, { kind: "compose", parent, title: text, back: { text: asked.text, row: value } }, name, parent ?? one?.name, true);
  const step = (value: string, name: string, open: OpenLayer, now?: string | null, refusal?: string | null): SpotlightRow => ({
    ...row(value, { kind: "step", open: { ...open, back: { text: asked.text, row: value } } }, name, now ?? undefined),
    refusal: refusal ?? undefined,
  });
  const acts = openId === null ? [] : asked.acts.map((act) => ({ also: act.also, row: step(`act:${act.id}`, act.label, { task: openId, layer: act.opens }, act.now, act.refusal) }));
  const valueRow = (id: string, { field, value, label, now, refusal, whole }: DirectValue): SpotlightRow => ({
    ...row(`${field}:${value}`, { kind: "write", id, field, value }, label, now),
    refusal: refusal ?? undefined,
    sure: whole,
  });
  const lists = [
    step("team", SPOTLIGHT_WORDS.switchTeam, { task: null, layer: { kind: "team" } }, one?.name ?? EVERY_TEAM_LABEL),
    step("assignee", SPOTLIGHT_WORDS.onlyAssignee, { task: null, layer: { kind: "filter", only: "assignee" } }, asked.query.assignee && filterName(asked.query.assignee, teams)),
    ...(asked.labels > 0 ? [step("label", SPOTLIGHT_WORDS.onlyLabel, { task: null, layer: { kind: "filter", only: "label" } }, asked.query.label)] : []),
  ];
  const agents = asked.people.filter((who) => !chosenAssignee(asked.query.assignee, who));
  /** The app's own names that `of` names: every act and list with nothing
   * typed, else those that begin so; the values; an agent by a whole name. */
  const namedBy = (of: string) => {
    const begins = (...names: string[]) => of === "" || names.some((name) => beginsSo(name, of));
    const values = openId === null ? [] : asked.values(of).map((value) => valueRow(openId, value));
    return {
      acts: acts.filter(({ also = "", row }) => begins(row.name, also)).map(({ row }) => row),
      lists: lists.filter(({ name }) => begins(name)),
      whole: values.filter(({ sure }) => sure),
      begun: values.filter(({ sure }) => !sure),
      agents: agents
        .filter(({ role, name }) => (role ?? name).toLowerCase() === of.toLowerCase() || name.toLowerCase() === of.toLowerCase())
        .map((who): SpotlightRow => {
          const by = { assignee: asFilter(who) };
          return { ...row(`only:${filterValue(by)}`, { kind: "only", by }, SPOTLIGHT_WORDS.only(who), who.aside), sure: true };
        }),
    };
  };
  const named = namedBy(text);
  // As typed first; by the other keyboard layout only when that names none.
  const other = Object.values(named).every(({ length }) => length === 0) ? otherLayout(text) : null;
  const names = other === null ? named : namedBy(other);
  const read = (title: string, rows: readonly SpotlightRow[]) => (other === null || rows.length === 0 ? title : readAs(title, other));
  const parent = parentForNew(board, openId);
  const around =
    text === ""
      ? (open === undefined ? [] : aroundOf(board, open)).slice(0, AROUND_ROWS).map(({ task, as }) => taskRow(task, { as }))
      : relatives.map(({ task, hit, as }) => taskRow(task, { hit, as }));
  const shownAround = new Set(around.map(({ value }) => value));
  const recent = (text !== "" ? [] : asked.recent)
    .flatMap((uid) => board.tasks[uid] ?? [])
    .filter((task) => ofTeam(task) && task.head.id !== openId && !shownAround.has(task.head.uid))
    .slice(0, asked.scoped ? undefined : openId === null ? SECTION_ROWS : RECENT_BESIDE);

  const sections = [
    { title: SPOTLIGHT_WORDS.around(openId ?? ""), items: text === "" ? around : [] },
    { title: asked.scoped ? "Tasks" : SPOTLIGHT_WORDS.recent, items: recent.map((task) => taskRow(task)) },
    { title: SPOTLIGHT_WORDS.change(openId ?? ""), items: text === "" ? names.acts : [] },
    { title: SPOTLIGHT_WORDS.exact, items: exact ? [taskRow(exact, { hit: found.find(({ task }) => task.head.uid === exact.head.uid)?.hit, sure: true })] : [] },
    // Named whole, it is what Enter writes.
    { title: read(SPOTLIGHT_WORDS.set(openId ?? ""), names.whole), items: names.whole },
    { title: read(SPOTLIGHT_WORDS.agent, names.agents), items: names.agents },
    { title: SPOTLIGHT_WORDS.around(openId ?? ""), items: text === "" ? [] : around },
    { title: one === null ? SPOTLIGHT_WORDS.ofAll : SPOTLIGHT_WORDS.ofTeam(one.name), items: rows([...own.filter(({ task }) => isOpen(task)), ...own.filter(({ task }) => !isOpen(task))]) },
    { title: SPOTLIGHT_WORDS.ofOthers, items: rows(further.filter(({ task }) => !ofTeam(task))) },
    { title: SPOTLIGHT_WORDS.inText, items: rows(others.filter(({ hit }) => hit.title.length === 0 && hit.snippet !== null)) },
    { title: read(SPOTLIGHT_WORDS.change(openId ?? ""), [...names.begun, ...names.acts]), items: text === "" ? [] : [...names.begun, ...names.acts] },
    // The count is this text's own answer's: an older one's is another's.
    {
      title: read(SPOTLIGHT_WORDS.list, names.lists),
      items: [...names.lists, ...(pending || inList === 0 ? [] : [row("list", { kind: "list", text }, SPOTLIGHT_WORDS.showInList(text), SPOTLIGHT_WORDS.inList(inList, !!listMatches?.more, asked.query, teams))])],
    },
    {
      title: SPOTLIGHT_WORDS.create,
      // What is typed there is lost by no other's title.
      items:
        asked.writing !== null
          ? [row("go-on", { kind: "goOn" }, SPOTLIGHT_WORDS.goOn, asked.writing, true)]
          : [
              make("new-task", null, SPOTLIGHT_WORDS.newTask(text)),
              ...(parent === null ? [] : [make("new-under", parent, SPOTLIGHT_WORDS.newUnder(text))]),
            ],
    },
  ];
  return { sections: sections.filter(({ items }) => items.length > 0), pending, note: pending || text === "" ? null : noteOf(text, answer, exact !== undefined || found.length > 0) };
}

function noteOf(text: string, answer: TextAnswer | null, any: boolean): string | null {
  if (answer?.matches == null) return SPOTLIGHT_WORDS.failed;
  if (!any) return QUERY_WORDS.nothing(text, NOT_NARROWED);
  return answer.matches.more && !answer.matches.next ? FOUND_WORDS.more : null;
}
