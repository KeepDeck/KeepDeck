/** What says a task has others under it, drawn one way wherever it shows: on
 * its row and in its card's head. How far they have come is `SubtasksBar`. */
export function EpicChip({ text }: { text: string }) {
  return <span className="kd-tag tasks__epic-chip">{text}</span>;
}
