import { useLayoutEffect, useState, type RefObject } from "react";
import { roomyCard } from "../../presentation/tasks";

/** Whether the open task's card has room for its wide layout, by its own
 * width and not by Expand: that flips at once while the width eases, and the
 * layout is to turn when there is room for it. `wide`: what a card opened
 * takes it for until it is measured. */
export function useRoomy(card: RefObject<HTMLElement | null>, wide: boolean): boolean {
  const [roomy, setRoomy] = useState(wide);
  useLayoutEffect(() => {
    if (!card.current) return;
    const observer = new ResizeObserver(([{ contentRect }]) => setRoomy(roomyCard(contentRect.width)));
    observer.observe(card.current);
    return () => observer.disconnect();
  }, [card]);
  return roomy;
}
