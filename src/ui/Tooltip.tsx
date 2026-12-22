import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import { isModifierAlone } from "@keepdeck/ui-kit/modifierKeys";
import { useAnchoredTooltipPosition } from "./tooltip/useAnchoredTooltipPosition";
import { useScrollExit } from "./tooltip/useScrollExit";

/** The one open tip's closer — a hover layer is a spotlight, and two at
 * once (a focused anchor plus a hovered one) read as a glitch: opening
 * any tip closes whichever other one is up. */
let closeOpenTip: (() => void) | null = null;

/** How long a held tip stays once the pointer has left it. */
const LEAVE_MS = 200;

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
   * a reader: what it holds says what it is. */
  hold?: boolean;
  /** Class of the card itself. */
  tipClassName?: string;
  /** The panel the card stands to the left of, where there is room. */
  beside?: RefObject<HTMLElement | null>;
  children: ReactNode;
}) {
  const id = useId();
  const anchorRef = useRef<HTMLSpanElement | null>(null);
  const enterTimer = useRef<number | null>(null);
  const [open, setOpen] = useState(false);
  /** The cursor is on the anchor: a tip it asked for is pending or up. */
  const [hovered, setHovered] = useState(false);

  const layerRef = useRef<HTMLDivElement | null>(null);
  const leaveTimer = useRef<number | null>(null);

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
    setOpen(false);
    if (closeOpenTip === hideTip) closeOpenTip = null;
  }, []);
  const show = useCallback(() => {
    closeOpenTip?.();
    closeOpenTip = hide;
    setOpen(true);
  }, [hide]);
  useEffect(
    () => () => {
      cancelEnter();
      cancelLeave();
      if (closeOpenTip === hide) closeOpenTip = null;
    },
    [hide],
  );

  const getAnchorRect = useCallback(
    () => anchorRef.current?.getBoundingClientRect() ?? null,
    [],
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
    if (anchorRef.current !== anchorRef.current?.ownerDocument.activeElement) hide();
  }, [hide]);
  const inLayer = (target: EventTarget | null) => target instanceof Node && layerRef.current?.contains(target) === true;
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
      }
      dismiss();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [asked, open, dismiss]);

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
      onMouseEnter={() => {
        cancelLeave();
        setHovered(true);
        if (hold && open) return;
        if (delayMs > 0) {
          enterTimer.current = window.setTimeout(show, delayMs);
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
      onPointerDownCapture={(event) => {
        if (!inLayer(event.target)) dismiss();
      }}
    >
      {children}
      {open && tip !== null && (
        <TipLayer id={id} layerRef={layerRef} getAnchorRect={getAnchorRect} beside={beside} className={tipClassName} role={hold ? undefined : "tooltip"} onClick={hold ? dismiss : undefined} tip={tip} />
      )}
    </span>
  );
}

/** The portaled layer — its own component so the anchored-position hook
 * (and its window listeners) exists exactly as long as the card does. */
function TipLayer({
  id,
  layerRef,
  getAnchorRect,
  beside,
  className,
  role,
  onClick,
  tip,
}: {
  id: string;
  layerRef: RefObject<HTMLDivElement | null>;
  getAnchorRect(): DOMRect | null;
  beside: RefObject<HTMLElement | null> | undefined;
  className: string | undefined;
  role: "tooltip" | undefined;
  onClick: (() => void) | undefined;
  tip: ReactNode;
}) {
  const getBesideRect = useCallback(() => beside?.current?.getBoundingClientRect() ?? null, [beside]);
  const { tooltipRef, position } = useAnchoredTooltipPosition({
    ownerDocument: document,
    getAnchorRect,
    getBesideRect,
    align: "center",
  });
  return createPortal(
    <div
      ref={(layer) => {
        tooltipRef.current = layer;
        layerRef.current = layer;
      }}
      id={id}
      className={`kd-tip${className ? ` ${className}` : ""}`}
      role={role}
      onClick={onClick}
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
