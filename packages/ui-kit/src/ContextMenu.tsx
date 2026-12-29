/**
 * A menu opened by a right-click, at the pointer.
 *
 * The same list `MenuButton` opens (`MenuList`) — the same items, the same
 * keyboard walk, the same way of letting go — anchored at a point instead
 * of a button. The point is a zero-size box portaled to the page at the
 * pointer, so the floating layer's placement (flipping, clamping to the
 * viewport) works on it unchanged, whatever transforms the element that was
 * clicked sits under.
 *
 * Mounted while open; the caller drops it on `onClose`. Going away by a
 * press or a focus elsewhere is `useAwayClose`'s, as for every menu here.
 */
import { useId, useRef } from "react";
import { createPortal } from "react-dom";
import type { FocusHow } from "./focusShown";
import { MenuList, type MenuAction } from "./MenuButton";
import { useAwayClose } from "./useAwayClose";

export interface ContextMenuProps {
  /** The surface that opened the menu and may move to another document. */
  owner?: HTMLElement;
  /** Where the pointer opened it, in viewport pixels. */
  at: { x: number; y: number };
  actions: readonly MenuAction[];
  /** Names the menu. */
  ariaLabel: string;
  onClose(): void;
}

export function ContextMenu({ at, actions, ariaLabel, onClose, owner }: ContextMenuProps) {
  // FloatingListbox chooses its document before the point ref mounts.
  const anchorRef = useRef<HTMLElement | null>(owner ?? null);
  const doc = owner?.ownerDocument ?? document;
  const listRef = useRef<HTMLUListElement | null>(null);
  const id = useId();
  // Where focus was when it opened: a pick or an Escape puts it back, as
  // the button menu does for its trigger.
  const active = doc.activeElement;
  const returnTo = useRef(active instanceof HTMLElement || (doc.defaultView && active instanceof doc.defaultView.HTMLElement) ? active : null);

  // Once: putting focus back is itself a focus elsewhere, which the
  // away-close would otherwise answer with a second close.
  const closed = useRef(false);
  const close = () => {
    if (closed.current) return;
    closed.current = true;
    onClose();
  };
  useAwayClose(true, close, anchorRef, listRef, owner);

  const closeAndRestore = (how?: FocusHow) => {
    close();
    returnTo.current?.focus(how);
  };

  return (
    <>
      {createPortal(
        <span
          ref={anchorRef}
          className="kd-context-menu__anchor"
          style={{ position: "fixed", left: at.x, top: at.y, width: 0, height: 0 }}
          aria-hidden
        />,
        doc.body,
      )}
      {actions.length > 0 && (
        <MenuList
          anchorRef={anchorRef}
          listRef={listRef}
          id={id}
          ariaLabel={ariaLabel}
          actions={actions}
          onClose={closeAndRestore}
        />
      )}
    </>
  );
}
