import { Channel, invoke } from "@tauri-apps/api/core";
import { taggedAs } from "./codes";
import type { Fed } from "./generated/arrangement/Fed";
import type { Feed } from "./generated/arrangement/Feed";
import type { FirstSize } from "./generated/arrangement/FirstSize";
import type { FrameAsk } from "./generated/arrangement/FrameAsk";
import type { FrameRefusal } from "./generated/arrangement/FrameRefusal";
import type { Framed } from "./generated/arrangement/Framed";
import type { Snapshot } from "./generated/arrangement/Snapshot";
import type { TileAsk } from "./generated/arrangement/TileAsk";
import type { TileRefusal } from "./generated/arrangement/TileRefusal";

/**
 * The arrangement's Rust surface (keepdeck-arrangement): the one machine of
 * the app, fed what only the page knows, heard as its snapshot, and asked
 * for the frames the stage lays its teams in and for the size a tile's
 * terminal starts at. Its wire types are generated from the Rust structs
 * (./generated/arrangement).
 */

/** Why the feed door gave no answer: none at all — the machine gave none,
 * or the door was not reached. */
export type FeedFault = { kind: "unreachable" };

/** The feed door's answer, or why none came. */
export type FeedAnswer = { kind: "answered"; fed: Fed } | { kind: "fault"; fault: FeedFault };

/** Feed the machine `feed`: a message answered with its number, which the
 * machine's snapshot `seen` reaches once it took it; a fork's arrival
 * answered once it is on disk, or at once with why not. Never thrown:
 * whatever a failed call threw is no answer. */
export async function arrangementFeed(feed: Feed): Promise<FeedAnswer> {
  try {
    const fed = await invoke<Fed>("arrangement_feed", { message: feed });
    return { kind: "answered", fed };
  } catch {
    return { kind: "fault", fault: { kind: "unreachable" } };
  }
}

/** The machine's snapshot, on one channel from now: as it stands, then each
 * change, in the order it was told. Once per page life. */
export async function arrangementSubscribe(onSnapshot: (snapshot: Snapshot) => void): Promise<void> {
  const channel = new Channel<Snapshot>();
  channel.onmessage = onSnapshot;
  await invoke("arrangement_subscribe", { onSnapshot: channel });
}

/** Why a door gave no answer: its refusal, with its code, or no answer from
 * the door at all. */
type Fault<Why> = { kind: "refused"; why: Why } | { kind: "unreachable" };

/** What a door's failed call threw, as its fault: the door's refusal when
 * `refused` reads it as one — by the shape of its code, never by a string —
 * and otherwise no answer. */
function faultOf<Why>(thrown: unknown, refused: (value: unknown) => value is Why): Fault<Why> {
  return refused(thrown) ? { kind: "refused", why: thrown } : { kind: "unreachable" };
}

/** Why no frames came: the door's refusal, with its code, or no answer from
 * the door at all. */
export type FrameFault = Fault<FrameRefusal>;

/** The frames asked for, or why none came. */
export type FrameAnswer = { kind: "framed"; framed: Framed } | { kind: "fault"; fault: FrameFault };

const FRAME_REFUSAL: Record<FrameRefusal["kind"], true> = { noChrome: true };

/** Whether a thrown value is the frame door's coded refusal. */
function isFrameRefusal(value: unknown): value is FrameRefusal {
  return taggedAs(value, "kind", FRAME_REFUSAL);
}

/** The frames of `asks`, in their order, as of the machine's state the door
 * read. Never thrown: the door's refusal is told from a failed call by the
 * shape of what was thrown — its code — never by a string. */
export async function arrangementFrame(asks: readonly FrameAsk[]): Promise<FrameAnswer> {
  try {
    const framed = await invoke<Framed>("arrangement_frame", { asks });
    return { kind: "framed", framed };
  } catch (thrown) {
    return { kind: "fault", fault: faultOf(thrown, isFrameRefusal) };
  }
}

/** Why no first size came: the door's refusal, with its code, or no answer
 * from the door at all. */
export type TileFault = Fault<TileRefusal>;

/** A tile's first size — its grid, or the fact it is not yet known without —
 * or why none came. */
export type TileAnswer = { kind: "answered"; size: FirstSize } | { kind: "fault"; fault: TileFault };

const TILE_REFUSAL: Record<TileRefusal["kind"], true> = { notAMember: true };

/** Whether a thrown value is the tile door's coded refusal. */
function isTileRefusal(value: unknown): value is TileRefusal {
  return taggedAs(value, "kind", TILE_REFUSAL);
}

/** The first size of the tile `ask` names, from the machine's state the door
 * read and the window's phase as it stands. Never thrown: the door's refusal
 * is told from a failed call by the shape of what was thrown — its code —
 * never by a string. */
export async function arrangementTile(ask: TileAsk): Promise<TileAnswer> {
  try {
    const size = await invoke<FirstSize>("arrangement_tile", { ask });
    return { kind: "answered", size };
  } catch (thrown) {
    return { kind: "fault", fault: faultOf(thrown, isTileRefusal) };
  }
}
