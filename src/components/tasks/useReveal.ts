import { useCallback, useState } from "react";

/** The row the card's list was last asked to show, and which asking it was:
 * a person who scrolled away may ask for the same row again. */
export function useReveal() {
  const [reveal, setReveal] = useState<{ key: string | null; nth: number }>({ key: null, nth: 0 });
  const show = useCallback((key: string) => setReveal(({ nth }) => ({ key, nth: nth + 1 })), []);
  return { reveal, show };
}
