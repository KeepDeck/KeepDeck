// @vitest-environment happy-dom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ILink, ILinkProvider } from "@xterm/xterm";
import { linkHint, openLink, registerTerminalLinks, type LinkHost, type LinkTerminal } from "./terminalLinks";
import type { PaneHint } from "./PaneHint";
import { present } from "@keepdeck/plugin-api/testing";

// The kit's linker is INVERTED: the open primitives are injected on the
// target, not imported. A test hands in `vi.fn()`s directly — no ipc module to
// mock, which is the whole point of the inversion.
const opener = {
  openUrl: vi.fn(async (_url: string) => {}),
  openPath: vi.fn(
    async (_path: string): Promise<void | { notice?: string }> => {},
  ),
};

/** Rows of a fake xterm buffer; `wrapped` marks a continuation row. */
type Row = { text: string; wrapped?: boolean };

/** The grid a stub measures by; without one the stub has no element (xterm
 * not yet opened), so a ⌘-mousedown cannot resolve a cell. */
type Grid = { cols: number; rows: number; viewportY?: number };

/** The slice of Terminal the linker touches: provider registry + buffer.
 *  With a grid, cells are 10px wide × 20px tall and the screen sits at the
 *  viewport origin, so cellFromEvent resolves a cell. */
function stubTerm(rows: Row[], opts: { cols?: number; grid?: Grid } = {}) {
  let provider: ILinkProvider | undefined;
  const dispose = vi.fn();
  const grid = opts.grid;
  const screen = grid && {
    getBoundingClientRect: () => ({
      left: 0,
      top: 0,
      width: grid.cols * 10,
      height: grid.rows * 20,
    }),
  };
  const term: LinkTerminal = {
    // A real terminal always has a width; a wide one leaves short rows unstitched.
    cols: grid?.cols ?? opts.cols ?? 80,
    rows: grid?.rows ?? 24,
    element: screen && { querySelector: () => screen },
    registerLinkProvider(p: ILinkProvider) {
      provider = p;
      return { dispose };
    },
    buffer: {
      active: {
        viewportY: grid?.viewportY ?? 0,
        getLine(y: number) {
          const row = rows[y];
          if (!row) return undefined;
          return {
            isWrapped: row.wrapped === true,
            translateToString: (trimRight: boolean) =>
              trimRight ? row.text.replace(/\s+$/, "") : row.text,
          };
        },
      },
    },
  };
  return {
    term,
    provider: () => present(provider, "the link provider"),
    dispose,
  };
}

/** The host anchors hint coordinates and carries the ⌘-mousedown listener. */
const host: LinkHost = {
  getBoundingClientRect: () => ({ left: 10, top: 20 }),
  addEventListener: () => {},
  removeEventListener: () => {},
};

/** A host that captures its listeners so a test can fire a ⌘-mousedown. */
function captureHost() {
  type Listener = (event: MouseEvent) => void;
  const handlers: Record<string, Listener[]> = {};
  const el: LinkHost = {
    getBoundingClientRect: () => ({ left: 0, top: 0 }),
    addEventListener: (type, fn) => {
      (handlers[type] ??= []).push(fn);
    },
    removeEventListener: (type, fn) => {
      handlers[type] = (handlers[type] ?? []).filter((f) => f !== fn);
    },
  };
  return {
    host: el,
    fire: (type: string, ev: Partial<MouseEvent>) =>
      (handlers[type] ?? []).forEach((f) => f(mouseEvent(ev))),
    count: (type: string) => (handlers[type] ?? []).length,
  };
}

/** A term stub with measurable grid geometry so cellFromEvent resolves a cell. */
function stubTermWithGrid(rows: Row[], grid: Grid) {
  return stubTerm(rows, { grid });
}

/** A left-edge ⌘-mousedown over the cell whose 1-based column is `col`, row 1. */
const metaDownAtCol = (col: number): Partial<MouseEvent> => ({
  metaKey: true,
  clientX: (col - 1) * 10, // left pixel of the cell — the easy-to-miss edge
  clientY: 0,
  preventDefault: vi.fn(),
  stopPropagation: vi.fn(),
});

function linksAt(provider: ILinkProvider, lineNumber: number) {
  let out: ILink[] | undefined;
  provider.provideLinks(lineNumber, (links) => {
    out = links;
  });
  return out;
}

const mouseEvent = (over: Partial<MouseEvent> = {}): MouseEvent =>
  Object.assign(new MouseEvent("mousedown"), {
    metaKey: false,
    clientX: 110,
    clientY: 220,
    ...over,
  });
const click = (over: Partial<MouseEvent> = {}) => mouseEvent(over);

const flush = async () => {
  await Promise.resolve();
  await Promise.resolve();
};

describe("registerTerminalLinks", () => {
  let showHint: ReturnType<typeof vi.fn<(hint: PaneHint) => void>>;
  const target = (cwd: string | null) => ({ cwd, showHint, ...opener });

  beforeEach(() => {
    vi.clearAllMocks();
    showHint = vi.fn();
  });

  it("detects a URL and hands xterm its buffer range", () => {
    const { term, provider } = stubTerm([
      { text: "  Local: http://localhost:5173/ ready" },
    ]);
    registerTerminalLinks(term, host, target(null));

    const links = linksAt(provider(), 1);
    expect(links).toHaveLength(1);
    expect(present(links, "the links")[0].text).toBe("http://localhost:5173/");
    expect(present(links, "the links")[0].range).toEqual({
      start: { x: 10, y: 1 },
      end: { x: 31, y: 1 },
    });
  });

  it("reports a line without links as undefined", () => {
    const { term, provider } = stubTerm([{ text: "plain text, no links" }]);
    registerTerminalLinks(term, host, target(null));

    expect(linksAt(provider(), 1)).toBeUndefined();
  });

  it("joins wrapped rows into one link, from either row", () => {
    const { term, provider } = stubTerm([
      { text: "ready at http://localhost:51" },
      { text: "73/", wrapped: true },
    ]);
    registerTerminalLinks(term, host, target(null));

    for (const lineNumber of [1, 2]) {
      const links = linksAt(provider(), lineNumber);
      expect(links).toHaveLength(1);
      expect(present(links, "the links")[0].text).toBe("http://localhost:5173/");
      expect(present(links, "the links")[0].range).toEqual({
        start: { x: 10, y: 1 },
        end: { x: 3, y: 2 },
      });
    }
  });

  it("joins an application hard-wrapped path into one link, from any of its rows", () => {
    // The child app wrapped the path to cols=10 itself: real newlines, a
    // 2-space hanging indent, full non-final rows (no `wrapped` flag).
    const { term, provider } = stubTerm(
      [
        { text: "/aa/bb/ccc" },
        { text: "  dd/ee/ff" },
        { text: "  gg.ts" },
      ],
      { cols: 10 },
    );
    registerTerminalLinks(term, host, target("/wt"));

    for (const lineNumber of [1, 2, 3]) {
      const links = linksAt(provider(), lineNumber);
      expect(links).toHaveLength(1);
      expect(present(links, "the links")[0].text).toBe("/aa/bb/cccdd/ee/ffgg.ts");
      // Range spans the head row's "/" to the tail row's ".ts", indent undone.
      expect(present(links, "the links")[0].range).toEqual({
        start: { x: 1, y: 1 },
        end: { x: 7, y: 3 },
      });
    }
  });

  it("answers a plain click with the ⌘ affordance instead of opening", () => {
    const { term, provider } = stubTerm([{ text: "http://localhost:5173/" }]);
    registerTerminalLinks(term, host, target(null));

    present(linksAt(provider(), 1), "the links at that position")[0].activate(click({ metaKey: false }), "");
    expect(showHint).toHaveBeenCalledWith({
      text: "⌘-click to open",
      // Click point translated to host-local coordinates.
      x: 100,
      y: 200,
    });
    expect(opener.openUrl).not.toHaveBeenCalled();
    expect(opener.openPath).not.toHaveBeenCalled();
  });

  it("opens a URL on ⌘-click", () => {
    const { term, provider } = stubTerm([{ text: "http://localhost:5173/" }]);
    registerTerminalLinks(term, host, target(null));

    present(linksAt(provider(), 1), "the links at that position")[0].activate(click({ metaKey: true }), "");
    expect(opener.openUrl).toHaveBeenCalledWith("http://localhost:5173/");
    expect(showHint).not.toHaveBeenCalled();
  });

  it("resolves a relative path against the surface's cwd on ⌘-click", () => {
    const { term, provider } = stubTerm([{ text: "error at src/main.ts:12" }]);
    registerTerminalLinks(term, host, target("/wt/b"));

    present(linksAt(provider(), 1), "the links at that position")[0].activate(click({ metaKey: true }), "");
    expect(opener.openPath).toHaveBeenCalledWith("/wt/b/src/main.ts");
  });

  it("surfaces a failed open next to the click", async () => {
    opener.openUrl.mockRejectedValueOnce("boom");
    const { term, provider } = stubTerm([{ text: "http://localhost:5173/" }]);
    registerTerminalLinks(term, host, target(null));

    present(linksAt(provider(), 1), "the links at that position")[0].activate(click({ metaKey: true }), "");
    await flush();
    expect(showHint).toHaveBeenCalledWith({
      text: "Couldn't open http://localhost:5173/",
      x: 100,
      y: 200,
    });
  });

  it("shows an opener's notice at the click; a silent resolution shows nothing", async () => {
    // A resolution can carry a notice — e.g. the host's file-open chain saying
    // it fell back to the system opener after an in-app handler declined.
    opener.openPath.mockResolvedValueOnce({ notice: "Opened externally" });
    const { term, provider } = stubTerm([{ text: "see /wt/a/readme.md now" }]);
    registerTerminalLinks(term, host, target(null));

    present(linksAt(provider(), 1), "the links at that position")[0].activate(click({ metaKey: true }), "");
    await flush();
    expect(showHint).toHaveBeenCalledWith({
      text: "Opened externally",
      x: 100,
      y: 200,
    });

    showHint.mockClear();
    opener.openPath.mockResolvedValueOnce(undefined);
    present(linksAt(provider(), 1), "the links at that position")[0].activate(click({ metaKey: true }), "");
    await flush();
    expect(showHint).not.toHaveBeenCalled();
  });

  it("passes xterm's provider disposable through", () => {
    const { term, dispose } = stubTerm([{ text: "" }]);
    registerTerminalLinks(term, host, target(null)).dispose();
    expect(dispose).toHaveBeenCalled();
  });
});

describe("registerTerminalLinks — arming-independent ⌘-click", () => {
  let showHint: ReturnType<typeof vi.fn<(hint: PaneHint) => void>>;
  const target = (cwd: string | null) => ({ cwd, showHint, ...opener });
  const row = [{ text: "  Local: http://localhost:5173/ ready" }]; // link at cols 10..31

  beforeEach(() => {
    vi.clearAllMocks();
    showHint = vi.fn();
  });

  it("opens a link on ⌘-mousedown with no prior hover to arm it", () => {
    const { term } = stubTermWithGrid(row, { cols: 40, rows: 1 });
    const { host, fire } = captureHost();
    registerTerminalLinks(term, host, target(null));

    // Fire straight at a link cell — no provideLinks/hover ran first, which is
    // exactly the streaming-pane case xterm's own activate can't handle.
    fire("mousedown", {
      metaKey: true,
      clientX: 140, // col 15, inside the URL
      clientY: 0,
      preventDefault: vi.fn(),
      stopPropagation: vi.fn(),
    });
    expect(opener.openUrl).toHaveBeenCalledWith("http://localhost:5173/");
  });

  it("opens from the link's left-edge cell that floor-mapping would miss", () => {
    const { term } = stubTermWithGrid(row, { cols: 40, rows: 1 });
    const { host, fire } = captureHost();
    registerTerminalLinks(term, host, target(null));

    // col 9 is one cell left of the link (starts at col 10) — the miss the pad
    // is there to forgive.
    fire("mousedown", metaDownAtCol(9));
    expect(opener.openUrl).toHaveBeenCalledWith("http://localhost:5173/");
  });

  it("ignores a plain (non-⌘) mousedown — selection is left alone", () => {
    const { term } = stubTermWithGrid(row, { cols: 40, rows: 1 });
    const { host, fire } = captureHost();
    registerTerminalLinks(term, host, target(null));

    fire("mousedown", { metaKey: false, clientX: 140, clientY: 0 });
    expect(opener.openUrl).not.toHaveBeenCalled();
  });

  it("does nothing on a ⌘-mousedown that isn't over a link", () => {
    const { term } = stubTermWithGrid(row, { cols: 40, rows: 1 });
    const { host, fire } = captureHost();
    registerTerminalLinks(term, host, target(null));

    fire("mousedown", metaDownAtCol(2)); // over the "  Local:" prefix
    expect(opener.openUrl).not.toHaveBeenCalled();
  });

  it("suppresses xterm's own activate for a gesture it already handled", () => {
    const { term, provider } = stubTermWithGrid(row, { cols: 40, rows: 1 });
    const { host, fire } = captureHost();
    registerTerminalLinks(term, host, target(null));

    fire("mousedown", metaDownAtCol(15));
    expect(opener.openUrl).toHaveBeenCalledTimes(1);
    // xterm's mouseup would call the same link's activate — it must not re-open.
    present(linksAt(provider(), 1), "the links at that position")[0].activate(click({ metaKey: true }), "");
    expect(opener.openUrl).toHaveBeenCalledTimes(1);
  });

  it("falls back to the provider's activate when the grid can't be measured", () => {
    // No .xterm-screen geometry (plain stubTerm) → cellFromEvent yields null.
    const { term, provider } = stubTerm(row, { cols: 40 });
    const { host, fire } = captureHost();
    registerTerminalLinks(term, host, target(null));

    fire("mousedown", metaDownAtCol(15));
    expect(opener.openUrl).not.toHaveBeenCalled(); // raw handler no-ops…
    present(linksAt(provider(), 1), "the links at that position")[0].activate(click({ metaKey: true }), "");
    expect(opener.openUrl).toHaveBeenCalledWith("http://localhost:5173/"); // …provider still works
  });

  it("removes its mousedown listener on dispose", () => {
    const { term } = stubTermWithGrid(row, { cols: 40, rows: 1 });
    const { host, count } = captureHost();
    const links = registerTerminalLinks(term, host, target(null));
    expect(count("mousedown")).toBe(1);
    links.dispose();
    expect(count("mousedown")).toBe(0);
  });
});

describe("openLink — a link found elsewhere, opened as the linker opens one", () => {
  let showHint: ReturnType<typeof vi.fn<(hint: PaneHint) => void>>;
  const target = (cwd: string | null) => ({ cwd, showHint, ...opener });

  beforeEach(() => {
    vi.clearAllMocks();
    showHint = vi.fn();
  });

  it("opens a URL as it is and a relative path against the surface's cwd", () => {
    openLink({ kind: "url", target: "https://a.b/c" }, { x: 1, y: 2 }, target("/wt"));
    openLink({ kind: "path", target: "src/a.ts" }, { x: 1, y: 2 }, target("/wt"));
    expect(opener.openUrl).toHaveBeenCalledWith("https://a.b/c");
    expect(opener.openPath).toHaveBeenCalledWith("/wt/src/a.ts");
  });

  it("opens a path where it leads, cutting no :line(:col) off it again", () => {
    openLink({ kind: "path", target: "notes:12" }, { x: 1, y: 2 }, target("/wt"));
    expect(opener.openPath).toHaveBeenCalledWith("/wt/notes:12");
  });

  it("says at the point clicked why an open failed", async () => {
    opener.openPath.mockRejectedValueOnce({ kind: "notFound", path: "/wt/gone.md" });
    openLink({ kind: "path", target: "gone.md" }, { x: 5, y: 6 }, target("/wt"));
    await flush();
    expect(showHint).toHaveBeenCalledWith({ text: "File not found: /wt/gone.md", x: 5, y: 6 });
  });

  it("has a plain click on a link say how to open it", () => {
    expect(linkHint({ x: 3, y: 4 })).toEqual({ text: "⌘-click to open", x: 3, y: 4 });
  });
});
