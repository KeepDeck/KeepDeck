import { Channel, invoke } from "@tauri-apps/api/core";
import { taggedAs } from "./codes";
import type { Feed } from "./generated/arrangement/Feed";
import type { FrameAsk } from "./generated/arrangement/FrameAsk";
import type { FrameRefusal } from "./generated/arrangement/FrameRefusal";
import type { Framed } from "./generated/arrangement/Framed";
import type { Snapshot } from "./generated/arrangement/Snapshot";

/**
 * The arrangement's Rust surface (keepdeck-arrangement): the one machine of
 * the app, fed what only the page knows, heard as its snapshot, and asked
 * for the frames the stage lays its teams in. Its wire types are generated
 * from the Rust structs (./generated/arrangement).
 */

/** Feed the machine `feed`: answered with the message's number, which the
 * machine's snapshot `seen` reaches once it took it. */
export async function arrangementFeed(feed: Feed): Promise<number> {
  return await invoke<number>("arrangement_feed", { message: feed });
}

/** The machine's snapshot, on one channel from now: as it stands, then each
 * change, in the order it was told. Once per page life. */
export async function arrangementSubscribe(onSnapshot: (snapshot: Snapshot) => void): Promise<void> {
  const channel = new Channel<Snapshot>();
  channel.onmessage = onSnapshot;
  await invoke("arrangement_subscribe", { onSnapshot: channel });
}

/** Why no frames came: the door's refusal, with its code, or no answer from
 * the door at all. */
export type FrameFault = { kind: "refused"; why: FrameRefusal } | { kind: "unreachable" };

/** The frames asked for, or why none came. */
export type FrameAnswer = { kind: "framed"; framed: Framed } | { kind: "fault"; fault: FrameFault };

const REFUSAL: Record<FrameRefusal["kind"], true> = { noChrome: true };

/** Whether a thrown value is the frame door's coded refusal. */
function isFrameRefusal(value: unknown): value is FrameRefusal {
  return taggedAs(value, "kind", REFUSAL);
}

/** The frames of `asks`, in their order, as of the machine's state the door
 * read. Never thrown: the door's refusal is told from a failed call by the
 * shape of what was thrown — its code — never by a string. */
export async function arrangementFrame(asks: readonly FrameAsk[]): Promise<FrameAnswer> {
  try {
    const framed = await invoke<Framed>("arrangement_frame", { asks });
    return { kind: "framed", framed };
  } catch (thrown) {
    const fault: FrameFault = isFrameRefusal(thrown) ? { kind: "refused", why: thrown } : { kind: "unreachable" };
    return { kind: "fault", fault };
  }
}
