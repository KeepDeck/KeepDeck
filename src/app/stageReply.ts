/** A frame or replayable visibility fact can be asked again when the door
 * stays silent. An ordinary shape may have changed the host already: keep
 * waiting for its view until a successor needs this team's queue. */
export async function stageReply<T>(reply: Promise<T>, successor?: AbortSignal): Promise<T | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let start!: () => void;
  const deadline = new Promise<null>((resolve) => {
    start = () => { timer = setTimeout(() => resolve(null), 5_000); };
    if (successor && !successor.aborted) successor.addEventListener("abort", start, { once: true });
    else start();
  });
  try {
    return await Promise.race([reply, deadline]);
  } finally {
    clearTimeout(timer);
    successor?.removeEventListener("abort", start);
  }
}
