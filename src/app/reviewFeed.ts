/** The event carries no data. Subscribe before the first read, then fold a
 * burst of wakeups during a read into one more pass over the durable queue. */
export function createReviewFeed(
  changed: (refresh: () => void) => Promise<() => void>,
  collect: () => Promise<void>,
) {
  let active = false;
  let reading = false;
  let again = false;
  let unlisten: (() => void) | undefined;

  function refresh() {
    if (!active) return;
    if (reading) {
      again = true;
      return;
    }
    reading = true;
    void collect().catch(() => {
      // No receipt on failure. Retry on the next wake or activation.
    }).finally(() => {
      reading = false;
      if (again) {
        again = false;
        refresh();
      }
    });
  }

  return {
    active: () => active,
    refresh,
    start() {
      if (active) return;
      active = true;
      void changed(refresh).then(off => {
        if (active) unlisten = off;
        else off();
      }).catch(() => {}).finally(refresh);
    },
    dispose() {
      active = false;
      unlisten?.();
      unlisten = undefined;
    },
  };
}
