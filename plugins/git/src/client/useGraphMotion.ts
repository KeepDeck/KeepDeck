import { useLayoutEffect, useRef } from "react";
import { commitHeight } from "./graphWalk";
import type { HistoryState } from "./history";

interface Movement {
  animation: Animation;
  distance: number;
  cancel(): void;
}

// Only the list moves. The column headers, scroll viewport and hit targets
// keep their layout, and a second delivery never queues behind the first.
export function useGraphMotion(revision: string | number | undefined, matches: boolean, prepend: HistoryState["prepend"]) {
  const list = useRef<HTMLUListElement>(null);
  const previous = useRef<{ revision: typeof revision; from?: typeof revision; prepend?: HistoryState["prepend"] }>({ revision });
  const active = useRef<Movement | undefined>(undefined);
  useLayoutEffect(() => () => active.current?.cancel(), []);

  useLayoutEffect(() => {
    const changed = revision !== previous.current.revision;
    const from = changed ? previous.current.revision : previous.current.from;
    const count = !matches && prepend && prepend.from === from ? Math.min(prepend.count, 3) : 0;
    if (!changed && (!count || prepend === previous.current.prepend)) return;
    previous.current = { revision, from, prepend };
    const running = active.current;
    const progress = running?.animation.effect?.getComputedTiming().progress ?? 1;
    const remaining = (running?.distance ?? 0) * (1 - progress);
    running?.cancel();

    const node = list.current;
    const viewport = node?.parentElement;
    if (!node?.animate || !viewport || revision === undefined) return;
    const media = node.ownerDocument.defaultView?.matchMedia?.("(prefers-reduced-motion: reduce)");
    if (media?.matches) return;

    if (!matches && (!count || viewport.scrollTop > 0)) return;
    const distance = count ? Math.min(3 * commitHeight, count * commitHeight + remaining) : 0;
    const animation = matches
      ? node.animate([{ opacity: 0.82 }, { opacity: 1 }], { duration: 140, easing: "ease-out" })
      : node.animate([{ transform: "translateY(-" + distance + "px)" }, { transform: "translateY(0px)" }], {
        duration: 200, easing: "cubic-bezier(.22,.61,.36,1)",
      });
    const cancel = () => {
      if (active.current?.animation !== animation) return;
      active.current = undefined;
      viewport.removeEventListener("scroll", cancel);
      viewport.removeEventListener("wheel", cancel);
      media?.removeEventListener("change", cancel);
      animation.cancel();
    };
    active.current = { animation, distance, cancel };
    viewport.addEventListener("scroll", cancel, { passive: true });
    viewport.addEventListener("wheel", cancel, { passive: true });
    media?.addEventListener("change", cancel);
    animation.onfinish = cancel;
    animation.oncancel = cancel;
  }, [matches, revision, prepend]);

  return list;
}
