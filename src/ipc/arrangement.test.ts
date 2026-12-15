import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
const log = vi.hoisted(() => ({ warn: vi.fn() }));
vi.mock("./log", () => ({ log }));

import { arrangementAsk, arrangementFeed, arrangementFrame, arrangementTile, arrangementTrack, arrangementZones } from "./arrangement";
import type { CornerAsk } from "./generated/arrangement/CornerAsk";
import type { PressAsk } from "./generated/arrangement/PressAsk";
import type { Pressed } from "./generated/arrangement/Pressed";
import type { TileAsk } from "./generated/arrangement/TileAsk";
import type { Track } from "./generated/arrangement/Track";
import type { TrackAsk } from "./generated/arrangement/TrackAsk";
import type { Zones } from "./generated/arrangement/Zones";
import type { ZonesAsk } from "./generated/arrangement/ZonesAsk";

/** Pins the wire contract with src-tauri/src/arrangement/doors.rs: the
 * command names it registers, what each is asked with, and how a door's
 * coded refusal is told from no answer at all. */
describe("arrangement ipc", () => {
  beforeEach(() => {
    invoke.mockReset();
    log.warn.mockReset();
  });

  const ask: TileAsk = {
    team: "team-1",
    pane: "pane-2",
    members: ["pane-1", "pane-2"],
    view: { hidden: [], maximized: null },
    stage: { area: { width: 1000, height: 600 }, n: 3, dock: false },
    dock: false,
  };

  it("arrangementTile invokes arrangement_tile with the ask and passes the first size through", async () => {
    invoke.mockResolvedValueOnce({ kind: "ready", grid: { cols: 61, rows: 35 } });
    await expect(arrangementTile(ask)).resolves.toEqual({
      kind: "answered",
      size: { kind: "ready", grid: { cols: 61, rows: 35 } },
    });
    expect(invoke).toHaveBeenCalledWith("arrangement_tile", { ask });
    invoke.mockResolvedValueOnce({ kind: "notYet", missing: { kind: "window" } });
    await expect(arrangementTile(ask)).resolves.toEqual({
      kind: "answered",
      size: { kind: "notYet", missing: { kind: "window" } },
    });
  });

  it("arrangementTile tells the door's refusal by its code, and anything else thrown as no answer", async () => {
    invoke.mockRejectedValueOnce({ kind: "notAMember" });
    await expect(arrangementTile(ask)).resolves.toEqual({
      kind: "fault",
      fault: { kind: "refused", why: { kind: "notAMember" } },
    });
    // The frame door's code, a sentence, nothing: no refusal of this door's.
    for (const thrown of [{ kind: "noChrome" }, "notAMember", new Error("notAMember"), undefined]) {
      invoke.mockRejectedValueOnce(thrown);
      await expect(arrangementTile(ask)).resolves.toEqual({ kind: "fault", fault: { kind: "unreachable" } });
    }
  });

  it("arrangementFeed invokes arrangement_feed with the message and passes the door's answer through: a number, or how an arrival went", async () => {
    invoke.mockResolvedValueOnce({ kind: "numbered", n: 3 });
    await expect(arrangementFeed({ kind: "roster", team: "team-1", members: [{ pane: "pane-1", seat: { address: "lead", roleId: null } }] })).resolves.toEqual({
      kind: "answered",
      fed: { kind: "numbered", n: 3 },
    });
    expect(invoke).toHaveBeenCalledWith("arrangement_feed", {
      message: { kind: "roster", team: "team-1", members: [{ pane: "pane-1", seat: { address: "lead", roleId: null } }] },
    });
    invoke.mockResolvedValueOnce({ kind: "arrived", arrival: { kind: "notSaved", unsaved: { kind: "off" } } });
    await expect(arrangementFeed({ kind: "arrived", team: "team-1", pane: "pane-4", after: "pane-2" })).resolves.toEqual({
      kind: "answered",
      fed: { kind: "arrived", arrival: { kind: "notSaved", unsaved: { kind: "off" } } },
    });
  });

  it("arrangementFeed tells anything thrown as no answer: the door has no refusal of its own", async () => {
    for (const thrown of [null, { kind: "noChrome" }, "no app", new Error("no app"), undefined]) {
      invoke.mockRejectedValueOnce(thrown);
      await expect(arrangementFeed({ kind: "arrived", team: "team-1", pane: "pane-4", after: "pane-2" })).resolves.toEqual({
        kind: "fault",
        fault: { kind: "unreachable" },
      });
    }
  });

  it("arrangementAsk invokes arrangement_ask with the team and the intent and passes the outcome through with the version it was answered in", async () => {
    const answered = { rev: 7, outcome: { kind: "applied", step: { kind: "leadOthers", lead: "pane-1" } } };
    invoke.mockResolvedValueOnce(answered);
    await expect(arrangementAsk("team-1", { kind: "leadOthers" })).resolves.toEqual({ kind: "answered", answered });
    expect(invoke).toHaveBeenCalledWith("arrangement_ask", { team: "team-1", intent: { kind: "leadOthers" } });
    const refused = { rev: 7, outcome: { kind: "refused", refusal: { kind: "nothingToUndo" } } };
    invoke.mockResolvedValueOnce(refused);
    await expect(arrangementAsk("team-1", { kind: "undo" })).resolves.toEqual({ kind: "answered", answered: refused });
    expect(log.warn).not.toHaveBeenCalled();
  });

  it("arrangementAsk tells anything thrown as no answer, never throws, and hands what was thrown on with the fault, logging nothing itself", async () => {
    // The door's no answer crosses as null; a door not reached throws a sentence.
    for (const thrown of [null, { kind: "nothingToUndo" }, "no app", undefined]) {
      invoke.mockRejectedValueOnce(thrown);
      await expect(arrangementAsk("team-1", { kind: "undo" })).resolves.toEqual({
        kind: "fault",
        fault: { kind: "unreachable", error: expect.any(String) },
      });
    }
    invoke.mockRejectedValueOnce(new Error("no app"));
    await expect(arrangementAsk("team-1", { kind: "undo" })).resolves.toEqual({
      kind: "fault",
      fault: { kind: "unreachable", error: "no app" },
    });
    expect(log.warn).not.toHaveBeenCalled();
  });

  it("arrangementFrame tells its refusal by its code, and anything else thrown as no answer", async () => {
    invoke.mockRejectedValueOnce({ kind: "noChrome" });
    await expect(arrangementFrame([])).resolves.toEqual({
      kind: "fault",
      fault: { kind: "refused", why: { kind: "noChrome" } },
    });
    expect(invoke).toHaveBeenCalledWith("arrangement_frame", { asks: [], area: null });
    for (const thrown of [{ kind: "notAMember" }, "noChrome", undefined]) {
      invoke.mockRejectedValueOnce(thrown);
      await expect(arrangementFrame([])).resolves.toEqual({ kind: "fault", fault: { kind: "unreachable" } });
    }
  });

  const trackAsk: TrackAsk = {
    frame: { team: "team-1", members: ["pane-1", "pane-2"], view: { hidden: [], maximized: null } },
    area: { width: 1382, height: 870 },
    between: { before: "pane-1", after: "pane-2" },
    alone: false,
  };
  const divider: PressAsk = { kind: "divider", ...trackAsk };

  const way = { pieces: [{ from: 0, at: 0, rate: 1 }], stop: null, least: 383.6, past: 407.6, side: ["pane-2"], holders: ["pane-2"], equal: [] };

  it("arrangementTrack invokes arrangement_track with a divider's ask and passes its track through", async () => {
    const track: Pressed = {
      kind: "divider",
      rev: 4,
      axis: "across",
      line: { of: 0.5, px: -3 },
      riders: [
        { pane: "pane-1", edge: "right" },
        { pane: "pane-2", edge: "left" },
      ],
      inner: [],
      innerDividers: [],
      moving: [{ before: "pane-1", after: "pane-2" }],
      before: { ...way, side: ["pane-1"], holders: ["pane-1"] },
      after: way,
      grids: [{ pane: "pane-2", grids: [{ from: -383.6, grid: { cols: 133, rows: 52 } }] }],
    };
    invoke.mockResolvedValueOnce(track);
    await expect(arrangementTrack(divider)).resolves.toEqual({ kind: "answered", track });
    expect(invoke).toHaveBeenCalledWith("arrangement_track", { ask: divider });
  });

  /** The corner where the divider between pane-1 and pane-2 ends on the one
   * below them, of a team of three. */
  const cornerAsk: CornerAsk = {
    frame: { team: "team-1", members: ["pane-1", "pane-2", "pane-3"], view: { hidden: [], maximized: null } },
    area: { width: 1382, height: 870 },
    across: { before: "pane-1", after: "pane-2" },
    down: { before: "pane-2", after: "pane-3" },
    alone: false,
  };
  const corner: PressAsk = { kind: "corner", ...cornerAsk };

  it("arrangementTrack invokes arrangement_track with a corner's ask and passes its two tracks through", async () => {
    const track = (axis: Track["axis"], between: Track["moving"][number]): Track => ({
      rev: 4,
      axis,
      line: { of: 0.5, px: -3 },
      riders: [],
      inner: [],
      innerDividers: [],
      moving: [between],
      before: way,
      after: way,
      grids: [],
    });
    const tracks: Pressed = {
      kind: "corner",
      rev: 4,
      across: track("across", cornerAsk.across),
      down: track("down", cornerAsk.down),
      past: [{ across: "before", down: null, side: ["pane-1"] }],
    };
    invoke.mockResolvedValueOnce(tracks);
    await expect(arrangementTrack(corner)).resolves.toEqual({ kind: "answered", track: tracks });
    expect(invoke).toHaveBeenCalledWith("arrangement_track", { ask: corner });
  });

  it("arrangementTrack tells the door's refusal by its code, and anything else thrown as no answer", async () => {
    for (const asked of [divider, corner]) {
      for (const why of [{ kind: "noChrome" }, { kind: "noCell" }, { kind: "noDivider" }, { kind: "noCorner" }]) {
        invoke.mockRejectedValueOnce(why);
        await expect(arrangementTrack(asked)).resolves.toEqual({ kind: "fault", fault: { kind: "refused", why } });
      }
      // The tile door's code, a sentence, nothing: no refusal of this door's.
      for (const thrown of [{ kind: "notAMember" }, "noCorner", new Error("noDivider"), undefined]) {
        invoke.mockRejectedValueOnce(thrown);
        await expect(arrangementTrack(asked)).resolves.toEqual({ kind: "fault", fault: { kind: "unreachable" } });
      }
    }
  });

  const zonesAsk: ZonesAsk = {
    frame: { team: "team-1", members: ["pane-1", "pane-2"], view: { hidden: [], maximized: null } },
    area: { width: 1382, height: 870 },
    source: "pane-2",
  };

  it("arrangementZones invokes arrangement_zones with the ask and passes the zones through", async () => {
    const rect = { left: 6, top: 0, right: 688, bottom: 864 };
    const zones: Zones = {
      frame: { across: [], down: [], tiles: [], dividers: [], corners: [], tray: false },
      source: "pane-2",
      sourceTile: { left: 694, top: 0, right: 1376, bottom: 864 },
      targets: [
        {
          pane: "pane-1",
          tile: rect,
          zones: [
            { how: "swap", rects: [rect], lands: { kind: "moves", tiles: [{ pane: "pane-1", rect, grid: { cols: 84, rows: 52 } }] } },
            { how: "right", rects: [rect], lands: { kind: "stays" } },
            { how: "below", rects: [rect], lands: { kind: "noRoom" } },
          ],
        },
      ],
    };
    invoke.mockResolvedValueOnce(zones);
    await expect(arrangementZones(zonesAsk)).resolves.toEqual({ kind: "zones", zones });
    expect(invoke).toHaveBeenCalledWith("arrangement_zones", { ask: zonesAsk });
  });

  it("arrangementZones tells the door's refusal by its code, and anything else thrown as no answer", async () => {
    for (const why of [{ kind: "noChrome" }, { kind: "noCell" }, { kind: "noSource" }]) {
      invoke.mockRejectedValueOnce(why);
      await expect(arrangementZones(zonesAsk)).resolves.toEqual({ kind: "fault", fault: { kind: "refused", why } });
    }
    // The track door's code, a sentence, nothing: no refusal of this door's.
    for (const thrown of [{ kind: "noDivider" }, "noSource", new Error("noSource"), undefined]) {
      invoke.mockRejectedValueOnce(thrown);
      await expect(arrangementZones(zonesAsk)).resolves.toEqual({ kind: "fault", fault: { kind: "unreachable" } });
    }
  });

  it("arrangementFrame asks at the stage's area when given one, and passes the frames through", async () => {
    const framed = { rev: 4, frames: [] };
    invoke.mockResolvedValueOnce(framed);
    const area = { width: 1382, height: 870 };
    await expect(arrangementFrame([], area)).resolves.toEqual({ kind: "framed", framed });
    expect(invoke).toHaveBeenCalledWith("arrangement_frame", { asks: [], area });
  });
});
