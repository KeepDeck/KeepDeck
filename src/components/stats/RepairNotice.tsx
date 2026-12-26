import { REPAIR } from "../../presentation/stats/repairView";

/** Says above the Overview that usage was counted twice, and leads to it. */
export function RepairNotice({ text, onOpen }: { text: string | null; onOpen(): void }) {
  if (text === null) return null;
  return (
    <p className="stats__warning stats__repair-notice">
      {text}
      <button type="button" className="stats__link" onClick={onOpen}>
        {REPAIR.review}
      </button>
    </p>
  );
}
