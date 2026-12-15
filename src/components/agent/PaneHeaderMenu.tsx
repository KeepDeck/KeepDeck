import type { PaneAct, PaneWindowView } from "../../presentation/paneHeaderView";
import { ContextMenu } from "../../ui/contextMenu";

/**
 * The menu a right click on a pane's header opens, at the pointer: the
 * lines its window view decides (`paneWindowView`), each bound to the act it
 * names — a greyed line saying why, and doing nothing.
 */
export function PaneHeaderMenu({
  view,
  at,
  acts,
  onClose,
}: {
  view: Pick<PaneWindowView, "menu" | "menuLabel">;
  /** Where the pointer opened it, in viewport pixels. */
  at: { x: number; y: number };
  /** What each line does. */
  acts: Record<PaneAct, () => void>;
  onClose(): void;
}) {
  return (
    <ContextMenu
      at={at}
      ariaLabel={view.menuLabel}
      actions={view.menu.map((line) => ({
        id: line.act,
        label: line.label,
        disabled: line.refusal !== null,
        refusal: line.refusal ?? undefined,
        onSelect: acts[line.act],
      }))}
      onClose={onClose}
    />
  );
}
