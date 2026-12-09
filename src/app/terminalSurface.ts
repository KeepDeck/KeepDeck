import { errorMessage } from "@keepdeck/plugin-api";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { Input } from "../ipc/generated/terminal/Input";
import type { MarkerFormat } from "../ipc/generated/terminal/MarkerFormat";
import type { TerminalFact } from "../ipc/generated/terminal/TerminalFact";
import type { ViewId } from "../ipc/generated/terminal/ViewId";
import { log } from "../ipc/log";
import { copyTerminal, inputTerminal, layoutTerminals, selectTerminal } from "../ipc/terminal";
import { cellBox } from "../presentation/arrangement/geometry";
import { createKeyClassifier, type KeyEventFields, type KeyVerdict } from "../presentation/terminal/keyClassifier";
import { resizesHoles, rootSurface, type SurfaceFacts } from "../presentation/terminal/surfaceFacts";
import { layoutOf, markerTransform, type MeasuredHole } from "../presentation/terminal/surfaceLayout";
import type { TerminalWindow } from "./terminalWindow";

/** The page's half of the window's terminals: the holes they show through. */
export interface TerminalSurface {
  /** Show `session`'s terminal through `element`, as a view of its own,
   * measured every frame something may have moved it, its input — the
   * hole's text input, where the keyboard and the IME are focused — handed
   * to the terminal, until the answer is called. */
  hole(element: HTMLElement, session: SessionId): () => void;
}

/** The root's attribute that says how the page sits over the display
 * (terminal.css paints the chain to the holes by it). */
const ROOT_SURFACE = "data-terminals";

/** What a claim answered: the epoch marker, in its format, on the page. */
interface Claimed {
  format: MarkerFormat;
  marker: HTMLElement;
}

/** A hole as the surface holds it: its box, the terminal it shows, its
 * text input, if it has one, and whether its view selects anything, as the
 * view last said. */
interface Hole {
  element: HTMLElement;
  session: SessionId;
  input: HTMLTextAreaElement | null;
  selects: boolean;
}

/**
 * Start this page life's surface over the window's terminals `terminals` has
 * claimed — once, at the page's start — and from the claim's answer on keep
 * the display placing each view under its hole. Whatever may have moved a
 * hole (a hole registered or let go, a hole resized, the window resized,
 * the screen's resolution, anything on the page that changed, a fact that
 * resizes holes) asks for one frame. That frame measures every hole, and
 * when the layout differs from the last one sent — the first always does,
 * so the display's start check has a layout to wait on — it is a new epoch:
 * the marker moved to it, and the layout sent unawaited, in the same frame,
 * so the display places it in the commit that shows the marker there.
 *
 * Each hole's text input is the terminal's: its keys as the classifier
 * sorts them, a composition while it lasts and the text it ends in, text an
 * input method or dictation puts in, a paste of the pasteboard, its focus —
 * each sent to the terminal in order, the input left empty. Where the
 * terminal says its caret stands, the input stands too, so an input
 * method's candidates show at the cursor. While its view says it selects,
 * the copy chord and a copy copy the selection.
 */
export function startTerminalSurface(terminals: TerminalWindow): TerminalSurface {
  const holes = new Map<ViewId, Hole>();
  let claimed: Claimed | null = null;
  let nextView: ViewId = 1;
  let epoch = 0;
  let sent: string | null = null;
  let requested = false;

  function request(): void {
    if (claimed === null || requested) return;
    requested = true;
    requestAnimationFrame(frame);
  }

  function frame(): void {
    requested = false;
    if (claimed === null) return;
    const measured: MeasuredHole[] = Array.from(holes, ([view, { element, session }]) => {
      const box = element.getBoundingClientRect();
      const rect = { x: box.x, y: box.y, width: box.width, height: box.height };
      return { view, session, rect, visibility: getComputedStyle(element).visibility };
    });
    const layout = layoutOf(measured, terminals.facts());
    if (layout.key === sent) return;
    sent = layout.key;
    epoch += 1;
    claimed.marker.style.transform = markerTransform(epoch, claimed.format);
    layoutTerminals({ epoch, shown: layout.shown, ghost: null, blur: 0 }, layout.terminals).catch((thrown: unknown) => log.warn("web:terminal", `layout: ${errorMessage(thrown)}`));
  }

  function showThrough(facts: SurfaceFacts): void {
    const root = rootSurface(facts);
    if (root === null) document.documentElement.removeAttribute(ROOT_SURFACE);
    else document.documentElement.setAttribute(ROOT_SURFACE, root);
  }

  /** The hole's input to where `view`'s caret stands, in its cells. */
  function placeInput(view: ViewId, col: number, row: number): void {
    const input = holes.get(view)?.input;
    const cell = terminals.facts().cell;
    if (!input || cell === null) return;
    const box = cellBox(col, row, cell.metrics, cell.scale);
    input.style.left = `${box.left}px`;
    input.style.top = `${box.top}px`;
    input.style.width = `${box.width}px`;
    input.style.height = `${box.height}px`;
  }

  function hear(fact: TerminalFact): void {
    showThrough(terminals.facts());
    if (resizesHoles(fact)) request();
    if (fact.kind === "caret") placeInput(fact.view, fact.col, fact.row);
    if (fact.kind === "selected") {
      const hole = holes.get(fact.view);
      if (hole) hole.selects = fact.has;
    }
  }

  const resized = new ResizeObserver(request);
  new MutationObserver((records) => {
    if (records.some((record) => record.target !== claimed?.marker)) request();
  }).observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  window.addEventListener("resize", request);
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

  return {
    hole(element, session) {
      const view = nextView++;
      const input = element.querySelector("textarea");
      const hole: Hole = { element, session, input, selects: false };
      holes.set(view, hole);
      resized.observe(element);
      const letInputGo = input ? takeInput(input, view, session, () => hole.selects) : () => {};
      request();
      return () => {
        if (!holes.delete(view)) return;
        letInputGo();
        resized.unobserve(element);
        request();
      };
    },
  };
}

/** Send `input` to `session`'s terminal: in the order sent, nothing awaited. */
function send(session: SessionId, input: Input): void {
  inputTerminal(session, input).catch((thrown: unknown) => log.warn("web:terminal", `input: ${errorMessage(thrown)}`));
}

/** Put `view`'s selection on the clipboard, nothing awaited. */
function copy(session: SessionId, view: ViewId): void {
  copyTerminal(session, view).catch((thrown: unknown) => log.warn("web:terminal", `copy: ${errorMessage(thrown)}`));
}

/**
 * Hand a hole's text input `textarea` to `session`'s terminal, as `view`'s:
 * until the answer is called. Its keys go as the classifier says, told
 * whether the view `selects`: a copy chord copies the view's selection, and
 * select all selects in it — as a copy from the Edit menu copies the
 * selection when there is one. A
 * composition is sent as it changes, and once it ends — read after the
 * browser has put its text in, as a composition's own end does not say it
 * reliably — it is sent as none, then its text. Text that arrives outside a
 * composition (dictation, the emoji picker) is sent as it comes. The input
 * is emptied of whatever it is sent, so it only ever holds what is not sent
 * yet. A paste reads the pasteboard in the terminal, and the input's focus
 * is the view's — let go with the input.
 */
function takeInput(textarea: HTMLTextAreaElement, view: ViewId, session: SessionId, selects: () => boolean): () => void {
  const classifier = createKeyClassifier();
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
        if (verdict.cancel) cancel(event);
        send(session, { kind: "key", view, press: verdict.press });
        return;
      case "copy":
        cancel(event);
        copy(session, view);
        return;
      case "selectAll":
        cancel(event);
        selectTerminal(session, view, "all").catch((thrown: unknown) => log.warn("web:terminal", `select: ${errorMessage(thrown)}`));
        return;
    }
  }

  function flush(): void {
    const text = textarea.value;
    textarea.value = "";
    if (text !== "") send(session, { kind: "text", text, submit: false, by: "person" });
  }

  function endComposition(): void {
    if (ending !== null) clearTimeout(ending);
    ending = null;
    composing = false;
    send(session, { kind: "compose", view, text: "" });
    flush();
  }

  const removers: (() => void)[] = [];
  function on<K extends keyof HTMLElementEventMap>(type: K, listener: (event: HTMLElementEventMap[K]) => void): void {
    textarea.addEventListener(type, listener);
    removers.push(() => textarea.removeEventListener(type, listener));
  }
  on("keydown", (event) => carry(classifier.keydown(fieldsOf(event), selects()), event));
  on("keypress", (event) => carry(classifier.keypress(fieldsOf(event)), event));
  on("compositionstart", (event) => {
    // A composition begun before the last one's text was read ends that
    // one first.
    if (ending !== null) endComposition();
    composing = true;
    send(session, { kind: "compose", view, text: event.data });
  });
  on("compositionupdate", (event) => send(session, { kind: "compose", view, text: event.data }));
  on("compositionend", () => (ending = setTimeout(endComposition, 0)));
  on("input", () => {
    if (!composing) flush();
  });
  on("paste", (event) => {
    event.preventDefault();
    send(session, { kind: "pasteboard" });
  });
  on("copy", (event) => {
    if (!selects()) return;
    event.preventDefault();
    copy(session, view);
  });
  on("focus", () => focus(true));
  on("blur", () => focus(false));
  return () => {
    if (ending !== null) clearTimeout(ending);
    for (const remove of removers) remove();
    // A hole taken out while it holds the keyboard says no blur of its own.
    if (focused) focus(false);
  };
}

/** The fields of a keyboard event the classifier reads. */
function fieldsOf(event: KeyboardEvent): KeyEventFields {
  const { code, key, keyCode, charCode, shiftKey, altKey, ctrlKey, metaKey, isComposing } = event;
  return { code, key, keyCode, charCode, shiftKey, altKey, ctrlKey, metaKey, isComposing };
}
