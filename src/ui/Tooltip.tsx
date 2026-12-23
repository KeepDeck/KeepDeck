import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type MouseEvent as ReactMouseEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import { BY_KEY } from "@keepdeck/ui-kit/focusShown";
import { listStep } from "@keepdeck/ui-kit/listCursor";
import { isModifierAlone } from "@keepdeck/ui-kit/modifierKeys";
import { useAwayClose } from "@keepdeck/ui-kit/useAwayClose";
import { useAnchoredTooltipPosition } from "./tooltip/useAnchoredTooltipPosition";
import { useScrollExit } from "./tooltip/useScrollExit";
import { hasGone } from "./tooltipPlacement";

/** The one open tip's closer — a hover layer is a spotlight, and two at
 * once (a focused anchor plus a hovered one) read as a glitch: opening
 * any tip closes whichever other one is up. */
let closeOpenTip: (() => void) | null = null;

/** How long a held tip stays once the pointer has left it. */
const LEAVE_MS = 200;

/** What a card is up by: the pointer, which leaves the keyboard where it is,
 * or a key, which puts it in the card. */
type OpenedBy = "pointer" | "key";

/** What the button that opens a held card is given, whole. */
export interface CardOpener {
  ref: RefObject<HTMLButtonElement | null>;
  "aria-expanded": boolean;
  onClick(event: ReactMouseEvent): void;
}

/** The generic hover tip for plain-HTML surfaces (the weeks bar, the
 * achievement cards), styled like the chart's own tooltip so hover
 * answers look the same everywhere. Placement and browser sync are NOT
 * decided here — [`calculateTooltipPosition`] via
 * [`useAnchoredTooltipPosition`] is the one home shared with the
 * minimized-agent details and the burn inspector. The card portals to
 * the body (a scrolling ancestor would clip it). */
export function Tooltip({
  tip,
  className,
  style,
  delayMs = 0,
  focusable = false,
  hold = false,
  tipClassName,
  beside,
  by,
  scrolls = false,
  giveBack,
  children,
}: {
  /** What the card holds; null while there is nothing to say, and no card. */
  tip: ReactNode;
  /** Class/style for the ANCHOR — a caller may size the hover target
   * (the weeks bar is a %-width anchor) or BE a styled card that owns
   * its tip (the achievement cards). */
  className?: string;
  style?: CSSProperties;
  /** Hover intent: how long the cursor must rest before the card shows.
   * A grid swept by the mouse (achievements) wants a pause; a lone bar
   * answers instantly. Focus, when enabled, always opens immediately. */
  delayMs?: number;
  /** Opt-in keyboard access: the anchor joins the tab order and the tip
   * becomes its description. Deliberately NOT the default — a grid of
   * fifty cards would flood the tab order with generic stops; a handful
   * of bars will not. */
  focusable?: boolean;
  /** A card of more than words: the pointer may go to it, and one that takes
   * the pointer (by `tipClassName`) may be pressed. It goes [`LEAVE_MS`]
   * after the pointer left both it and the anchor, whatever the pointer does
   * meanwhile, and at any key: Escape is then its own. It is no `tooltip` to
   * a reader: what it holds says what it is. A press in it is its own, never
   * its anchor's surroundings', and leaves the keyboard where it is. */
  hold?: boolean;
  /** Class of the card itself. */
  tipClassName?: string;
  /** The panel the card stands to the left of, where there is room. */
  beside?: RefObject<HTMLElement | null>;
  /** What the card stands by, for an anchor with no box of its own
   * (`display: contents`). */
  by?: RefObject<HTMLElement | null>;
  /** The card scrolls what does not fit, and so never covers its anchor. */
  scrolls?: boolean;
  /** Takes the keyboard when the anchor leaves the page with it, in itself or
   * in its card: with no word it is nowhere. */
  giveBack?(): void;
  /** The anchor's content; of a held card, a function may give one button of
   * it the card's [`CardOpener`]: a press of it opens the card, or leaves it
   * up. By a key the keyboard goes into the card, walks its buttons by the
   * arrows and Tab, and is back on the opener once the card goes. */
  children: ReactNode | ((opener: CardOpener) => ReactNode);
}) {
  const id = useId();
  const anchorRef = useRef<HTMLSpanElement | null>(null);
  const enterTimer = useRef<number | null>(null);
  const openerRef = useRef<HTMLButtonElement | null>(null);
  const [opened, setOpened] = useState<OpenedBy | null>(null);
  const open = opened !== null;
  /** The cursor is on the anchor: a tip it asked for is pending or up. */
  const [hovered, setHovered] = useState(false);

  const layerRef = useRef<HTMLDivElement | null>(null);
  const leaveTimer = useRef<number | null>(null);

  const inLayer = (target: EventTarget | null) => target instanceof Node && layerRef.current?.contains(target) === true;

  const cancelEnter = () => {
    if (enterTimer.current !== null) {
      clearTimeout(enterTimer.current);
      enterTimer.current = null;
    }
  };
  const cancelLeave = () => {
    if (leaveTimer.current !== null) {
      clearTimeout(leaveTimer.current);
      leaveTimer.current = null;
    }
  };
  const hide = useCallback(function hideTip() {
    // The keyboard does not go with the card it was in.
    if (inLayer(document.activeElement)) openerRef.current?.focus(BY_KEY);
    setOpened(null);
    if (closeOpenTip === hideTip) closeOpenTip = null;
  }, []);
  const show = useCallback(
    (how: OpenedBy = "pointer") => {
      if (closeOpenTip !== hide) closeOpenTip?.();
      closeOpenTip = hide;
      setOpened(how);
    },
    [hide],
  );
  useEffect(
    () => () => {
      cancelEnter();
      cancelLeave();
      if (closeOpenTip === hide) closeOpenTip = null;
    },
    [hide],
  );

  // Nothing more to say: it does not come up by itself once there is again.
  // The opener may have gone with it, so the keyboard goes to the anchor's
  // first button.
  const silent = tip === null;
  useEffect(() => {
    if (!silent || opened === null) return;
    if (opened === "key") anchorRef.current?.querySelector("button")?.focus(BY_KEY);
    hide();
  }, [silent, opened, hide]);

  const getAnchorRect = useCallback(
    () => (by ?? anchorRef).current?.getBoundingClientRect() ?? null,
    [by],
  );

  // The cursor has left the anchor — by moving off it, or by the page
  // scrolling it out from under the cursor (useScrollExit): a tip asked for
  // by the pointer goes, and one held by focus stays. A focus-opened tip
  // survives the cursor leaving: brushing past the anchor on the way
  // somewhere else must not close what the keyboard opened. Narrowly that,
  // and not "focus owns the tip" — a press on the same anchor still closes
  // it, because a press is a thing the user meant to do and a passing
  // cursor is not.
  const cursorLeft = useCallback(() => {
    cancelEnter();
    cancelLeave();
    setHovered(false);
    const active = anchorRef.current?.ownerDocument.activeElement ?? null;
    if (anchorRef.current !== active && !inLayer(active)) hide();
  }, [hide]);
  // The card's own scroll takes nothing out from under the cursor.
  const scrolled = useCallback(
    (event: Event) => {
      if (!inLayer(event.target)) cursorLeft();
    },
    [cursorLeft],
  );

  useScrollExit(hovered, anchorRef, scrolled);

  /** The question the tip was answering is over. */
  const dismiss = useCallback(() => {
    cancelEnter();
    cancelLeave();
    setHovered(false);
    hide();
  }, [hide]);

  // It does not stay where its anchor no longer is. Whatever moves or hides
  // one renders it, and a still pointer is told of nothing.
  const stoodAt = useRef<DOMRect | null>(null);
  useLayoutEffect(() => {
    const now = open ? getAnchorRect() : null;
    stoodAt.current = now && (stoodAt.current ?? now);
    if (now && stoodAt.current && hasGone(stoodAt.current, now)) dismiss();
  });

  const givesBack = useRef(giveBack);
  givesBack.current = giveBack;
  // Before the page loses them: what holds the keyboard is still told.
  useLayoutEffect(() => {
    const holds = (part: RefObject<HTMLElement | null>) => part.current?.contains(document.activeElement) === true;
    return () => {
      if (holds(anchorRef) || holds(layerRef)) givesBack.current?.();
    };
  }, []);

  // A key's card goes when the person goes elsewhere: the pointer never came.
  useAwayClose(opened === "key", hide, anchorRef, layerRef);

  // Captured: ahead of the dialog under the card, whose Escape this is not.
  // One still pending goes at a key too, but takes no key from anyone.
  const asked = hold && (open || hovered);
  useEffect(() => {
    if (!asked) return;
    const onKeyDown = (event: KeyboardEvent) => {
      // ⌘⇧4 takes a picture of it.
      if (isModifierAlone(event)) return;
      if (open && event.key === "Escape") {
        // Handled, as useEscape says it: it goes on to no pane.
        event.preventDefault();
        event.stopPropagation();
      } else if (opened === "key") {
        // Its own keys walk it, and Enter or Space presses; the rest go on.
        const buttons = [...(layerRef.current?.querySelectorAll("button") ?? [])];
        const key = event.key === "Tab" ? (event.shiftKey ? "ArrowUp" : "ArrowDown") : event.key;
        const to = listStep(key, buttons.findIndex((button) => button === document.activeElement), buttons.length);
        if (to === null) return;
        event.preventDefault();
        event.stopPropagation();
        buttons[to].focus(BY_KEY);
        return;
      }
      dismiss();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [asked, open, opened, dismiss]);

  return (
    <span
      ref={anchorRef}
      className={`kd-tip__anchor${className ? ` ${className}` : ""}`}
      style={style}
      {...(focusable
        ? {
            tabIndex: 0,
            "aria-describedby": open ? id : undefined,
            onFocus: () => {
              cancelEnter();
              show();
            },
            onBlur: hide,
          }
        : {})}
      // React tells of the pointer by its own tree: the card, a child of the
      // anchor there, is the anchor to these two.
      // With a button held it is on its way with something: a card would
      // cover the place aimed at.
      onMouseEnter={(event) => {
        cancelLeave();
        const kept = hold && open;
        if (event.buttons !== 0 && !kept) return;
        setHovered(true);
        if (kept) return;
        if (delayMs > 0) {
          enterTimer.current = window.setTimeout(() => show(), delayMs);
        } else {
          show();
        }
      }}
      onMouseLeave={() => {
        if (!hold) return cursorLeft();
        cancelEnter();
        cancelLeave();
        leaveTimer.current = window.setTimeout(cursorLeft, LEAVE_MS);
      }}
      // A press ends the question the tip was answering. It stays on the
      // anchor after a click — the pointer has not moved — and whatever the
      // press opened arrives UNDER it: a menu button's own menu came up
      // behind its explanation. Nothing the tip could say is worth covering
      // the thing the user just asked for.
      //
      // On pointerdown rather than click, so the tip is gone before the menu
      // paints, and in the capture phase so a child that stops the event
      // (a button minding its own press) cannot leave the card standing.
      //
      // In the card itself the press is only begun: its click closes it.
      //
      // Nor does a press of the card's opener close what it is there to open.
      onPointerDownCapture={(event) => {
        const opens = event.button === 0 && !event.ctrlKey && event.target instanceof Node && openerRef.current?.contains(event.target) === true;
        if (!opens && !inLayer(event.target)) dismiss();
      }}
    >
      {typeof children === "function"
        ? children({
            ref: openerRef,
            "aria-expanded": open && !silent,
            onClick: (event) => {
              cancelEnter();
              cancelLeave();
              // A key's press counts no clicks.
              const how = event.detail === 0 ? "key" : "pointer";
              setHovered(how === "pointer");
              show(how);
            },
          })
        : children}
      {opened !== null && tip !== null && (
        <TipLayer
          id={id}
          layerRef={layerRef}
          getAnchorRect={getAnchorRect}
          beside={beside}
          scrolls={scrolls}
          className={tipClassName}
          onDone={hold ? dismiss : null}
          takesKeyboard={opened === "key"}
          tip={tip}
        />
      )}
    </span>
  );
}

const ownPress = (event: ReactMouseEvent) => event.stopPropagation();

/** The portaled layer — its own component so the anchored-position hook
 * (and its window listeners) exists exactly as long as the card does. */
function TipLayer({
  id,
  layerRef,
  getAnchorRect,
  beside,
  scrolls,
  className,
  onDone,
  takesKeyboard,
  tip,
}: {
  id: string;
  layerRef: RefObject<HTMLDivElement | null>;
  getAnchorRect(): DOMRect | null;
  beside: RefObject<HTMLElement | null> | undefined;
  scrolls: boolean;
  className: string | undefined;
  /** A held card's: a press in it is over. Null for a tip of words. */
  onDone: (() => void) | null;
  takesKeyboard: boolean;
  tip: ReactNode;
}) {
  const getBesideRect = useCallback(() => beside?.current?.getBoundingClientRect() ?? null, [beside]);
  const { tooltipRef, position } = useAnchoredTooltipPosition({
    ownerDocument: document,
    getAnchorRect,
    getBesideRect,
    align: "center",
    scrolls,
  });
  // Once it is placed: one still hidden takes no focus.
  const placed = position !== null;
  useEffect(() => {
    if (placed && takesKeyboard) layerRef.current?.querySelector("button")?.focus({ ...BY_KEY, preventScroll: true });
  }, [placed, takesKeyboard, layerRef]);
  return createPortal(
    <div
      ref={(layer) => {
        tooltipRef.current = layer;
        layerRef.current = layer;
      }}
      id={id}
      className={`kd-tip${className ? ` ${className}` : ""}`}
      role={onDone ? undefined : "tooltip"}
      // React carries a press on to what the anchor stands in — a header a
      // press on which drags its tile: it ends here.
      {...(onDone && {
        onPointerDown: ownPress,
        onMouseDown: (event: ReactMouseEvent) => {
          ownPress(event);
          event.preventDefault();
        },
        onContextMenu: ownPress,
        onClick: (event: ReactMouseEvent) => {
          ownPress(event);
          onDone();
        },
      })}
      style={
        position
          ? {
              top: position.top,
              left: position.left,
              maxHeight: position.maxHeight,
            }
          : { top: 0, left: 0, visibility: "hidden" }
      }
    >
      {tip}
    </div>,
    document.body,
  );
}
