import { Channel, invoke } from "@tauri-apps/api/core";
import { errorMessage } from "@keepdeck/plugin-api";
import { taggedAs } from "./codes";
import type { Answered } from "./generated/arrangement/Answered";
import type { Fed } from "./generated/arrangement/Fed";
import type { Feed } from "./generated/arrangement/Feed";
import type { FirstSize } from "./generated/arrangement/FirstSize";
import type { FrameAsk } from "./generated/arrangement/FrameAsk";
import type { FrameRefusal } from "./generated/arrangement/FrameRefusal";
import type { Framed } from "./generated/arrangement/Framed";
import type { Intent } from "./generated/arrangement/Intent";
import type { PressAsk } from "./generated/arrangement/PressAsk";
import type { Pressed } from "./generated/arrangement/Pressed";
import type { Snapshot } from "./generated/arrangement/Snapshot";
import type { TileAsk } from "./generated/arrangement/TileAsk";
import type { TileRefusal } from "./generated/arrangement/TileRefusal";
import type { TrackRefusal } from "./generated/arrangement/TrackRefusal";
import type { Zones } from "./generated/arrangement/Zones";
import type { ZonesAsk } from "./generated/arrangement/ZonesAsk";
import type { ZonesRefusal } from "./generated/arrangement/ZonesRefusal";
import type { TeamId } from "./generated/lifecycle/TeamId";
import type { StageArea } from "./generated/terminal/StageArea";

/**
 * The arrangement's Rust surface (keepdeck-arrangement): the one machine of
 * the app, fed what only the page knows, heard as its snapshot, asked the
 * person's intents for a team's shape, and asked for the frames the stage
 * lays its teams in, for the size a tile's terminal starts at, for the
 * tracks a press follows the cursor by — a divider's, or the two of a
 * corner where dividers meet — and for the zones a tile moved by its header
 * is released in. Its wire types are generated from the Rust structs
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

/** Why the ask door gave no answer: none at all — the machine gave none,
 * or the door was not reached — with what the failed call threw, as text
 * for the log of whoever asked. */
export type AskFault = { kind: "unreachable"; error: string };

/** The ask door's answer — the intent's outcome and the version of the
 * machine's state it was answered in — or why none came. */
export type AskAnswer = { kind: "answered"; answered: Answered } | { kind: "fault"; fault: AskFault };

/** Ask `intent` of `team`'s arrangement: answered with its outcome, a
 * refusal with its code included, and the version of the machine's state it
 * was answered in — the scale `arrangementFrame`'s `rev` is said on, so a
 * frame of that version or a newer one shows what the outcome made. Never
 * thrown: the door has no refusal of its own, so whatever a failed call
 * threw is no answer, and what it was goes with the fault. */
export async function arrangementAsk(team: TeamId, intent: Intent): Promise<AskAnswer> {
  try {
    const answered = await invoke<Answered>("arrangement_ask", { team, intent });
    return { kind: "answered", answered };
  } catch (thrown) {
    return { kind: "fault", fault: { kind: "unreachable", error: errorMessage(thrown) } };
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
 * read — asked at the stage's `area`, each tile with the cells its hole
 * holds there, once the machine holds the display's cell. Never thrown: the
 * door's refusal is told from a failed call by the shape of what was thrown
 * — its code — never by a string. */
export async function arrangementFrame(asks: readonly FrameAsk[], area?: StageArea): Promise<FrameAnswer> {
  try {
    const framed = await invoke<Framed>("arrangement_frame", { asks, area: area ?? null });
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

/** Why no track came: the door's refusal, with its code, or no answer from
 * the door at all. */
export type TrackFault = Fault<TrackRefusal>;

/** What a press rides — a divider's track, or a corner's two — or why
 * none came. */
export type TrackAnswer = { kind: "answered"; track: Pressed } | { kind: "fault"; fault: TrackFault };

const TRACK_REFUSAL: Record<TrackRefusal["kind"], true> = { noChrome: true, noCell: true, noDivider: true, noCorner: true };

/** Whether a thrown value is the track door's coded refusal. */
function isTrackRefusal(value: unknown): value is TrackRefusal {
  return taggedAs(value, "kind", TRACK_REFUSAL);
}

/** What the press `ask` names rides — the divider's track, or the corner's
 * two, as the answer's kind says — laid from the machine's state the door
 * read: its `rev` on the scale `arrangementFrame`'s is said on, so a frame
 * of the same `rev` is the picture it was laid in. Never thrown: the door's
 * refusal is told from a failed call by the shape of what was thrown — its
 * code — never by a string. */
export async function arrangementTrack(ask: PressAsk): Promise<TrackAnswer> {
  try {
    const track = await invoke<Pressed>("arrangement_track", { ask });
    return { kind: "answered", track };
  } catch (thrown) {
    return { kind: "fault", fault: faultOf(thrown, isTrackRefusal) };
  }
}

/** Why no zones came: the door's refusal, with its code, or no answer from
 * the door at all. */
export type ZonesFault = Fault<ZonesRefusal>;

/** A moved tile's zones, or why none came. */
export type ZonesAnswer = { kind: "zones"; zones: Zones } | { kind: "fault"; fault: ZonesFault };

const ZONES_REFUSAL: Record<ZonesRefusal["kind"], true> = { noChrome: true, noCell: true, noSource: true };

/** Whether a thrown value is the zones door's coded refusal. */
function isZonesRefusal(value: unknown): value is ZonesRefusal {
  return taggedAs(value, "kind", ZONES_REFUSAL);
}

/** The zones of the tile `ask` moves by its header — where on each other
 * tile a release swaps the two or stands it beside, and what each lays —
 * with the picture of the press they are laid in, from the machine's state
 * the door read. Never thrown: the door's refusal is told from a failed call
 * by the shape of what was thrown — its code — never by a string. */
export async function arrangementZones(ask: ZonesAsk): Promise<ZonesAnswer> {
  try {
    const zones = await invoke<Zones>("arrangement_zones", { ask });
    return { kind: "zones", zones };
  } catch (thrown) {
    return { kind: "fault", fault: faultOf(thrown, isZonesRefusal) };
  }
}
