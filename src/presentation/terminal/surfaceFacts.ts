import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { CellMetrics } from "../../ipc/generated/terminal/CellMetrics";
import type { ScrollerStyle } from "../../ipc/generated/terminal/ScrollerStyle";
import type { TerminalFact } from "../../ipc/generated/terminal/TerminalFact";

/** The display's cell, in physical pixels, and the scale — physical pixels
 * to a CSS px — it was measured at: the two that place a cell in a hole,
 * always together. */
export interface MeasuredCell {
  metrics: CellMetrics;
  scale: number;
}

/**
 * What the page knows of the window's terminals, from the facts its claim's
 * channel told it: the display's cell, with the scale it was measured at,
 * which places a view's text input at its caret; whether the page shows
 * the display through; how the system shows scrollbars, which a view's
 * scrollbar follows, and the track it takes beside a view's grid; each
 * terminal's title, until the terminal is freed; and the terminals whose
 * history lost lines.
 */
export interface SurfaceFacts {
  /** The display's last cell, with the scale it came under: none until the
   * display says a cell after a scale. A new scale leaves it as it was until
   * the cell measured at that scale comes after it, so a caret is never
   * placed in a cell of one scale at another. */
  cell: MeasuredCell | null;
  /** Physical pixels to a CSS px (the window's backing scale), as last told;
   * none until the display says it. */
  scale: number | null;
  scroller: ScrollerStyle | null;
  /** The width, in CSS px, a view's scrollbar takes beside its grid in the
   * style last told: none until one is. */
  track: number;
  /** Whether the display shows through the page. */
  transparent: boolean;
  titles: ReadonlyMap<SessionId, string>;
  /** The terminals whose history lost lines for want of memory or disk
   * room, until it is wiped or the terminal falls or is freed. */
  lost: ReadonlySet<SessionId>;
}

/** Before the first fact: nothing known, the page opaque. */
export const NO_FACTS: SurfaceFacts = { cell: null, scale: null, scroller: null, track: 0, transparent: false, titles: new Map(), lost: new Set() };

/** `facts` with no history of `session`'s lost: the same when none was. */
function unlost(facts: SurfaceFacts, session: SessionId): SurfaceFacts {
  if (!facts.lost.has(session)) return facts;
  const lost = new Set(facts.lost);
  lost.delete(session);
  return { ...facts, lost };
}

/** What the page knows once it hears `fact`. A cell is kept with the scale
 * last told — the display says a new scale, then the cell it measures at it
 * — and one told before any scale is no cell. A terminal's last word,
 * `freed`, forgets its title and that its history lost lines: nothing of a
 * released terminal outlives it on the page. One that fell has no history to
 * have lost lines, and says so for whoever words it; nothing on the page
 * keeps that yet, nor a launch, an entry, a caret, what a view's search
 * finds, whether its frame is late or cannot be read, or that it could not be
 * taken where the person sent it, which their own readers hear. */
export function heard(facts: SurfaceFacts, fact: TerminalFact): SurfaceFacts {
  switch (fact.kind) {
    case "cellMetrics":
      return { ...facts, cell: facts.scale === null ? null : { metrics: fact.cell, scale: facts.scale } };
    case "scale":
      return { ...facts, scale: fact.scale };
    case "transparency":
      return { ...facts, transparent: fact.on };
    case "scrollerStyle":
      return { ...facts, scroller: fact.style, track: fact.track };
    case "title":
      if (facts.titles.get(fact.session) === fact.title) return facts;
      return { ...facts, titles: new Map(facts.titles).set(fact.session, fact.title) };
    case "freed": {
      const kept = unlost(facts, fact.session);
      if (!kept.titles.has(fact.session)) return kept;
      const titles = new Map(kept.titles);
      titles.delete(fact.session);
      return { ...kept, titles };
    }
    case "fell":
      return unlost(facts, fact.session);
    case "historyLost":
      return fact.lost ? { ...facts, lost: new Set(facts.lost).add(fact.session) } : unlost(facts, fact.session);
    // Facts other readers hear as they come: a launch, the person's entry,
    // and what a view says — where its text input stands, whether it
    // selects, what the pointer shows over it, what its search finds,
    // whether its frame is late or cannot be read, that it could not be taken
    // where the person sent it. Nothing of them is kept here.
    case "launched":
    case "programStatus":
    case "entered":
    case "caret":
    case "selected":
    case "hover":
    case "found":
    case "late":
    case "unreadable":
    case "unreached":
      return facts;
  }
}

/** How the page's root sits over the window's display: `below` — the
 * display under the page, every box from the root to a hole painting
 * nothing — once the display says it shows through; none otherwise, so a
 * page with no display, or none heard yet, stays opaque. */
export function rootSurface(facts: SurfaceFacts): "below" | null {
  return facts.transparent ? "below" : null;
}
