import { PlusIcon } from "@keepdeck/ui-kit";

/** A row's + — opens the window that adds to it. */
export function AddButton({ label, onClick }: { label: string; onClick(): void }) {
  return (
    <button type="button" className="tasks__add" aria-label={label} title={label} onClick={onClick}>
      <PlusIcon />
    </button>
  );
}
