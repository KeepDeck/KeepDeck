import { listed } from "../../domain/listed";
import { STATS_TAB_IDS, type StatsTab } from "../../domain/usage/statsTabs";
import type { UsedWorkspace } from "../../ipc/generated/usage/UsedWorkspace";
import { formatShare } from "../usage/format";
import { sumAmount } from "./statsMeasures";
import type { GroupName } from "./statsNames";
import { periodPhrase } from "./statsPeriods";
import { panelSpec, TAB_SPECS } from "./statsTabs";
import type { Answered } from "./usageQuestions";
import { wholeName, workspaceKey, workspaceNames, type DeckWorkspace } from "./workspaceNames";

/**
 * The workspace scope: one menu beside the period switcher — the two
 * lenses on the numbers, side by side. The closed control names what the
 * numbers are narrowed to; the menu lists every workspace with usage in
 * the period, ranked in the reader's measure with its amount and share, so
 * a pick is never blind. A picked workspace stays listed when the period holds none of its
 * usage. On a tab that never narrows the control idles, as the period
 * switcher does, and keeps the pick.
 */

/** The option value of "every workspace" — no `workspaceKey` is it. */
const EVERY = "every";

interface Choice extends GroupName {
  value: string;
  /** The name in one line, as the closed control says it. */
  whole: string;
  /** What picking it narrows to. */
  workspace: UsedWorkspace | null;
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
  /** The way back to every workspace, named; none while every workspace
   * shows, or while the control idles. */
  clear: string | null;
  /** What a pick narrows, and what it never does. */
  note: string;
}

/** `menu` is what the core said last of the workspaces used; none on a tab
 * that does not ask for them, and before the first answer. */
export function statsScopeView(
  menu: Answered<"menu"> | null,
  input: { tab: StatsTab; repairing?: boolean; picked: UsedWorkspace | null; deck: readonly DeckWorkspace[] },
): StatsScopeView {
  const { tab, repairing = false, picked, deck } = input;
  const value = picked === null ? EVERY : workspaceKey(picked.identity);
  const used = menu?.found.workspaces ?? [];
  const silent = picked === null || used.some((line) => workspaceKey(line.workspace.identity) === value) ? [] : [picked];
  const names = workspaceNames([...used.map((line) => line.workspace), ...silent], deck, menu?.last ?? "");
  const choice = (workspace: UsedWorkspace): Choice => {
    const key = workspaceKey(workspace.identity);
    const name = names.get(key) ?? { name: workspace.name, source: null };
    return { value: key, ...name, whole: wholeName(name), workspace };
  };
  const every = { value: EVERY, name: "All workspaces", source: null, whole: "All workspaces", workspace: null };
  const options: ScopeOptionView[] = [{ kind: "every", ...every, amount: menu === null ? "" : sumAmount(menu.found.sum, menu.question.measure) }];
  if (menu !== null) {
    for (const { workspace, sum, share } of used) {
      options.push({
        kind: "used",
        ...choice(workspace),
        amount: sumAmount(sum, menu.question.measure),
        share: share === null ? "" : formatShare(share),
        bar: share ?? 0,
      });
    }
  }
  for (const workspace of silent) {
    options.push({ kind: "silent", ...choice(workspace), note: menu === null ? "" : `no usage ${periodPhrase(menu.question.span)}` });
  }
  const idle = panelSpec(tab, repairing).scoped !== true;
  return {
    label: "Workspaces",
    value,
    options,
    idle,
    clear: picked === null || idle ? null : "Show every workspace",
    note: SCOPE_NOTE,
  };
}

/** The picked workspace as the newest answer knows it: its name, folder and
 * days can be others than when it was picked. The same object while nothing
 * about it changed. */
export function pickedNow(menu: Answered<"menu"> | null, picked: UsedWorkspace | null): UsedWorkspace | null {
  if (picked === null) return null;
  const key = workspaceKey(picked.identity);
  const told = menu?.found.workspaces.find((line) => workspaceKey(line.workspace.identity) === key)?.workspace;
  return told === undefined || JSON.stringify(told) === JSON.stringify(picked) ? picked : told;
}

/** The workspace an option stands for — none for every workspace. */
export function scopeWorkspace({ options }: StatsScopeView, value: string): UsedWorkspace | null {
  return options.find((option) => option.value === value)?.workspace ?? null;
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
)} always count every workspace.`;
