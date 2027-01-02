import { listed } from "../../domain/listed";
import { STATS_TAB_IDS, type StatsTab } from "../../domain/usage/statsTabs";
import type { UsedProject } from "../../ipc/generated/usage/UsedProject";
import { formatShare } from "../usage/format";
import { sumAmount } from "./statsMeasures";
import type { GroupName } from "./statsNames";
import { periodPhrase } from "./statsPeriods";
import { panelSpec, TAB_SPECS } from "./statsTabs";
import type { Answered } from "./usageQuestions";
import { wholeName, projectKey, projectNames, type DeckProject } from "./projectNames";

/**
 * The project scope: one menu beside the period menu — the two
 * lenses on the numbers, side by side. The closed control names what the
 * numbers are narrowed to; the menu lists every project with usage in
 * the period, ranked in the reader's measure with its amount and share, so
 * a pick is never blind. A picked project stays listed when the period holds none of its
 * usage. On a tab that never narrows the control idles, as the period
 * switcher does, and keeps the pick.
 */

/** The option value of "every project" — no `projectKey` is it. */
const EVERY = "every";

interface Choice extends GroupName {
  value: string;
  /** The name in one line, as the closed control says it. */
  whole: string;
  /** What picking it narrows to. */
  project: UsedProject | null;
}

export type ScopeOptionView =
  | (Choice & { kind: "every"; amount: string })
  | (Choice & { kind: "used"; amount: string; share: string; bar: number })
  | (Choice & { kind: "silent"; note: string });

export interface StatsScopeView {
  /** The control's accessible name. */
  label: string;
  /** The picked option's value. */
  value: string;
  options: ScopeOptionView[];
  /** The tab never narrows: the control shows the pick and opens nothing. */
  idle: boolean;
  /** The way back to every project, named; none while every project
   * shows, or while the control idles. */
  clear: string | null;
  /** What a pick narrows, and what it never does. */
  note: string;
}

/** `menu` is what the core said last of the projects used; none on a tab
 * that does not ask for them, and before the first answer. */
export function statsScopeView(
  menu: Answered<"menu"> | null,
  input: { tab: StatsTab; repairing?: boolean; picked: UsedProject | null; deck: readonly DeckProject[] },
): StatsScopeView {
  const { tab, repairing = false, picked, deck } = input;
  const value = picked === null ? EVERY : projectKey(picked.identity);
  const used = menu?.found.projects ?? [];
  const silent = picked === null || used.some((line) => projectKey(line.project.identity) === value) ? [] : [picked];
  const names = projectNames([...used.map((line) => line.project), ...silent], deck, menu?.last ?? "");
  const choice = (project: UsedProject): Choice => {
    const key = projectKey(project.identity);
    const name = names.get(key) ?? { name: project.name, source: null };
    return { value: key, ...name, whole: wholeName(name), project };
  };
  const every = { value: EVERY, name: "All projects", source: null, whole: "All projects", project: null };
  const options: ScopeOptionView[] = [{ kind: "every", ...every, amount: menu === null ? "" : sumAmount(menu.found.sum, menu.question.measure) }];
  if (menu !== null) {
    for (const { project, sum, share } of used) {
      options.push({
        kind: "used",
        ...choice(project),
        amount: sumAmount(sum, menu.question.measure),
        share: share === null ? "" : formatShare(share),
        bar: share ?? 0,
      });
    }
  }
  for (const project of silent) {
    options.push({ kind: "silent", ...choice(project), note: menu === null ? "" : `no usage ${periodPhrase(menu.question.span)}` });
  }
  const idle = panelSpec(tab, repairing).scoped !== true;
  return {
    label: "Scope",
    value,
    options,
    idle,
    clear: picked === null || idle ? null : "Show every project",
    note: SCOPE_NOTE,
  };
}

/** The picked project as the newest answer knows it: its name, folder and
 * days can be others than when it was picked. The same object while nothing
 * about it changed. */
export function pickedNow(menu: Answered<"menu"> | null, picked: UsedProject | null): UsedProject | null {
  if (picked === null) return null;
  const key = projectKey(picked.identity);
  const told = menu?.found.projects.find((line) => projectKey(line.project.identity) === key)?.project;
  return told === undefined || JSON.stringify(told) === JSON.stringify(picked) ? picked : told;
}

/** The project an option stands for — none for every project. */
export function scopeProject({ options }: StatsScopeView, value: string): UsedProject | null {
  return options.find((option) => option.value === value)?.project ?? null;
}

const tabList = (tabs: readonly StatsTab[]) =>
  listed(
    tabs.map((tab) => TAB_SPECS[tab].label),
    "and",
  );

/** Read off the tab table, never hand-listed: a tab that starts narrowing
 * moves sides here by itself. */
const SCOPE_NOTE = `Narrows ${tabList(STATS_TAB_IDS.filter((tab) => TAB_SPECS[tab].scoped === true))}. ${tabList(
  STATS_TAB_IDS.filter((tab) => TAB_SPECS[tab].scoped !== true),
)} always count every project.`;
