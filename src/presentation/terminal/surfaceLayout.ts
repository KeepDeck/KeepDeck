import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { CssRect } from "../../ipc/generated/terminal/CssRect";
import type { Epoch } from "../../ipc/generated/terminal/Epoch";
import type { HoleForm } from "../../ipc/generated/terminal/HoleForm";
import type { MarkerFormat } from "../../ipc/generated/terminal/MarkerFormat";
import type { Placed } from "../../ipc/generated/terminal/Placed";
import type { StageArea } from "../../ipc/generated/terminal/StageArea";
import type { ViewId } from "../../ipc/generated/terminal/ViewId";
import type { ViewTerminal } from "../../ipc/generated/terminal/ViewTerminal";
import { holeCut, type StageCut } from "./covers";

/** A terminal's hole as the page measured it in one frame: its view, the
 * terminal it shows, its form when it is a tile's, whether the person's
 * input through it reaches the program, its box from the viewport's
 * top-left, its computed `visibility`, whether it lies on the stage, and
 * whether in the dock whose floor paints under it. */
export interface MeasuredHole {
  view: ViewId;
  session: SessionId;
  form: HoleForm | null;
  input: boolean;
  rect: CssRect;
  visibility: string;
  staged: boolean;
  docked: boolean;
}

/** What covers the page's holes in the same frame: the blur, in CSS px,
 * the scrims shown put over every terminal, and what the floating dock
 * leaves of the stage — none while the page has no stage. */
export interface Covers {
  blur: number;
  cut: StageCut | null;
}

/** The page's stage in the same frame: its box from the viewport's
 * top-left — none while the page has no stage — and whether the person
 * holds a gesture over the deck's layout, which holds every terminal's
 * size until it is let go. */
export interface StageFacts {
  box: CssRect | null;
  held: boolean;
}

/** One frame's layout of the page's terminal views: each view shown at its
 * hole, the terminal each shows, its hole's form and whether it takes
 * input, the blur over them all, whether a gesture holds them and the
 * stage's area — and `key`, the five as one value, the same for the same
 * layout — the views let go since the layout sent last, and the boxes of
 * the holes shown in the dock, where its floor is cut (`floorCut`). */
export interface SurfaceLayout {
  shown: Placed[];
  terminals: ViewTerminal[];
  blur: number;
  held: boolean;
  stage: StageArea | null;
  key: string;
  gone: readonly ViewId[];
  docked: CssRect[];
  /** Visible stage holes completely occluded by the dock. */
  covered: ReadonlySet<ViewId>;
}

/**
 * The layout the page's holes make, as `covers` covers them, on `stage`,
 * letting the views `gone` go: holes the page let go — taken out of it, not
 * hidden — since the layout sent last. A hole is shown while it is
 * visible — a hidden workspace keeps its holes' boxes — however small its
 * box: how many cells it holds, and whether it shows any, is the
 * terminal's to count. Each lists its hole's form as the hole has it,
 * which a tile's terminal is counted by at the stage's area, the stage's
 * box's size. A hole on the stage shows the part of it the floating dock
 * leaves, and none of it — not shown — under the dock; its terminal keeps
 * the hole's size. A hole off the stage is never cut. A view not shown is
 * hidden, so its layer and drawables go; listed again, it is drawn anew. A
 * change of blur, of the hold or of the stage's area alone is a new layout
 * too. A hole shown in the dock cuts the dock's floor at its box; one not
 * shown cuts nothing, as its terminal does not show there.
 */
export function layoutOf(holes: readonly MeasuredHole[], covers: Covers, stage: StageFacts, gone: readonly ViewId[]): SurfaceLayout {
  const shown: Placed[] = [];
  const terminals: ViewTerminal[] = [];
  const docked: CssRect[] = [];
  const covered = new Set<ViewId>();
  const { blur, cut } = covers;
  const { held } = stage;
  const area: StageArea | null = stage.box === null ? null : { width: stage.box.width, height: stage.box.height };
  for (const hole of holes) {
    if (hole.visibility !== "visible") continue;
    const clip = hole.staged && cut !== null ? holeCut(hole.rect, cut) : null;
    if (clip === "hidden") {
      if (cut?.clipPath) covered.add(hole.view);
      continue;
    }
    shown.push({ view: hole.view, rect: hole.rect, clip });
    terminals.push({ view: hole.view, session: hole.session, form: hole.form, input: hole.input });
    if (hole.docked) docked.push(hole.rect);
  }
  return { shown, terminals, blur, held, stage: area, key: JSON.stringify([shown, terminals, blur, held, area]), gone, docked, covered };
}

/** Whether `layout` is sent, the layout sent last keyed `sent`: when it
 * differs from it — the first always does — or it lets a view go, which
 * the core hears once, in the next layout sent, though nothing on the
 * page moved (a hole let go while hidden). */
export function sends(layout: SurfaceLayout, sent: string | null): boolean {
  return layout.key !== sent || layout.gone.length > 0;
}

/** Where the epoch marker stands for `epoch`: moved right one marker width
 * per epoch, round the format's period. */
export function markerTransform(epoch: Epoch, format: MarkerFormat): string {
  return `translateX(${(epoch % format.period) * format.width}px)`;
}
