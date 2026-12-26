import { useState } from "react";
import { VirtualList, type VirtualListProps } from "@keepdeck/ui-kit/VirtualList";
import type { Bookmark } from "../gitView";

/** Mount only after rows have arrived. Re-rendering a live list must not
 * turn the latest scroll event into a request to scroll again. */
export function GitList<T>({ bookmark, restoreKey, ...props }: VirtualListProps<T> & {
  bookmark: Bookmark;
  restoreKey?: (items: readonly T[], key: string) => string;
}) {
  const [goTo] = useState(() => {
    const place = bookmark.read();
    return place && restoreKey ? { ...place, key: restoreKey(props.items, place.key) } : place;
  });
  return <VirtualList {...props} goTo={goTo} onPlace={bookmark.onPlace} />;
}
