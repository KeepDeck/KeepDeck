import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { membersOf, teamsOf, type Project } from "../../domain/deck";
import { matching } from "../rowSearch";
import { taskByKey, type HeldBoard } from "../tasks/boardView";
import { foundPickOf } from "../tasks/foundActs";
import { shownRows } from "../tasks/palette";
import { newTaskTeamPick, type TypedLabel } from "../tasks/picks";
import { NO_QUERY } from "../tasks/queryView";
import { spotlightView, SPOTLIGHT_WORDS, type SpotlightRow } from "../tasks/spotlightView";
import { directValues, taskActs } from "../tasks/taskActs";
import { taskDetailViewOf } from "../tasks/taskDetailView";
import { teamNameIn } from "../tasks/words";
import { assignmentOf, EVERY_TEAM, NO_TEAM, teamsShown } from "../tasks/teamOnScreen";
import { keyIn } from "../tasks/taskKeys";
import { group, option, step, unavailable, type PageView, type PaletteContext, type Row } from "./rows";
import type { Choice, Field, Scope } from "./session";

/** Reuse the board's choices and refusal codes without fetching a task's
 * history, links or attachments for an edit of one of its four fields. */
function details(task: TaskView, board: HeldBoard, project: Project, now: number) {
  return taskDetailViewOf(task, {
    details: null, links: null, mentions: null, refused: null, candidates: {}, plan: null,
  }, board, task.head.teamId === null ? [] : membersOf(project, task.head.teamId).map((pane) => pane.team.role), now, { kind: "off" }, false, teamsOf(project));
}

function isField(id: string): id is Field {
  return id === "status" || id === "priority" || id === "assignee" || id === "label";
}

function fields(view: ReturnType<typeof details>, uid: string, life: number): Row[] {
  return taskActs(view).flatMap(({ id, label, now }) => isField(id)
    ? [option(label, step({ kind: "field", uid, life, assignmentV: view.assignmentV, field: id }), now ?? undefined, uid + ":" + id)] : []);
}

export function taskStep(ctx: PaletteContext, typed: TypedLabel, now: number): PageView {
  const { board, project, frame: { page, text }, life } = ctx;
  if (!project || !board || !("uid" in page) || page.life !== life) return unavailable();
  const task = board.tasks[page.uid];
  if (!task || page.assignmentV !== task.head.assignmentV) return unavailable();
  const { uid, id, title, assignmentV } = task.head;
  const open = option("Open", { kind: "open", uid }, id);
  const crumbs = [id];
  const placeholder = "Find an action…";
  if (page.kind === "preview") return { crumbs, placeholder, preview: id, sections: matching([group(title, [open])], text) };
  const detail = details(task, board, project, now);
  if (page.kind === "field") {
    const view = detail.palette(page.field, typed);
    const pending = page.field === "label" && text !== typed.of;
    return {
      placeholder: view.placeholder, crumbs: [id, view.label], several: view.several,
      pending, empty: view.empty(text), note: view.note,
      sections: shownRows(view.sections, view, text).map(({ title, items }) => group(title, items.map((item) => ({
        ...item, busy: pending || (!view.several && item.chosen),
        pick: { kind: "write", field: page.field, uid, value: item.value, chosen: !!item.chosen },
      })))),
    };
  }
  if (ctx.managed?.uid === uid && ctx.tracker && ctx.frame.back?.mode === "Tasks") {
    const { acts, card } = ctx.managed;
    const sections = shownRows(acts.sections, acts, text).map(({ title, items }) => group(title, items.map((item): Row => {
      const choice = foundPickOf(card, item.value);
      const field = choice?.kind === "layer" && choice.layer.kind === "palette" ? choice.layer.palette : null;
      const pick: Choice = field && isField(field)
        ? step({ kind: "field", uid, life, assignmentV, field }) : { kind: "found", value: item.value };
      return { ...item, pick };
    })));
    return { crumbs, placeholder: acts.placeholder, sections, empty: acts.empty(text) };
  }
  const direct = directValues(detail, text).map(({ field, value, label, now, refusal, whole }): Row => ({
    ...option(label, { kind: "write", uid, field, value, chosen: false }, now),
    refusal: refusal ?? undefined, sure: whole,
  }));
  const items = [open, ...fields(detail, uid, life), option("Preview", step({ kind: "preview", uid, life, assignmentV }))];
  return { crumbs, placeholder, sections: [group("Set on " + id, direct), ...matching([group(title, items)], text)] };
}

export function inScope(task: TaskView, scope: Scope): boolean {
  return task.head.teamId === scope.teamId && (!scope.role || task.head.assignee === scope.role);
}

/** An independent query over destinations. Keep the title on the step,
 * including while the user visits another tab or edits the title. */
export function destinationRows(ctx: PaletteContext): PageView {
  const { project, board, facts, frame: { page, text } } = ctx;
  if (page.kind !== "destination" || !project || !board || page.life !== ctx.life) return unavailable();
  const current = ctx.tracker ? ctx.tracker.stageTeam : project.id === facts.activeId ? facts.openTeamId : null;
  const pick = newTaskTeamPick(project.name, teamsOf(project), board, current);
  return {
    placeholder: pick.placeholder, crumbs: ["New task"], empty: pick.empty(text),
    sections: shownRows(pick.sections, pick, text).map(({ title, items }) =>
      group(page.title ? `“${page.title}”` : title, items.map((item) => ({
        ...item, pick: step({ kind: "create", life: page.life, scope: { projectId: page.projectId, teamId: item.value } }),
      })))),
  };
}

export function taskRows(ctx: PaletteContext, now: number): PageView {
  const { board, project, answer, frame: { page, mode, text }, life } = ctx;
  const placeholder = SPOTLIGHT_WORDS.placeholder;
  if (!board || !project) return { placeholder, sections: [] };
  const scope = page.kind === "tasks" ? page.scope : null;
  const tracker = mode === "Tasks" && !scope ? ctx.tracker : undefined;
  const teams = teamsOf(project);
  const belongs = (uid: string) => !scope || (board.tasks[uid] && inScope(board.tasks[uid], scope));
  const recent = ctx.recent.filter(belongs);
  const words = text.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const view = tracker ? tracker.viewOf(text, answer) : spotlightView({
    text, board, shown: teamsShown(teams, EVERY_TEAM, board.teams), teams, answer, listAnswer: null, openId: null, values: () => [], acts: [],
    query: NO_QUERY, labels: 0, people: [], writing: null,
    recent: words.length ? [] : !scope && recent.length ? recent : Object.keys(board.tasks).reverse().filter(belongs),
    scoped: !!scope,
  });
  const convert = (row: SpotlightRow): Row[] => {
    if (row.pick.kind === "open") {
      const uid = row.value;
      if (!belongs(uid) || (ctx.startAt && row.sure)) return [];
      const pick: Choice = { kind: "open", uid };
      const more = tracker && row.more ? { label: "manage", pick: { kind: "tracker" as const, pick: row.more } }
        : { label: "manage", pick: step({ kind: "task", uid, life, assignmentV: board.tasks[uid].head.assignmentV }) };
      const labels = !row.under && words.length ? board.tasks[uid]?.head.labels.filter((label) =>
        words.some((word) => label.toLowerCase().includes(word))) : null;
      return [{ ...row, pick, more, matchingLabels: labels?.join(" · ") }];
    }
    if (!ctx.startAt && mode === "Tasks" && row.pick.kind === "compose" && row.pick.parent === null) {
      const projectId = project.id;
      const teamId = tracker?.choice.kind === "team" ? tracker.choice.id : teams.length === 0 ? NO_TEAM.id : null;
      const to = scope ?? (teamId ? { projectId, teamId } : null);
      const title = row.pick.title;
      const pick = to ? step({ kind: "create", scope: to, life }, title) : step({ kind: "destination", projectId, life, title });
      return [{ ...row, pick, more: undefined, aside: to ? teamNameIn(teams, assignmentOf(to.teamId)) : undefined }];
    }
    if (!tracker || ctx.startAt) return [];
    return [{ ...row, pick: { kind: "tracker", pick: row.pick }, more: undefined }];
  };
  const sections = view.sections.map(({ title, items }) => group(title, items.flatMap(convert))).filter((g) => g.items.length);
  if (ctx.startAt) return { placeholder, sections, note: view.note, pending: view.pending };
  const key = keyIn(text.trim());
  const exact = key ? taskByKey(board, key) : null;
  if (!tracker && exact && belongs(exact.head.uid) && mode === "Tasks") {
    sections.splice(1, 0, group("Change " + exact.head.id, fields(details(exact, board, project, now), exact.head.uid, life)));
  }
  return { placeholder, sections, note: view.note, pending: view.pending };
}
