import type { Asked } from "../../ipc/generated/tasks/Asked";
import { notSavedWords } from "../tasks/boardWords";
import type { TypedLabel } from "../tasks/picks";
import { notAppliedWords, PERSON } from "../tasks/refusalWords";
import { goToActions, navigationRows, teamStep } from "./goTo";
import { group, option, unavailable, type PageView, type PaletteContext } from "./rows";
import type { Mode } from "./session";
import type { Shortcut } from "./shortcuts";
import { destinationRows, taskRows, taskStep } from "./taskRows";

interface Section {
  rows(ctx: PaletteContext, now: number): PageView;
  actions(onlyRunning: boolean, toggle: () => void): Shortcut[];
}

export const sections: Record<Mode, Section> = {
  "Go to": {
    rows: navigationRows,
    actions: goToActions,
  },
  Tasks: { rows: taskRows, actions: () => [] },
};

export function paletteView(ctx: PaletteContext, typed: TypedLabel, now: number): PageView {
  const view = currentView(ctx, typed, now);
  const next = ctx.answer?.matches?.next;
  if (!ctx.startAt && !next) return view;
  const controls = [];
  if (next) controls.push(option("More tasks…", { kind: "turn", next }));
  if (ctx.startAt) controls.push(option("Previous tasks", { kind: "turn" }));
  return { ...view, sections: [...view.sections, group("Task results", controls)] };
}

function currentView(ctx: PaletteContext, typed: TypedLabel, now: number): PageView {
  if (ctx.startAt) return taskRows(ctx, now);
  const { page, mode } = ctx.frame;
  switch (page.kind) {
    case "root": return sections[mode].rows(ctx, now);
    case "members": return navigationRows(ctx, now);
    case "destination": return destinationRows(ctx);
    case "tasks": return ctx.workspace ? taskRows(ctx, now) : unavailable();
    case "task":
    case "preview":
    case "field": return taskStep(ctx, typed, now);
    case "manage":
    case "create":
    case "rename":
    case "assign": return teamStep(ctx);
  }
}

export const words = {
  labels: "Labels",
  missing: "This selection is no longer available.",
  loading: "Loading tasks…",
  unavailable: "Tasks are unavailable.",
  noRunningMembers: "This team has no running agents.",
  empty: "No matches",
  busy: "Saving…",
  alert: "Task update",
  result: (answer: Asked) => {
    if (answer.kind !== "applied") return notAppliedWords(answer, PERSON);
    if (answer.unsaved) return notSavedWords(answer.unsaved);
    return null;
  },
};
