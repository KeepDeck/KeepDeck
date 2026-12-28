import type { TeamChoice } from "../tasks/teamOnScreen";
import type { GoToFacts } from "../goTo/goToView";
import type { Workspace } from "../../domain/deck";
import type { RowSection } from "../rowSearch";
import type { HeldBoard } from "../tasks/boardView";
import type { TextAnswer } from "../tasks/foundView";
import type { TaskDetailView } from "../tasks/taskDetailView";
import type { PaletteRowView, PaletteView } from "../tasks/palette";
import type { SpotlightRow, SpotlightView } from "../tasks/spotlightView";
import type { Choice, Frame } from "./session";

export interface Row extends Omit<PaletteRowView, "sure"> {
  sure?: boolean;
  busy?: boolean;
  dot?: string;
  matchingLabels?: string;
  marked?: SpotlightRow["marked"];
  under?: SpotlightRow["under"];
  progress?: SpotlightRow["progress"];
  pick: Choice;
  more?: { label: string; pick: Choice };
}

export interface PaletteContext {
  frame: Frame;
  facts: GoToFacts;
  workspace?: Workspace;
  board: HeldBoard | null;
  life: number;
  startAt: number;
  answer: TextAnswer | null;
  recent: readonly string[];
  managed?: { uid: string; acts: PaletteView; card: TaskDetailView } | null;
  tracker?: {
    choice: TeamChoice;
    stageTeam: string | null;
    viewOf(text: string, answer: TextAnswer | null): SpotlightView;
  };
}

export interface PageView {
  placeholder: string;
  sections: readonly RowSection<Row>[];
  crumbs?: string[];
  note?: string | null;
  pending?: boolean;
  several?: boolean;
  empty?: string;
  preview?: string;
}

export const step = (page: Extract<Choice, { kind: "step" }>["page"], text?: string): Choice => ({ kind: "step", page, text });
export function option(name: string, pick: Choice, aside?: string, value = name): Row {
  return { name, pick, aside, value: "command:" + value };
}

export function group(title: string, items: readonly Row[]): RowSection<Row> {
  return { title, items };
}

export function unavailable(): PageView {
  return { placeholder: "Search…", sections: [], empty: "This selection is no longer available." };
}
