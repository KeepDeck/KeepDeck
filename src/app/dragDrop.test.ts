// @vitest-environment happy-dom
import { DROP_BLOCKER_ATTR } from "@keepdeck/ui-kit/dropBlocker";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Input } from "../ipc/generated/terminal/Input";
import { log } from "../ipc/log";
import { present } from "@keepdeck/plugin-api/testing";

// The panes' live sessions, as the registry knows them, and what was sent to
// their terminals: where a drop goes, and what it says there.
const panes = vi.hoisted(() => ({
  sessions: new Map<string, number>(),
  sent: [] as { session: number; input: Input }[],
}));
vi.mock("./ptyManager", () => ({ livePaneSession: (paneId: string) => panes.sessions.get(paneId) ?? null }));
vi.mock("../ipc/terminal", () => ({
  inputTerminal: (session: number, input: Input) => {
    panes.sent.push({ session, input });
    return Promise.resolve("taken");
  },
}));

import { deliverPathsToPoint, dropBlockers } from "./dragDrop";

/** happy-dom lays nothing out, so a fixture states its own geometry. */
function place(
  el: Element,
  box: { left: number; top: number; right: number; bottom: number },
): void {
  vi.spyOn(el, "getBoundingClientRect").mockReturnValue(
    new DOMRect(box.left, box.top, box.right - box.left, box.bottom - box.top),
  );
}

/**
 * The deck as DeckStage really builds it: a `.deck__workspace` layer per
 * workspace, hidden ones carrying `--hidden`, panes inside the grid wrap.
 * `pane-1` occupies the left half, `pane-2` the right.
 */
function deck({ hidden = false } = {}): void {
  document.body.innerHTML = `
    <main class="deck__workspace">
      <div class="deck__gridwrap"><div class="deck__grid">
        <section data-pane-id="pane-1"></section>
        <section data-pane-id="pane-2"></section>
      </div></div>
    </main>
    ${
      hidden
        ? `<main class="deck__workspace deck__workspace--hidden">
             <div class="deck__gridwrap"><div class="deck__grid">
               <section data-pane-id="pane-99"></section>
             </div></div>
           </main>`
        : ""
    }`;
  place(present(document.querySelector('[data-pane-id="pane-1"]'), "the pane-1 element"), {
    left: 0,
    top: 0,
    right: 100,
    bottom: 100,
  });
  place(present(document.querySelector('[data-pane-id="pane-2"]'), "the pane-2 element"), {
    left: 100,
    top: 0,
    right: 200,
    bottom: 100,
  });
  // An inactive layer keeps REAL rects at the same coordinates — that is what
  // makes the `--hidden` exclusion load-bearing rather than cosmetic.
  if (hidden) {
    place(present(document.querySelector('[data-pane-id="pane-99"]'), "the pane-99 element"), {
      left: 0,
      top: 0,
      right: 100,
      bottom: 100,
    });
  }
}

/** Put a declared blocker over `pane-2`, the way a floating dock or an open
 * peek covers part of the deck. */
function cover(box = { left: 100, top: 0, right: 200, bottom: 100 }): void {
  const el = document.body.appendChild(document.createElement("aside"));
  el.setAttribute(DROP_BLOCKER_ATTR, "");
  place(el, box);
}

const noImages = async (paths: string[]) => paths.map(() => false);

/** The paths a drop sent to session `session`'s terminal, each as the
 * terminal is told it — the path, and whether it is an image's. */
const droppedInto = (session: number) =>
  panes.sent.filter((sent) => sent.session === session).map(({ input }) => (input.kind === "drop" ? input.paths : input));

describe("deliverPathsToPoint — the whole drop, for both entry points", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    document.body.innerHTML = "";
    panes.sessions.clear();
    panes.sent.splice(0);
    // pane-1, pane-2 and the hidden pane-99 each run a session of their own.
    panes.sessions.set("pane-1", 1).set("pane-2", 2).set("pane-99", 99);
  });

  it("drops a dragged path into the pane under the drop point, returning its id", async () => {
    deck();
    const id = await deliverPathsToPoint(["/repo/main.ts"], { x: 50, y: 50 }, noImages);
    expect(id).toBe("pane-1");
    expect(droppedInto(1)).toEqual([[{ path: "/repo/main.ts", image: false }]]);
  });

  it("drops a whole OS drop's paths in one insertion", async () => {
    // The Finder path carries many at once; the pointer drag carries one.
    deck();
    const id = await deliverPathsToPoint(["/repo/a.ts", "/repo/b.ts"], { x: 50, y: 50 }, noImages);
    expect(id).toBe("pane-1");
    expect(droppedInto(1)).toEqual([
      [
        { path: "/repo/a.ts", image: false },
        { path: "/repo/b.ts", image: false },
      ],
    ]);
  });

  it("drops the blanks out of a batch and delivers the rest", async () => {
    // One unresolvable path in a multi-file drop must cost that path, not the
    // drop: the sniff and the insertion both have to see the same filtered
    // list, or the image flags land on the wrong names.
    deck();
    const id = await deliverPathsToPoint(["", "/repo/a.ts", "", "/repo/logo.png"], { x: 50, y: 50 }, async (paths) =>
      paths.map((p) => p.endsWith(".png")),
    );
    expect(id).toBe("pane-1");
    expect(droppedInto(1)).toEqual([
      [
        { path: "/repo/a.ts", image: false },
        { path: "/repo/logo.png", image: true },
      ],
    ]);
  });

  it("ignores a drop with nothing to deliver", async () => {
    deck();
    expect(await deliverPathsToPoint([], { x: 50, y: 50 }, noImages)).toBeNull();
    expect(await deliverPathsToPoint([""], { x: 50, y: 50 }, noImages)).toBeNull();
    expect(panes.sent).toEqual([]);
  });

  it("ignores a drop that misses every pane", async () => {
    deck();
    expect(await deliverPathsToPoint(["/a"], { x: 500, y: 500 }, noImages)).toBeNull();
    expect(panes.sent).toEqual([]);
  });

  it("ignores a drop on a pane with no live session", async () => {
    deck();
    panes.sessions.delete("pane-1");
    expect(await deliverPathsToPoint(["/a"], { x: 50, y: 50 }, noImages)).toBeNull();
    expect(panes.sent).toEqual([]);
  });

  it("refuses a drop released on a surface covering the deck", async () => {
    // The point is inside pane-2's rect, and pane-2 is still laid out under
    // the panel — which is exactly why the pane list alone is not an answer.
    deck();
    cover();
    expect(await deliverPathsToPoint(["/a"], { x: 150, y: 50 }, noImages)).toBeNull();
    expect(panes.sent).toEqual([]);
  });

  it("leaves the deck reachable everywhere the surface does not cover", async () => {
    deck();
    cover();
    expect(await deliverPathsToPoint(["/a"], { x: 50, y: 50 }, noImages)).toBe("pane-1");
  });

  it("never delivers into a workspace nobody is looking at", async () => {
    // The hidden layer's pane sits at the same coordinates and keeps a real
    // rect, so the only thing keeping the drop out of it is the selector.
    deck({ hidden: true });
    expect(await deliverPathsToPoint(["/a"], { x: 50, y: 50 }, noImages)).toBe("pane-1");
    expect(droppedInto(99)).toEqual([]);
    expect(droppedInto(1)).toHaveLength(1);
  });

  it("treats an image-sniff failure as plain text, not a dropped file", async () => {
    deck();
    vi.spyOn(log, "debug").mockImplementation(() => {});
    await deliverPathsToPoint(["/a/f"], { x: 1, y: 1 }, async () => {
      throw new Error("sniff failed");
    });
    expect(droppedInto(1)).toEqual([[{ path: "/a/f", image: false }]]);
  });

  it("traces a sniff failure rather than degrading the drop in silence", async () => {
    // The two entry points used to disagree here: one logged, one swallowed,
    // so the same backend failure was diagnosable through a Finder drop and
    // invisible through a dragged tree row.
    deck();
    const debug = vi.spyOn(log, "debug").mockImplementation(() => {});
    await deliverPathsToPoint(["/a/f"], { x: 1, y: 1 }, async () => {
      throw new Error("sniff failed");
    });
    expect(debug).toHaveBeenCalledWith("web:dnd", expect.stringContaining("sniff failed"));
  });
});

describe("dropBlockers — the surfaces over the stage, for every drop", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  });

  it("reads each surface that declares itself, by its live rect, and nothing else", () => {
    deck();
    cover();
    cover({ left: 0, top: 400, right: 300, bottom: 500 });
    expect(dropBlockers()).toEqual([
      { left: 100, top: 0, right: 200, bottom: 100 },
      { left: 0, top: 400, right: 300, bottom: 500 },
    ]);
  });

  it("reads none where no surface covers the stage — a docked dock takes a column", () => {
    deck();
    expect(dropBlockers()).toEqual([]);
  });
});
