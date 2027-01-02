import { findTeam, findTeamByName, membersOf, teamsOf, visibleProjects } from "../../domain/deck";
import { anyDestinationMatches, goToView, teamVisible, type GoToRow } from "../goTo/goToView";
import { matching, type RowSection } from "../rowSearch";
import { group, option, step, unavailable, type PageView, type PaletteContext, type Row } from "./rows";
import type { Scope } from "./session";
import type { Shortcut } from "./shortcuts";
import { teamResumeOffer } from "../resumeWords";
import { TEAM_MENU_WORDS } from "../teamMenuView";
import { teamNameIn } from "../tasks/words";
import { assignmentOf, NO_TEAM } from "../tasks/teamOnScreen";
import { inScope, taskRows } from "./taskRows";

export function goToActions(onlyRunning: boolean, toggle: () => void): Shortcut[] {
  return [{ id: "goTo.toggleRunning", chord: "Control+KeyS", label: onlyRunning ? "show all teams" : "only running", run: toggle }];
}

function target(row: GoToRow): Row {
  const place = row.pick;
  const scope = { projectId: place.projectId, teamId: row.teamId, role: place.kind === "agent" ? row.name : undefined };
  const more = row.members ? { label: row.members, pick: step({ kind: "members", scope }) }
    : { label: "manage", pick: step({ kind: "manage", scope }) };
  return { ...row, value: place.kind + ":" + place.projectId + ":" + row.value, pick: { kind: "navigate", place }, more };
}

/** Put the strongest match first, then offer the other kinds of target
 * before the rest of a long group. Preserve recency within each rank. */
function ranked(groups: RowSection<Row>[], query: string): RowSection<Row>[] {
  const needle = query.toLowerCase();
  const words = needle.split(/\s+/);
  const rank = ({ key, name, also, under, sure }: Row) => {
    if (key && sure) return 0;
    const label = name.toLowerCase();
    if (label === needle) return 1;
    if (label.startsWith(needle) || key?.startsWith(needle) || key?.startsWith("task-" + needle)) return 2;
    if (words.every((word) => label.includes(word) || key?.includes(word))) return 3;
    if (also?.toLowerCase().includes(needle)) return 4;
    return under ? 6 : 5;
  };
  const sorted = groups.map(({ title, items }) => {
    const rows = items.map((item) => ({ item, rank: rank(item) })).sort((a, b) => a.rank - b.rank);
    return { title, items: rows.map(({ item }) => item), rank: rows[0].rank };
  }).sort((a, b) => a.rank - b.rank);
  const [first, ...other] = sorted;
  if (!first) return [];
  const [best, ...rest] = first.items;
  const result = [group(first.title, [{ ...best, sure: true }])];
  for (const { title, items } of other) result.push(group(title + " · " + items.length, items));
  if (rest.length) {
    if (other.length) result.push(group("More " + first.title.split(" · ")[0].toLowerCase() + " · " + rest.length, rest));
    else result[0] = group(first.title + " · " + first.items.length, [...result[0].items, ...rest]);
  }
  return result;
}

const manage = (scope: Scope, name: string) => option("Manage team…", step({ kind: "manage", scope }), name);

export function navigationRows(ctx: PaletteContext, now: number): PageView {
  const { facts, frame: { text, page } } = ctx;
  const query = text.trim();
  const inside = page.kind === "members" ? page.scope : null;
  const navigation = { ...facts, openTeamId: query ? null : facts.openTeamId };
  const view = goToView(navigation, text, inside?.teamId);
  const sections = view.sections.map(({ title, items }) => group(title, items.map(target))).filter((g) => g.items.length);
  if (inside) {
    if (!view.crumb) return unavailable();
    const [actions] = matching([group(view.crumb, [manage(inside, view.crumb)])], text);
    return { sections: [...sections, actions], placeholder: view.placeholder, crumbs: [view.crumb] };
  }
  if (!query) {
    const current = facts.openTeamId && ctx.project && findTeam(ctx.project, facts.openTeamId);
    if (current && ctx.project && teamVisible(facts, current.id)) {
      const row = manage({ teamId: current.id, projectId: ctx.project.id }, current.name);
      sections.push(group("Current team", [{ ...row, more: { label: "manage", pick: row.pick } }]));
    }
    return { sections, placeholder: view.placeholder, empty: view.empty };
  }
  const tasks = taskRows(ctx, now);
  const hits = tasks.sections.flatMap((section) => section.items);
  if (hits.length) sections.push(group("Tasks · " + ctx.project?.name, hits));
  const results = ranked(sections, query);
  const hiddenOnly = facts.teamFilter && !sections.length && anyDestinationMatches(navigation, text);
  const label = facts.teamFilter ? "Show all teams" : "Show only running teams";
  const toggle = group(hiddenOnly ? "Matches in hidden teams" : "View", [option(label, { kind: "toggle" }, "⌃S")]);
  if (hiddenOnly || (query.length >= 2 && label.toLowerCase().includes(query.toLowerCase()))) results.push(toggle);
  return { sections: results, placeholder: view.placeholder, pending: tasks.pending, empty: view.empty, note: ctx.answer?.matches === null ? tasks.note : null };
}

export function teamStep(ctx: PaletteContext): PageView {
  const { frame: { page, text }, board, project } = ctx;
  if (!("scope" in page) || !project) return unavailable();
  const { scope } = page;
  const team = page.kind === "create" && scope.teamId === NO_TEAM.id ? NO_TEAM : findTeam(project, scope.teamId);
  const members = membersOf(project, scope.teamId);
  const agent = scope.role && members.find((p) => p.team.role === scope.role);
  if (!team || (scope.role && !agent) || !visibleProjects([project]).length) return unavailable();
  const name = scope.role ?? team.name;
  const crumbs = [name];
  const q = text.trim();
  if (page.kind === "rename") {
    const row = option(q ? "Rename to “" + q + "”" : "Type a team name", { kind: "rename", scope });
    const refusal = !q ? "Enter a name" : findTeamByName(project, q) ? "Name already in use" : undefined;
    return { placeholder: "New team name…", crumbs, sections: [group("Rename team", [{ ...row, refusal }])] };
  }
  if (page.kind === "create") {
    if (page.life !== ctx.life) return unavailable();
    const item = option(q ? "Create “" + q + "”" : "New task…", { kind: "create", scope }, scope.role);
    const target = teamNameIn(teamsOf(project), assignmentOf(team.id));
    return {
      placeholder: "Task title…", crumbs: [scope.role ? target + " · " + scope.role : target],
      sections: [group(team.id === NO_TEAM.id ? target : "Create in " + target, [{ ...item, makes: true, busy: !board || !q }])],
    };
  }
  const own = Object.values(board?.tasks ?? {}).filter((task) => task.head.teamId === team.id);
  if (page.kind === "assign" && agent) {
    const choices = own.filter((task) => !inScope(task, scope)).map(({ head }): Row => ({
      value: head.uid, key: head.id, name: head.title, aside: head.assignee ?? undefined,
      pick: { kind: "write", field: "assignee", uid: head.uid, value: agent.team.role, chosen: false },
    }));
    return { placeholder: "Find a task to assign…", crumbs, sections: matching([group("Assign to " + name, choices)], text) };
  }
  const projectId = project.id;
  const rows = [
    agent ? option("Go to agent", { kind: "navigate", place: { kind: "agent", projectId, paneId: agent.id } }, team.name)
      : option("Go to team", { kind: "navigate", place: { kind: "team", projectId, teamId: team.id } }, team.name),
    { ...option("New task…", step({ kind: "create", scope, life: ctx.life }), name), busy: !board },
    option("Show tasks", step({ kind: "tasks", scope }), board ? String(own.filter((task) => inScope(task, scope)).length) : undefined),
  ];
  if (agent) rows.push(option("Assign task…", step({ kind: "assign", scope })));
  else {
    if (members.length) rows.push(option("Show agents", step({ kind: "members", scope }), String(members.length)));
    const acts = ctx.facts.teamActs?.(projectId, team.id);
    if (acts) {
      const resume = teamResumeOffer(acts.resume);
      if (resume) rows.push(option(resume, { kind: "controlTeam", scope, action: "resume" }, team.name));
      if (acts.suspend.take.length) rows.push(option(TEAM_MENU_WORDS.label.suspend + "…", { kind: "controlTeam", scope, action: "suspend" }, team.name));
    }
    rows.push(option("Rename team…", step({ kind: "rename", scope }), team.name));
  }
  return { placeholder: agent ? "Manage agent…" : "Manage team…", crumbs, sections: matching([group(name, rows)], text) };
}
