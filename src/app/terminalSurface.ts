import { errorMessage } from "@keepdeck/plugin-api";
import type { RetainedTerminal, TerminalRetention } from "./terminalRetention";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { CssPoint } from "../ipc/generated/terminal/CssPoint";
import type { CssRect } from "../ipc/generated/terminal/CssRect";
import type { Findings } from "../ipc/generated/terminal/Findings";
import type { HoleForm } from "../ipc/generated/terminal/HoleForm";
import type { Input } from "../ipc/generated/terminal/Input";
import type { Link } from "../ipc/generated/terminal/Link";
import type { MarkerFormat } from "../ipc/generated/terminal/MarkerFormat";
import type { Pointer } from "../ipc/generated/terminal/Pointer";
import type { Search } from "../ipc/generated/terminal/Search";
import type { TerminalFact } from "../ipc/generated/terminal/TerminalFact";
import type { ViewId } from "../ipc/generated/terminal/ViewId";
import { log } from "../ipc/log";
import { claimTerminalWheel, copyTerminal, inputTerminal, layoutTerminals, searchTerminal, selectTerminal, terminalLink } from "../ipc/terminal";
import { cellBox } from "../presentation/arrangement/geometry";
import type { PersonInput } from "../presentation/hints";
import { blurOf, FLOATING, FLOOR, floorCut, SCRIM_FILTERS, SCRIMS, STAGE, stageCut, type MeasuredScrim, type StageCut } from "../presentation/terminal/covers";
import { createHolePointer, type PointerEventFields } from "../presentation/terminal/holePointer";
import type { CopyRefusal } from "../presentation/terminal/holeStatus";
import { createKeyClassifier, typesText, type KeyEventFields, type KeyVerdict } from "../presentation/terminal/keyClassifier";
import { pointerCursor } from "../presentation/terminal/pointerCursor";
import { rootSurface, type SurfaceFacts } from "../presentation/terminal/surfaceFacts";
import { layoutOf, markerTransform, sends, type MeasuredHole } from "../presentation/terminal/surfaceLayout";
import type { StageGesture } from "./stageGesture";
import type { StageMeasures } from "./stageMeasure";
import type { TerminalWindow } from "./terminalWindow";
import type { WindowPhaseOnPage } from "./windowPhase";

/** The page's half of the window's terminals: the holes they show through. */
export interface TerminalSurface {
  /** A surface that covers holes can hold a pane's focus request until
   * the hole is interactive again, or drop it when the pane lets go. */
  coveredFocus?(input: HTMLTextAreaElement, intent: "take" | "release"): boolean;
  /** Show `session`'s terminal through `element`, as a view of its own,
   * measured every frame something may have moved it, its input — the
   * hole's text input, where the keyboard and the IME are focused — and the
   * pointer and the wheel over it handed to the terminal, its links and its
   * find to `calls`, until the answer's `release`. */
  hole(element: HTMLElement, session: SessionId, calls: HoleCalls, owner?: TerminalRetention | null): Hole;
}

/** What a hole calls on: its terminal's links, each at the point clicked
 * (CSS px from the hole's top-left) — opens the one a Cmd-click found
 * there, and tells a plain click on one how to open it — the find the
 * hole's Cmd+F asks for, what its view tells of its search, whether the
 * frame it is to show is late, and whether it could not be read: each told
 * as that changes, and no more once the hole is hidden or let go, or its
 * terminal fell or is freed. `unreached` is told each time its view could not
 * be taken to the hit or the row the person sent it to, while the hole is
 * shown and its terminal lasts. `lost` is whether the terminal's history lost
 * lines for want of room: told once the hole is shown, if it did before,
 * then as it changes. `copied` is what came of the last copy of its view's
 * selection: why it was refused, or none when the clipboard took its text;
 * a copy of nothing says nothing. */
export interface HoleCalls {
  open(link: Link, at: CssPoint): void;
  hint(at: CssPoint): void;
  find(): void;
  findBar?(): HTMLElement | null;
  found(findings: Findings): void;
  late(late: boolean): void;
  unreadable(unreadable: boolean): void;
  unreached(): void;
  lost(lost: boolean): void;
  copied(refused: CopyRefusal | null): void;
}

/** A hole as its view's: `search` in it, whether the person's input
 * through it reaches its program — every hole's does until it says — its
 * form when it is a tile's — none until it says one — until `release` lets
 * it go. */
export interface Hole {
  search(search: Search): void;
  input(on: boolean): void;
  form(form: HoleForm | null): void;
  /** Detach this element. A retained view survives until its session closes
   * or its owning plugin view is disposed. */
  release(): void;
}

/** What the surface measures the stage by and for: the window's phase on
 * the page, whose fact names the settled window the shell stands in the view
 * of, the owner of the stage's last measure, and the divider's gesture,
 * which holds every terminal's size while it lasts. */
export interface StageMeasuring {
  phase: Pick<WindowPhaseOnPage, "inView" | "subscribe">;
  measure: Pick<StageMeasures, "set">;
  gesture: Pick<StageGesture, "held" | "subscribe">;
}

/** Who is told of the person's input a hole hands its agent — a key sent,
 * Cmd held or not, text typed, a composition begun — as it goes: told,
 * never asked, so nothing it does holds the input back. */
export interface PersonHeard {
  heard(input: PersonInput): void;
}

/** The root's attribute that says how the page sits over the display
 * (terminal.css paints the chain to the holes by it). */
const ROOT_SURFACE = "data-terminals";

/** What a claim answered: the epoch marker, in its format, on the page. */
interface Claimed {
  format: MarkerFormat;
  marker: HTMLElement;
}

/** A box as the page measured it, from the viewport's top-left. */
function rectOf(element: Element): CssRect {
  const box = element.getBoundingClientRect();
  return { x: box.x, y: box.y, width: box.width, height: box.height };
}

/** Every scrim on the page as it is now: its boxes, and the filters it
 * blurs the page under it by, as it computes them. */
function measureScrims(): MeasuredScrim[] {
  return Array.from(document.querySelectorAll<HTMLElement>(SCRIMS), (scrim) => {
    const style = getComputedStyle(scrim);
    return { boxes: scrim.getClientRects().length, filters: SCRIM_FILTERS.map((filter) => style.getPropertyValue(filter)) };
  });
}

/** A hole as the surface holds it: its box, the terminal it shows, its
 * text input, if it has one, whether the person's input through it reaches
 * the program, its form when it is a tile's, what it calls on, whether
 * its view selects anything and has a link under the pointer, as the view
 * last said, whether the last frame showed it, whether its terminal is over
 * — fallen or freed — whether its view's frame is late, whether it could
 * not be read and whether its terminal's history lost lines, as `calls` was
 * last told, and the number of the copy whose answer it still hears. */
interface HeldHole {
  element: HTMLElement;
  session: SessionId;
  textarea: HTMLTextAreaElement | null;
  input: boolean;
  form: HoleForm | null;
  calls: HoleCalls;
  native: RetainedTerminal;
  link: boolean;
  shown: boolean;
  over: boolean;
  late: boolean;
  unreadable: boolean;
  lost: boolean;
  copy: number;
}

/**
 * Start this page life's surface over the window's terminals `terminals` has
 * claimed — once, at the page's start — and from the claim's answer on keep
 * the display placing each view under its hole. Whatever may have moved a
 * hole (a hole registered or let go, a hole resized, the window resized,
 * the screen's resolution, anything on the page that changed) asks for one
 * frame; so does the stage resized, each time the window's phase lays
 * the shell anew, and each change of `gesture`. That frame measures every
 * hole, the scrims shown — a
 * dialog's backdrop, a peek — the stage and the dock floating over it, and
 * the dock's floor, and cuts the stage where the dock covers it and the floor
 * where a terminal shows in the dock. It hands `measure` the stage's
 * measure: its area, the settled window the shell stands in the view of as
 * `phase` says it then — none while it says none; the viewport is never
 * compared with the view here. When the layout — the holes, each as
 * the dock cuts it, taking input and of the form it says, the blur the
 * scrims put over them, whether a divider's gesture holds every terminal's
 * size, as `gesture` says then, and the stage's area — differs from the
 * last one sent —
 * the first always does, so the display's start check has a layout to wait
 * on — or a hole was let go since, it is a new epoch: the marker moved to
 * it, and the layout sent unawaited, in the same frame, so the display
 * places it, blurred and cut as the page is, in the commit that shows the
 * marker there. A released view is forgotten once in that layout unless
 * released before the claim. A plugin owner can retain a detached view
 * across visits, with no associated element or keyboard listeners.
 *
 * Each hole's text input is the terminal's: its keys as the classifier
 * sorts them, a composition while it lasts and the text it ends in, text an
 * input method or dictation puts in, a paste of the pasteboard, its focus —
 * each sent to the terminal in order, the input left empty — what the
 * person writes naming the hole's view, so the terminal drops it while the
 * layout lists the view without input (`Hole.input`). Where the
 * terminal says its caret stands, the input stands too, so an input
 * method's candidates show at the cursor. While its view says it selects,
 * the copy chord and a copy copy the selection. Its Cmd+F calls its find;
 * its searches go to its view in the order of its input, and what its view
 * says its search finds goes to its `found`. Whether its view's frame is
 * late goes to its `late`, and whether it could not be read to its
 * `unreadable`, heard of its own terminal alone and only while the hole is
 * shown and that terminal lasts: the surface ends them by itself with any
 * of these, whether or not the terminal says so. That its view could not be
 * taken where the person sent it goes to its `unreached`, heard as those are,
 * each time it is said. That the terminal's history lost lines goes to the
 * `lost` of each of its holes, as the facts kept say it: to one shown later
 * or hidden meanwhile once it shows. What came of a copy goes to its
 * `copied`. Each key it sends its agent,
 * each text it types and each composition begun is told `person` as it
 * goes; a copy, a select all, a find and a paste give the agent no key, and
 * are not.
 *
 * The pointer over each hole is its view's too: a press, the moves of a
 * drag — inside the hole or out of it — and of a hover, at most one a
 * frame, and the release, in order; the hole shows the cursor its view says
 * it shows. A Cmd-click opens the link its view finds under it; a plain
 * click on a link is told how to open it. The wheel over a hole claims the
 * window's scroll gesture for its view, at most once a frame, at the
 * pointer's point.
 */
export function startTerminalSurface(
  terminals: Pick<TerminalWindow, "claimed" | "facts" | "subscribe">,
  { phase, measure, gesture }: StageMeasuring,
  person: PersonHeard,
): TerminalSurface {
  const views = new Map<ViewId, RetainedTerminal>();
  const holes = new Map<ViewId, HeldHole>();
  let claimed: Claimed | null = null;
  let nextView: ViewId = 1;
  let epoch = 0;
  let sent: string | null = null;
  // The views of the holes let go since the layout sent last — none before
  // the claim answered: no layout listed them, and none will.
  let gone: ViewId[] = [];
  let requested = false;
  // The clip-path the surface last cut each of the stage and the dock's
  // floor by. Only the surface cuts them: one it has not cut is whole.
  const cuts = new WeakMap<HTMLElement, string>();
  // The stage whose resizes ask for a frame: the one the last frame found.
  let watched: HTMLElement | null = null;
  let obscured: { view: ViewId; field: HTMLElement; from?: Element | null } | null = null;
  // A new focus owner cancels restoration, even if it later disappears.
  document.addEventListener("focusin", () => { obscured = null; }, true);

  function request(): void {
    if (claimed === null || requested) return;
    requested = true;
    requestAnimationFrame(frame);
  }

  /** `element` cut by `clipPath`, written only when it changes: the write
   * is a change on the page, and asks for a frame of its own. */
  function cut(element: HTMLElement, clipPath: string): void {
    if ((cuts.get(element) ?? "") === clipPath) return;
    element.style.clipPath = clipPath;
    cuts.set(element, clipPath);
  }

  /** Watch `stage` resize from now on, and no other: the stage a frame
   * found, a new one or none. */
  function watch(stage: HTMLElement | null): void {
    if (stage === watched) return;
    if (watched !== null) resized.unobserve(watched);
    if (stage !== null) resized.observe(stage);
    watched = stage;
  }

  function frame(): void {
    requested = false;
    if (claimed === null) return;
    const stage = document.querySelector<HTMLElement>(STAGE);
    watch(stage);
    const floor = document.querySelector<HTMLElement>(FLOOR);
    const dock = floor?.parentElement ?? null;
    const measured: MeasuredHole[] = Array.from(holes, ([view, { element, session, input, form }]) => ({
      view,
      session,
      form,
      input,
      rect: rectOf(element),
      visibility: getComputedStyle(element).visibility,
      staged: stage?.contains(element) ?? false,
      docked: dock?.contains(element) ?? false,
    }));
    const blur = blurOf(measureScrims());
    let box: CssRect | null = null;
    let staged: StageCut | null = null;
    let inView: number | null = null;
    if (stage !== null) {
      box = rectOf(stage);
      inView = phase.inView();
      const floating = document.querySelector(FLOATING);
      // A compositor translation produces no resize or DOM mutation. Track
      // the moving edge until the final frame, including a reversed slide.
      if (floating?.getAnimations?.().some((animation) => animation.playState === "running")) request();
      staged = stageCut(box, floating === null ? null : rectOf(floating));
      cut(stage, staged.clipPath);
    }
    const layout = layoutOf(measured, { blur, cut: staged }, { box, held: gesture.held() }, gone);
    // A find bar is a sibling of its hole. Both lose focus and tab stops
    // together, without disturbing another pane on the visible stage.
    for (const [view, hole] of holes) {
      const covered = layout.covered.has(view);
      const bar = hole.calls.findBar?.();
      const active = document.activeElement;
      if (covered && active instanceof HTMLElement && (active === hole.textarea || bar?.contains(active))) {
        obscured = { view, field: active };
        active.blur();
      }
      hole.element.toggleAttribute("inert", covered);
      bar?.toggleAttribute("inert", covered);
    }
    const previous = obscured;
    if (previous && !layout.covered.has(previous.view)) {
      obscured = null;
      const hole = holes.get(previous.view);
      const { field } = previous;
      if (hole?.input && field.isConnected && stage?.contains(field) && !field.closest("[inert]")
        && (document.activeElement === document.body || document.activeElement === previous.from)
        && layout.shown.some(({ view }) => view === previous.view)) {
        field.focus({ preventScroll: true });
      }
    }
    if (layout.stage !== null) measure.set({ area: layout.stage, n: inView });
    const shown = new Set(layout.shown.map((placed) => placed.view));
    for (const [view, hole] of holes) {
      hole.shown = shown.has(view);
      if (!hole.shown) endFrame(hole);
      tellLost(hole);
    }
    if (floor !== null) cut(floor, floorCut(rectOf(floor), layout.docked));
    if (!sends(layout, sent)) return;
    sent = layout.key;
    gone = [];
    epoch += 1;
    claimed.marker.style.transform = markerTransform(epoch, claimed.format);
    layoutTerminals({ epoch, shown: layout.shown, ghost: null, blur: layout.blur, gone: [...layout.gone], held: layout.held, stage: layout.stage }, layout.terminals).catch((thrown: unknown) => log.warn("web:terminal", `layout: ${errorMessage(thrown)}`));
  }

  function showThrough(facts: SurfaceFacts): void {
    const root = rootSurface(facts);
    if (root === null) document.documentElement.removeAttribute(ROOT_SURFACE);
    else document.documentElement.setAttribute(ROOT_SURFACE, root);
  }

  /** The hole's input to where `view`'s caret stands, in its cells. */
  function placeInput(view: ViewId, col: number, row: number): void {
    const input = holes.get(view)?.textarea;
    const cell = terminals.facts().cell;
    if (!input || cell === null) return;
    const box = cellBox(col, row, cell.metrics, cell.scale);
    input.style.left = `${box.left}px`;
    input.style.top = `${box.top}px`;
    input.style.width = `${box.width}px`;
    input.style.height = `${box.height}px`;
  }

  /** Tell `hole` whether its view's frame is late, or could not be read,
   * when that changes. */
  function tellFrame(hole: HeldHole, what: "late" | "unreadable", on: boolean): void {
    if (hole[what] === on) return;
    hole[what] = on;
    hole.calls[what](on);
  }

  /** No frame is awaited in `hole` any more. */
  function endFrame(hole: HeldHole): void {
    tellFrame(hole, "late", false);
    tellFrame(hole, "unreadable", false);
  }

  /** Tell `hole` whether its terminal's history lost lines, while it is
   * shown and when that is not what it was last told. */
  function tellLost(hole: HeldHole): void {
    const lost = terminals.facts().lost.has(hole.session);
    if (!hole.shown || hole.lost === lost) return;
    hole.lost = lost;
    hole.calls.lost(lost);
  }

  function hear(fact: TerminalFact): void {
    showThrough(terminals.facts());
    if (fact.kind === "caret") placeInput(fact.view, fact.col, fact.row);
    if (fact.kind === "selected") {
      const view = views.get(fact.view);
      if (view) view.selects = fact.has;
    }
    if (fact.kind === "found") holes.get(fact.view)?.calls.found(fact.findings);
    if (fact.kind === "late" || fact.kind === "unreadable" || fact.kind === "unreached") {
      const hole = holes.get(fact.view);
      if (hole?.session === fact.session && hole.shown && !hole.over) {
        if (fact.kind === "unreached") hole.calls.unreached();
        else tellFrame(hole, fact.kind, fact.kind === "late" ? fact.late : fact.unreadable);
      }
    }
    if (fact.kind === "historyLost") {
      for (const hole of holes.values()) if (hole.session === fact.session) tellLost(hole);
    }
    if (fact.kind === "fell" || fact.kind === "freed") {
      for (const hole of holes.values()) {
        if (hole.session !== fact.session) continue;
        hole.over = true;
        endFrame(hole);
        tellLost(hole);
      }
    }
    if (fact.kind === "hover") {
      const hole = holes.get(fact.view);
      if (!hole) return;
      hole.element.style.cursor = pointerCursor(fact.cursor);
      hole.link = fact.link;
    }
  }

  const resized = new ResizeObserver(request);
  new MutationObserver((records) => {
    if (records.some((record) => record.target !== claimed?.marker)) request();
  }).observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  window.addEventListener("resize", request);
  phase.subscribe(request);
  gesture.subscribe(request);
  // The ratio only arms the query: what a hole holds in cells is sized by
  // the display's own Scale fact.
  const watchResolution = (): void => {
    matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener(
      "change",
      () => {
        request();
        watchResolution();
      },
      { once: true },
    );
  };
  watchResolution();
  showThrough(terminals.facts());
  terminals.subscribe(hear);
  void terminals.claimed().then((answer) => {
    if (answer?.kind !== "claimed") return;
    const marker = document.createElement("div");
    marker.className = "terminal-marker";
    marker.style.width = `${answer.marker.width}px`;
    marker.style.height = `${answer.marker.height}px`;
    document.body.append(marker);
    claimed = { format: answer.marker, marker };
    request();
  });

  function allocate(): RetainedTerminal {
    const id = nextView++;
    const view: RetainedTerminal = {
      id,
      selects: false,
      forget() {
        views.delete(id);
        if (claimed !== null) gone.push(id);
        request();
      },
    };
    views.set(id, view);
    return view;
  }

  return {
    coveredFocus(input, intent) {
      if (intent === "release") {
        if (obscured && holes.get(obscured.view)?.textarea === input) obscured = null;
        return false;
      }
      if (!input.closest("[inert]")) return false;
      for (const [view, hole] of holes) {
        if (hole.textarea === input && hole.element.hasAttribute("inert")) {
          // An explicit handoff may start on a button that keeps focus.
          // Any subsequent focusin cancels this request, even on that button.
          obscured = { view, field: input, from: document.activeElement };
          return true;
        }
      }
      return false;
    },
    hole(element, session, calls, owner) {
      const native = owner ? owner.retain(session, allocate) : allocate();
      if (!native) return { search() {}, input() {}, form() {}, release() {} };
      native.attachment?.detach();
      const view = native.id;
      const textarea = element.querySelector("textarea");
      const hole: HeldHole = { element, session, textarea, input: !owner, form: null, calls, native, link: false,
        shown: false, over: false, late: false, unreadable: false, lost: false, copy: 0 };
      const attached = () => holes.get(view) === hole;
      holes.set(view, hole);
      resized.observe(element);
      const keyboard = textarea ? takeInput(textarea, view, hole, person) : null;
      element.style.cursor = pointerCursor("text");
      const letPointerGo = takePointer(hole, view, attached);

      function input(on: boolean) {
        if (!attached() || (on && owner && !owner.interactive()) || hole.input === on) return;
        hole.input = on;
        if (!on) keyboard?.disarm();
        request();
      }
      let searching = false;
      function search(command: Search) {
        if (!attached()) return;
        searching = command.kind !== "end";
        searchTerminal(session, view, command).catch((thrown: unknown) => log.warn("web:terminal", `search: ${errorMessage(thrown)}`));
      }
      const detach = () => {
        if (!attached()) return;
        if (owner && searching) search({ kind: "end" });
        holes.delete(view);
        delete native.attachment;
        if (obscured?.view === view) obscured = null;
        element.removeAttribute("inert");
        hole.calls.findBar?.()?.removeAttribute("inert");
        endFrame(hole);
        hole.copy += 1;
        keyboard?.release(!!owner);
        letPointerGo();
        resized.unobserve(element);
        if (!owner) native.forget();
        request();
      };
      native.attachment = { detach, disarm: () => input(false) };
      request();
      return {
        search,
        input,
        form(form) {
          if (!attached() || hole.form === form) return;
          hole.form = form;
          request();
        },
        release: detach,
      };
    },
  };
}

/** Send `input` to `session`'s terminal: in the order sent, nothing awaited. */
function send(session: SessionId, input: Input): void {
  inputTerminal(session, input).catch((thrown: unknown) => log.warn("web:terminal", `input: ${errorMessage(thrown)}`));
}

/** Listeners on `target`, until they are all removed. */
function listeners(target: HTMLElement) {
  const removers: (() => void)[] = [];
  return {
    on<K extends keyof HTMLElementEventMap>(type: K, listener: (event: HTMLElementEventMap[K]) => void, options?: AddEventListenerOptions): void {
      target.addEventListener(type, listener, options);
      removers.push(() => target.removeEventListener(type, listener, options));
    },
    removeAll(): void {
      for (const remove of removers.splice(0)) remove();
    },
  };
}

/** Put the selection of `hole`'s `view` on the clipboard, and tell the hole
 * what came of it — unless it was let go meanwhile, or copied again: the
 * clipboard is the later copy's. */
function copy(hole: HeldHole, view: ViewId): void {
  const asked = (hole.copy += 1);
  copyTerminal(hole.session, view).then(
    (copied) => {
      if (hole.copy !== asked) return;
      switch (copied.kind) {
        case "nothing":
          return;
        case "text":
          hole.calls.copied(null);
          return;
        case "unreadable":
        case "tooLarge":
          hole.calls.copied(copied.kind);
          return;
      }
    },
    (thrown: unknown) => log.warn("web:terminal", `copy: ${errorMessage(thrown)}`),
  );
}

/**
 * Hand a hole's text input `textarea` to the terminal of `hole`, as
 * `view`'s: until the answer is called. Its keys go as the classifier says,
 * told whether the view selects: a copy chord copies the view's selection,
 * select all selects in it — as a copy from the Edit menu copies the
 * selection when there is one — and the find calls the hole's. A
 * composition is sent as it changes, and once it ends — read after the
 * browser has put its text in, as a composition's own end does not say it
 * reliably — it is sent as none, then its text. Text typed outside a
 * composition (dictation, the emoji picker) is sent as it comes; what any
 * other input put in (an undo, a drop) is dropped. The input is emptied of
 * whatever it is sent, so it only ever holds what is not sent yet. A paste
 * reads the pasteboard in the terminal, and the input's focus is the view's
 * — let go with the input. Each key sent, Cmd held or not, each text sent
 * and each composition begun is told `person` beside what it sends.
 */
function takeInput(textarea: HTMLTextAreaElement, view: ViewId, hole: HeldHole, person: PersonHeard) {
  const { session } = hole;
  let classifier = createKeyClassifier();
  let composing = false;
  let ending: ReturnType<typeof setTimeout> | null = null;
  let focused = false;

  function focus(on: boolean): void {
    focused = on;
    send(session, { kind: "focus", view, on });
  }

  function cancel(event: Event): void {
    event.preventDefault();
    event.stopPropagation();
  }

  function carry(verdict: KeyVerdict, event: KeyboardEvent): void {
    switch (verdict.kind) {
      case "pass":
      case "await":
        return;
      case "send":
        if (!hole.input) return cancel(event);
        if (verdict.cancel) cancel(event);
        send(session, { kind: "key", view, press: verdict.press });
        person.heard({ kind: "key", meta: verdict.press.meta });
        return;
      case "copy":
        cancel(event);
        copy(hole, view);
        return;
      case "selectAll":
        cancel(event);
        selectTerminal(session, view, "all").catch((thrown: unknown) => log.warn("web:terminal", `select: ${errorMessage(thrown)}`));
        return;
      case "find":
        cancel(event);
        hole.calls.find();
        return;
    }
  }

  function flush(): void {
    const text = textarea.value;
    textarea.value = "";
    if (!hole.input || text === "" || hole.element.hasAttribute("inert")) return;
    send(session, { kind: "text", text, submit: false, by: "person", view });
    person.heard({ kind: "text" });
  }

  function endComposition(): void {
    if (ending !== null) clearTimeout(ending);
    ending = null;
    composing = false;
    send(session, { kind: "compose", view, text: "" });
    flush();
  }

  const { on, removeAll } = listeners(textarea);
  on("keydown", (event) => {
    if (hole.element.hasAttribute("inert")) return cancel(event);
    carry(classifier.keydown(fieldsOf(event), hole.native.selects), event);
  });
  on("keypress", (event) => {
    if (hole.element.hasAttribute("inert")) return cancel(event);
    carry(classifier.keypress(fieldsOf(event)), event);
  });
  on("compositionstart", (event) => {
    if (!hole.input || hole.element.hasAttribute("inert")) return cancel(event);
    // A composition begun before the last one's text was read ends that
    // one first.
    if (ending !== null) endComposition();
    composing = true;
    send(session, { kind: "compose", view, text: event.data });
    person.heard({ kind: "text" });
  });
  on("compositionupdate", (event) => {
    if (composing) send(session, { kind: "compose", view, text: event.data });
  });
  on("compositionend", () => {
    if (composing && ending === null) ending = setTimeout(endComposition, 0);
  });
  on("input", (event) => {
    if (composing) return;
    if (event instanceof InputEvent && typesText(event.inputType)) flush();
    else textarea.value = "";
  });
  on("paste", (event) => {
    event.preventDefault();
    if (hole.input && !hole.element.hasAttribute("inert")) send(session, { kind: "pasteboard", view });
  });
  on("copy", (event) => {
    if (!hole.native.selects) return;
    event.preventDefault();
    copy(hole, view);
  });
  on("focus", () => focus(true));
  on("blur", () => focus(false));
  // React can reattach the same textarea to a new view. The old view
  // released its focus, but the DOM still has it and fires no new event.
  if (textarea.ownerDocument.activeElement === textarea) focus(true);
  function disarm() {
    if (ending !== null) clearTimeout(ending);
    ending = null;
    if (composing) send(session, { kind: "compose", view, text: "" });
    composing = false;
    classifier = createKeyClassifier();
    textarea.value = "";
  }
  return {
    disarm,
    release(blur: boolean) {
      removeAll();
      disarm();
      if (focused) focus(false);
      if (blur && textarea.ownerDocument.activeElement === textarea) textarea.blur();
    },
  };
}

/**
 * Hand the pointer and the wheel over `hole` to its terminal, as `view`'s:
 * until the answer is called. A press focuses the hole's input and holds the
 * pointer, so a drag out of the hole still moves, and leaves nothing to the
 * page: no page selection begins in a hole. It is read off the mouse's own
 * press, the one that counts the clicks in a row, and goes as the hole's
 * pointer says: to the view, or to ask it for a link to open. Moves are
 * sent at most one a frame, the last of them, and a press or a release
 * sends the move before it first; the pointer leaving the hole — for what
 * covers it too — moves it out at once, so the view shows no hover there.
 * A press the page loses hold of —
 * the pointer cancelled, its capture lost — is released there all the same,
 * and so is a button let go while another is held: the page is told of that
 * by a move alone.
 * Each wheel event is the page's no
 * more, and claims the window's scroll gesture for the view at most once a
 * frame, at the pointer's last point.
 */
function takePointer(hole: HeldHole, view: ViewId, attached: () => boolean): () => void {
  const { element, session } = hole;
  const pointer = createHolePointer();
  let moved: PointerEvent | null = null;
  let moving = 0;
  let wheeled: CssPoint | null = null;
  let wheeling = 0;

  function at(event: MouseEvent): CssPoint {
    const box = element.getBoundingClientRect();
    return { x: event.clientX - box.left, y: event.clientY - box.top };
  }

  function fields(event: MouseEvent): PointerEventFields {
    const { button, buttons, detail, shiftKey, altKey, ctrlKey, metaKey } = event;
    return { at: at(event), button, buttons, detail, shiftKey, altKey, ctrlKey, metaKey };
  }

  function point(sent: Pointer | null): void {
    if (attached() && sent !== null) send(session, { kind: "pointer", view, pointer: sent });
  }

  function move(): void {
    cancelAnimationFrame(moving);
    moving = 0;
    if (moved === null) return;
    const event = moved;
    moved = null;
    point(pointer.move(fields(event)));
  }

  function moveLater(event: PointerEvent): void {
    moved = event;
    if (moving === 0) moving = requestAnimationFrame(move);
  }

  function claim(): void {
    wheeling = 0;
    const last = wheeled;
    wheeled = null;
    if (attached() && last !== null) claimTerminalWheel(view, last).catch((thrown: unknown) => log.warn("web:terminal", `wheel: ${errorMessage(thrown)}`));
  }

  // The answers need not come in the order of the clicks.
  let clicked = 0;
  let opened = 0;

  function open(at: CssPoint): void {
    const click = ++clicked;
    terminalLink(session, view, at).then(
      (link) => {
        // A later click's link is open: this one would take its place.
        if (!attached() || link === null || click < opened) return;
        opened = click;
        hole.calls.open(link, at);
      },
      (thrown: unknown) => {
        if (attached()) log.warn("web:terminal", `link: ${errorMessage(thrown)}`);
      },
    );
  }

  /** Every press whose button is not among `buttons` released at `event`,
   * the move before it first. */
  function letGo(event: PointerEvent, buttons: number): void {
    move();
    const left = { ...fields(event), buttons };
    for (let sent = pointer.lost(left); sent !== null; sent = pointer.lost(left)) point(sent);
  }

  const { on, removeAll } = listeners(element);
  on("pointerdown", (event) => {
    element.setPointerCapture(event.pointerId);
    // The first button down: whatever was pressed before is not held.
    letGo(event, 0);
  });
  on("mousedown", (event) => {
    event.preventDefault();
    hole.textarea?.focus({ preventScroll: true });
    move();
    const verdict = pointer.down(fields(event), hole.link);
    switch (verdict.kind) {
      case "pass":
        return;
      case "send":
        point(verdict.pointer);
        if (verdict.hint) hole.calls.hint(verdict.pointer.at);
        return;
      case "link":
        open(verdict.at);
        return;
    }
  });
  on("pointermove", (event) => {
    if (!pointer.holds(event.buttons)) letGo(event, event.buttons);
    moveLater(event);
  });
  on("pointerleave", (event) => {
    move();
    const { width, height } = element.getBoundingClientRect();
    point(pointer.leave(fields(event), { width, height }));
  });
  on("pointerup", (event) => {
    move();
    point(pointer.up(fields(event)));
  });
  const lose = (event: PointerEvent): void => letGo(event, 0);
  on("pointercancel", lose);
  on("lostpointercapture", lose);
  on(
    "wheel",
    (event) => {
      event.preventDefault();
      wheeled = at(event);
      if (wheeling === 0) wheeling = requestAnimationFrame(claim);
    },
    { passive: false },
  );
  return () => {
    removeAll();
    cancelAnimationFrame(moving);
    cancelAnimationFrame(wheeling);
  };
}

/** The fields of a keyboard event the classifier reads. */
function fieldsOf(event: KeyboardEvent): KeyEventFields {
  const { code, key, keyCode, charCode, shiftKey, altKey, ctrlKey, metaKey, isComposing } = event;
  return { code, key, keyCode, charCode, shiftKey, altKey, ctrlKey, metaKey, isComposing };
}
