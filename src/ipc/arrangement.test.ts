import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));

import { arrangementFeed, arrangementFrame, arrangementTile } from "./arrangement";
import type { TileAsk } from "./generated/arrangement/TileAsk";

/** Pins the wire contract with src-tauri/src/arrangement/doors.rs: the
 * command names it registers, what each is asked with, and how a door's
 * coded refusal is told from no answer at all. */
describe("arrangement ipc", () => {
  beforeEach(() => invoke.mockReset());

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

  it("arrangementFrame tells its refusal by its code, and anything else thrown as no answer", async () => {
    invoke.mockRejectedValueOnce({ kind: "noChrome" });
    await expect(arrangementFrame([])).resolves.toEqual({
      kind: "fault",
      fault: { kind: "refused", why: { kind: "noChrome" } },
    });
    expect(invoke).toHaveBeenCalledWith("arrangement_frame", { asks: [] });
    for (const thrown of [{ kind: "notAMember" }, "noChrome", undefined]) {
      invoke.mockRejectedValueOnce(thrown);
      await expect(arrangementFrame([])).resolves.toEqual({ kind: "fault", fault: { kind: "unreachable" } });
    }
  });
});
