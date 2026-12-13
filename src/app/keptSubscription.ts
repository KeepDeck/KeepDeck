/**
 * A subscription to a machine's channel the page keeps: one that failed is
 * made again a while later, until whoever made it stops it. What the page
 * hears on such a channel is what it waits on — the arrangement's gate, the
 * window's phase — so a single failed call must not leave it waiting for the
 * rest of the page's life.
 */

/** How long a subscription that failed waits before it is made again. */
export const RESUBSCRIBE_MS = 1_000;

/** Subscribe through `subscribe` from now on: a subscription that failed is
 *  told to `failed` and made again `RESUBSCRIBE_MS` later, as many times as
 *  it fails. Returns its stop: no subscription is made after it. */
export function keepSubscribed(subscribe: () => Promise<void>, failed: (error: unknown) => void): () => void {
  let stopped = false;
  const made = () => {
    if (stopped) return;
    subscribe().catch((error: unknown) => {
      failed(error);
      setTimeout(made, RESUBSCRIBE_MS);
    });
  };
  made();
  return () => {
    stopped = true;
  };
}
