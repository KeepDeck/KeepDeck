/** One send at a time, for what makes a task: a second one asked while one
 * is on its way does nothing, since a person cannot delete the task it would
 * make. */
export interface OneSend {
  sending(): boolean;
  /** An answer, a refusal too, frees it, as does work that fails — its error
   * is the caller's. */
  send(work: () => Promise<unknown>): Promise<void>;
}

/** `changed` hears each time one goes out and comes back. */
export function createOneSend(changed: (sending: boolean) => void): OneSend {
  let out = false;
  const set = (sending: boolean) => {
    out = sending;
    changed(sending);
  };
  return {
    sending: () => out,
    async send(work) {
      if (out) return;
      set(true);
      try {
        await work();
      } finally {
        set(false);
      }
    },
  };
}
