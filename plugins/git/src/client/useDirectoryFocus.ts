import { useLayoutEffect, useRef, type RefObject } from "react";
import type { Session } from "./session";

// Setting inert may move focus to the document body. Remember the mounted
// directory before that DOM change, never a path that could name a new row.
export function useDirectoryFocus(panel: RefObject<HTMLElement | null>, session: Session, rechecking: boolean) {
  const pending = useRef<{ row: HTMLElement; checkout: string } | undefined>(undefined);
  useLayoutEffect(() => session.subscribe(() => {
    const { rechecking: checkout, scope } = session.getSnapshot();
    if (!checkout || scope || pending.current) return;
    const node = panel.current;
    const row = node?.ownerDocument.activeElement?.closest<HTMLElement>('[data-nav-area="directories"] .kdg-nav-item');
    if (row && node?.contains(row)) pending.current = { row, checkout };
  }), [panel, session]);

  useLayoutEffect(() => {
    const saved = pending.current;
    if (!saved) return;
    const { row, checkout } = saved;
    const doc = row.ownerDocument;
    const cancel = () => { pending.current = undefined; };
    if (rechecking) {
      doc.addEventListener("pointerdown", cancel, true);
      doc.addEventListener("focusin", cancel, true);
      doc.defaultView?.addEventListener("blur", cancel);
      return () => {
        doc.removeEventListener("pointerdown", cancel, true);
        doc.removeEventListener("focusin", cancel, true);
        doc.defaultView?.removeEventListener("blur", cancel);
      };
    }
    cancel();
    const { scope, snapshot } = session.getSnapshot();
    if (snapshot && scope?.checkoutId === checkout && panel.current?.contains(row) &&
      doc.activeElement === doc.body && !row.closest("[inert]")) {
      row.focus({ preventScroll: true });
    }
  }, [panel, session, rechecking]);
}
