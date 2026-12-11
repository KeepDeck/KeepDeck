import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { CssRect } from "../../ipc/generated/terminal/CssRect";
import type { Epoch } from "../../ipc/generated/terminal/Epoch";
import type { MarkerFormat } from "../../ipc/generated/terminal/MarkerFormat";
import type { Placed } from "../../ipc/generated/terminal/Placed";
import type { ViewId } from "../../ipc/generated/terminal/ViewId";
import type { ViewTerminal } from "../../ipc/generated/terminal/ViewTerminal";
import { cellsOf } from "../arrangement/geometry";
import { holeCut, type StageCut } from "./covers";
import type { SurfaceFacts } from "./surfaceFacts";

/** A terminal's hole as the page measured it in one frame: its view, the
 * terminal it shows, whether the person's input through it reaches the
 * program, its box from the viewport's top-left, its computed
 * `visibility`, whether it lies on the stage, and whether in the dock
 * whose floor paints under it. */
export interface MeasuredHole {
  view: ViewId;
  session: SessionId;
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

/** One frame's layout of the page's terminal views: each view shown at its
 * hole, the terminal each shows, its size in cells and whether it takes
 * input, the blur over them all — and `key`, the three as one value, the
 * same for the same layout — the views let go since the layout sent last,
 * and the boxes of the holes shown in the dock, where its floor is cut
 * (`floorCut`). */
export interface SurfaceLayout {
  shown: Placed[];
  terminals: ViewTerminal[];
  blur: number;
  key: string;
  gone: readonly ViewId[];
  docked: CssRect[];
}

/**
 * The layout the page's holes make, as `facts` size them and `covers`
 * covers them, letting the views `gone` go: holes the page let go — taken
 * out of it, not hidden — since the layout sent last. A hole is shown only
 * while it is visible — a hidden
 * workspace keeps its holes' boxes — and only once the display's cell is
 * known and its box holds at least one cell beside its scrollbar's track:
 * a hole with no box (a pane not displayed) holds none. A hole is
 * counted in the cell and the scale it was measured at, never in the
 * scale told since: between a new scale and its cell, every size stays
 * what it was. A hole on the stage shows the part of it the floating dock
 * leaves, and none of it — not shown — under the dock; its terminal keeps
 * the hole's size. A hole off the stage is never cut. A view not shown is
 * hidden, so its layer and drawables go; listed again, it is drawn anew.
 * A change of blur alone is a new layout too. A hole shown in the dock
 * cuts the dock's floor at its box; one not shown cuts nothing, as its
 * terminal does not show there.
 */
export function layoutOf(holes: readonly MeasuredHole[], facts: SurfaceFacts, covers: Covers, gone: readonly ViewId[]): SurfaceLayout {
  const shown: Placed[] = [];
  const terminals: ViewTerminal[] = [];
  const docked: CssRect[] = [];
  const { cell } = facts;
  const { blur, cut } = covers;
  for (const hole of holes) {
    if (hole.visibility !== "visible" || cell === null) continue;
    const size = cellsOf(hole.rect, cell.metrics, cell.scale, facts.track);
    if (size === null) continue;
    const clip = hole.staged && cut !== null ? holeCut(hole.rect, cut) : null;
    if (clip === "hidden") continue;
    shown.push({ view: hole.view, rect: hole.rect, clip });
    terminals.push({ view: hole.view, session: hole.session, cols: size.cols, rows: size.rows, input: hole.input });
    if (hole.docked) docked.push(hole.rect);
  }
  return { shown, terminals, blur, key: JSON.stringify([shown, terminals, blur]), gone, docked };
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
