import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ComponentPropsWithoutRef,
  type ElementType,
  type HTMLAttributes,
  type Ref,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import { isEventNode } from "./useAwayClose";

export const FLOATING_LISTBOX_GAP = 4;
export const FLOATING_LISTBOX_VIEWPORT_MARGIN = 8;
export const FLOATING_LISTBOX_MAX_HEIGHT = 240;
/** The widest a list sized by its content grows: past it a long option
 * wraps (a Dropdown's options always do) instead of drawing a slab across the
 * window. An anchor wider than this still sets the width. */
export const FLOATING_LISTBOX_CONTENT_MAX = 360;

export interface FloatingListboxAnchorRect {
  top: number;
  right: number;
  bottom: number;
  left: number;
  width: number;
}

export interface FloatingListboxPlacementInput {
  anchorRect: FloatingListboxAnchorRect;
  /** The list's full, un-clipped content height. */
  listHeight: number;
  /** The width the content wants, when the caller is not matching the anchor.
   *  Zero (the default) keeps the anchor's width, which is what a field-shaped
   *  anchor needs; a small anchor — a `+` button opening a menu — would
   *  otherwise clip every label to its own few pixels. */
  contentWidth?: number;
  viewportWidth: number;
  viewportHeight: number;
  gap?: number;
  viewportMargin?: number;
  maxHeight?: number;
  /** Which edge of the anchor it keeps to where it is wider: the leading one
   *  (the default), or the trailing one for an anchor at the end of its row,
   *  past which it would leave the surface it belongs to. */
  align?: "start" | "end";
}

export interface FloatingListboxPlacement {
  side: "above" | "below";
  top: number;
  left: number;
  width: number;
  maxHeight: number;
}

/**
 * How wide the list ends up: never narrower than its anchor, never wider than
 * the viewport leaves room for.
 *
 * Said once because width decides wrapping, wrapping decides height, and the
 * height is measured before the placement is asked for. Computing it twice —
 * once un-clamped to measure against, once clamped to place with — measures
 * the list at a width it will not be drawn at, and the first change to the
 * clamp turns that from harmless into a menu that jumps on its second frame.
 */
export function floatingListboxWidth({
  anchorWidth,
  contentWidth = 0,
  viewportWidth,
  viewportMargin = FLOATING_LISTBOX_VIEWPORT_MARGIN,
}: {
  anchorWidth: number;
  contentWidth?: number;
  viewportWidth: number;
  viewportMargin?: number;
}): number {
  return Math.min(
    Math.max(0, anchorWidth, Math.min(contentWidth, FLOATING_LISTBOX_CONTENT_MAX)),
    Math.max(0, viewportWidth - viewportMargin * 2),
  );
}

/**
 * Place a listbox against its anchor in viewport coordinates. The menu keeps
 * the anchor's width and prefers the space below it. If its content would not
 * fit there and the upper side has more room, it flips above; whichever side
 * wins is clipped to the viewport and to its cap — the shared 240px one unless
 * the caller names another.
 */
export function calculateFloatingListboxPlacement({
  anchorRect,
  listHeight,
  contentWidth = 0,
  viewportWidth,
  viewportHeight,
  gap = FLOATING_LISTBOX_GAP,
  viewportMargin = FLOATING_LISTBOX_VIEWPORT_MARGIN,
  maxHeight = FLOATING_LISTBOX_MAX_HEIGHT,
  align = "start",
}: FloatingListboxPlacementInput): FloatingListboxPlacement {
  const width = floatingListboxWidth({
    anchorWidth: anchorRect.width,
    contentWidth,
    viewportWidth,
    viewportMargin,
  });
  const availableBelow = Math.max(
    0,
    viewportHeight - viewportMargin - anchorRect.bottom - gap,
  );
  const availableAbove = Math.max(
    0,
    anchorRect.top - viewportMargin - gap,
  );
  const desiredHeight = Math.min(Math.max(0, listHeight), maxHeight);
  const side =
    availableBelow < desiredHeight && availableAbove > availableBelow
      ? "above"
      : "below";
  const availableHeight =
    side === "above" ? availableAbove : availableBelow;
  const resolvedMaxHeight = Math.max(
    0,
    Math.min(maxHeight, availableHeight),
  );
  const renderedHeight = Math.min(desiredHeight, resolvedMaxHeight);

  // Preserve the anchor width. When it fits in the viewport, shift it just
  // enough to respect both horizontal margins; an unusually wide anchor keeps
  // its width and starts at the leading margin.
  const furthestLeft = viewportWidth - viewportMargin - width;
  const left = Math.max(
    viewportMargin,
    Math.min(align === "end" ? anchorRect.right - width : anchorRect.left, furthestLeft),
  );

  return {
    side,
    top:
      side === "above"
        ? anchorRect.top - gap - renderedHeight
        : anchorRect.bottom + gap,
    left,
    width,
    maxHeight: resolvedMaxHeight,
  };
}

/** What every floating layer is told, whatever it holds. */
interface FloatingLayerProps {
  /** Element whose viewport rectangle the portaled layer follows. */
  anchorRef: RefObject<HTMLElement | null>;
  /** Where the list's width comes from. `anchor` (the default) matches the
   *  control, which is right when the anchor is a field the list stands in
   *  for. `content` sizes to the widest item instead — the only honest answer
   *  when the anchor is a small button that opens a list of longer labels. */
  widthFrom?: "anchor" | "content";
  /** Called when the anchor has scrolled out of the box that shows it (a
   *  scrolling container it sits in): the list closes rather than hang
   *  over whatever now stands where the anchor was — a card's head, the
   *  field under a list. */
  onAnchorHidden?: () => void;
  /** Called once the list is placed and drawn: it spends its first frame
   *  hidden while it is measured, and a hidden element takes no focus — so
   *  a list that wants the keyboard takes it here, not as it mounts. Called
   *  again when the item holding the focus is taken away while the list is
   *  open: the focus would be the page's, and an Escape with it. */
  onShown?: () => void;
  /** The tallest the list is drawn before it scrolls, the viewport aside.
   *  The shared 240px cap by default: a list of states is scrolled through
   *  for the one wanted. A list read whole — a menu of acts, each with the
   *  reason it is refused — names `Infinity`, and only the viewport bounds
   *  it. */
  maxHeight?: number;
}

export interface FloatingListboxProps
  extends Omit<ComponentPropsWithoutRef<"ul">, "role">, FloatingLayerProps {
  /** Optional access to the actual portaled `<ul>`. */
  listRef?: Ref<HTMLUListElement>;
  /** What the list IS, which this component has no opinion about: following
   *  an anchor, escaping a clipping ancestor and flipping when the viewport
   *  runs out are the same work for a list of states and a list of actions.
   *  Narrow on purpose — the two roles that need this placement, not any
   *  string. Defaults to the listbox every earlier caller relies on. */
  role?: "listbox" | "menu";
}

export interface FloatingPanelProps
  extends Omit<ComponentPropsWithoutRef<"div">, "role">, Omit<FloatingLayerProps, "widthFrom" | "maxHeight"> {
  /** Optional access to the actual portaled `<div>`. */
  panelRef?: Ref<HTMLDivElement>;
  align?: FloatingListboxPlacementInput["align"];
}

/** Whether the anchor's box lies wholly outside one of the boxes that
 *  clip it — the rule `onAnchorHidden` asks. */
export function anchorOutOfView(anchor: FloatingListboxAnchorRect & { bottom: number }, clips: readonly { top: number; bottom: number; left: number; right: number }[]): boolean {
  return clips.some((box) => anchor.bottom <= box.top || anchor.top >= box.bottom || anchor.right <= box.left || anchor.left >= box.right);
}

/** The boxes of the scrolling containers `element` sits in, nearest first. */
function clippingBoxes(element: HTMLElement, view: Window): DOMRect[] {
  const boxes: DOMRect[] = [];
  for (let parent = element.parentElement; parent && parent !== element.ownerDocument.body; parent = parent.parentElement) {
    const style = view.getComputedStyle(parent);
    if (/(auto|scroll|hidden|clip)/.test(`${style.overflowY} ${style.overflowX}`)) boxes.push(parent.getBoundingClientRect());
  }
  return boxes;
}

function samePlacement(
  left: FloatingListboxPlacement | null,
  right: FloatingListboxPlacement,
) {
  return (
    left?.side === right.side &&
    left.top === right.top &&
    left.left === right.left &&
    left.width === right.width &&
    left.maxHeight === right.maxHeight
  );
}

/** A list that floats: a listbox, or a menu of acts. */
export function FloatingListbox({ listRef, role = "listbox", ...rest }: FloatingListboxProps) {
  return <Floating<HTMLUListElement> {...rest} element="ul" elementRef={listRef} role={role} />;
}

/** A small dialog that floats beside its control and holds more than a list:
 * as wide as what is in it, and bounded by the viewport alone, for it is
 * read whole. */
export function FloatingPanel({ panelRef, ...rest }: FloatingPanelProps) {
  return <Floating<HTMLDivElement> {...rest} element="div" elementRef={panelRef} role="dialog" widthFrom="content" maxHeight={Infinity} />;
}

/**
 * A non-modal top-level layer. Portaling to the document body (or the
 * nearest existing overlay) keeps the menu out of its anchor's scroll/overflow
 * tree; fixed coordinates follow the anchor without intercepting interaction
 * elsewhere in the app.
 */
function Floating<Box extends HTMLElement>({
  element,
  elementRef,
  anchorRef,
  className,
  children,
  style,
  widthFrom = "anchor",
  align,
  onAnchorHidden,
  onShown,
  maxHeight = FLOATING_LISTBOX_MAX_HEIGHT,
  ...listProps
}: HTMLAttributes<Box> &
  FloatingLayerProps & {
    element: "ul" | "div";
    elementRef: Ref<Box> | undefined;
    align?: FloatingListboxPlacementInput["align"];
  }) {
  const Element = element as ElementType;
  // A portal can put the anchor in a different window from the React root.
  const doc = anchorRef.current?.ownerDocument ?? document;
  const view = doc.defaultView ?? window;
  const hiddenRef = useRef(onAnchorHidden);
  hiddenRef.current = onAnchorHidden;
  const shownRef = useRef(onShown);
  shownRef.current = onShown;
  const ownListRef = useRef<Box | null>(null);
  const externalRefCleanup = useRef<(() => void) | null>(null);
  const [placement, setPlacement] =
    useState<FloatingListboxPlacement | null>(null);

  const clearListRef = useCallback(() => {
    if (!ownListRef.current) return;
    ownListRef.current = null;

    const cleanup = externalRefCleanup.current;
    externalRefCleanup.current = null;
    if (cleanup) cleanup();
    else if (typeof elementRef === "function") elementRef(null);
    else if (elementRef) elementRef.current = null;
  }, [elementRef]);

  const attachListRef = useCallback(
    (node: Box | null) => {
      if (!node) {
        clearListRef();
        return;
      }
      ownListRef.current = node;
      if (typeof elementRef === "function") {
        const cleanup = elementRef(node);
        externalRefCleanup.current =
          typeof cleanup === "function" ? cleanup : null;
      } else if (elementRef) elementRef.current = node;
      // React 19 calls this instead of invoking the callback with null. Mirror
      // that contract for the composed external ref as well.
      return clearListRef;
    },
    [clearListRef, elementRef],
  );

  const recompute = useCallback(() => {
    const anchor = anchorRef.current;
    const list = ownListRef.current;
    if (!anchor || !list) return;

    const anchorRect = anchor.getBoundingClientRect();
    if (hiddenRef.current && anchorOutOfView(anchorRect, clippingBoxes(anchor, view))) {
      hiddenRef.current();
      return;
    }
    // What the content wants, measured before anything is imposed on it —
    // and only when the caller asked, so a field-anchored list never pays a
    // second layout for an answer it will not use.
    let contentWidth = 0;
    if (widthFrom === "content") {
      list.style.width = "max-content";
      contentWidth = list.getBoundingClientRect().width;
    }
    const viewportWidth =
      doc.documentElement.clientWidth || view.innerWidth;
    // Width affects wrapping and therefore scrollHeight, so the list is
    // measured at the width it will actually be drawn at — the SAME rule the
    // placement will apply, not an un-clamped stand-in for it.
    list.style.width = `${floatingListboxWidth({
      anchorWidth: anchorRect.width,
      contentWidth,
      viewportWidth,
    })}px`;
    const listRect = list.getBoundingClientRect();
    const next = calculateFloatingListboxPlacement({
      anchorRect,
      listHeight: Math.max(list.scrollHeight, listRect.height),
      contentWidth,
      viewportWidth,
      viewportHeight:
        doc.documentElement.clientHeight || view.innerHeight,
      maxHeight,
      align,
    });
    setPlacement((current) => (samePlacement(current, next) ? current : next));
  }, [anchorRef, widthFrom, maxHeight, align, doc, view]);

  useLayoutEffect(() => {
    const anchor = anchorRef.current;
    const list = ownListRef.current;
    if (!anchor || !list) return;

    recompute();
    // Scroll does not bubble, so capture is what lets one listener follow an
    // anchor inside any nested scrolling container.
    view.addEventListener("scroll", recompute, true);
    view.addEventListener("resize", recompute);

    const observer = view.ResizeObserver
      ? new view.ResizeObserver(recompute)
      : null;
    observer?.observe(anchor);
    observer?.observe(list);

    return () => {
      view.removeEventListener("scroll", recompute, true);
      view.removeEventListener("resize", recompute);
      observer?.disconnect();
    };
  }, [anchorRef, recompute, view]);

  const placed = placement !== null;
  useEffect(() => {
    if (placed) shownRef.current?.();
  }, [placed]);

  // The item in the list that last had the focus. Asked after every render,
  // as any may have dropped it; a focus that went elsewhere is left there.
  const heldRef = useRef<Node | null>(null);
  useEffect(() => {
    const list = ownListRef.current;
    if (!list) return;
    const hold = (event: FocusEvent) => {
      heldRef.current = isEventNode(event.target) ? event.target : null;
    };
    list.addEventListener("focusin", hold);
    return () => list.removeEventListener("focusin", hold);
  }, [view]);
  useEffect(() => {
    if (!heldRef.current || heldRef.current.isConnected) return;
    heldRef.current = null;
    if (doc.activeElement === null || doc.activeElement === doc.body) shownRef.current?.();
  });

  // A menu opened inside an existing modal/peek belongs to that overlay's
  // stacking context. Base menus stay below those overlays, so a dialog that
  // opens asynchronously can never leave an older dropdown floating above it.
  const overlayRoot = anchorRef.current?.closest<HTMLElement>(
    ".modal-overlay, .peek",
  );
  const portalRoot = overlayRoot ?? doc.body;

  return createPortal(
    <div
      className="dropdown__layer"
      style={{
        position: "fixed",
        inset: 0,
        zIndex: overlayRoot ? 1 : 90,
        pointerEvents: "none",
      }}
    >
      <Element
        {...listProps}
        ref={attachListRef}
        className={`dropdown__menu dropdown__menu--floating${className ? ` ${className}` : ""}`}
        // Which side won, and whether a side has been chosen at all. The list
        // spends its first frame hidden while it is measured, so an entrance
        // keyed to mounting would play against an invisible element; keyed to
        // this it starts when there is something to see, and can lean from
        // the direction the list actually opened.
        data-placed={placement ? "" : undefined}
        data-side={placement?.side}
        style={{
          ...style,
          position: "fixed",
          top: placement?.top ?? 0,
          right: "auto",
          bottom: "auto",
          left: placement?.left ?? 0,
          width: placement?.width ?? 0,
          maxHeight: placement?.maxHeight ?? FLOATING_LISTBOX_MAX_HEIGHT,
          overflowY: "auto",
          boxSizing: "border-box",
          pointerEvents: "auto",
          visibility: placement ? "visible" : "hidden",
        }}
      >
        {children}
      </Element>
    </div>,
    portalRoot,
  );
}
