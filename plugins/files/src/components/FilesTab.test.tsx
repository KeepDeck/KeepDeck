// @vitest-environment happy-dom
import { act, createElement, Fragment, StrictMode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { requestOpen, takeOpenRequest } from "../openRequests";
import type {
  FsEntry,
  FsFile,
  ViewInstance,
  VisibleView,
  WorkspaceSnapshot,
} from "@keepdeck/plugin-api";
import { setRuntime, type FilesPorts } from "../runtime";
import { fsOf, inertPorts } from "../filesPorts.test-support";
import { createFilesView } from "./FilesTab";
import { FilesOverlay } from "./FilesOverlay";
import {
  installResizeObserver,
  pinListViewport,
} from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { present } from "@keepdeck/plugin-api/testing";

/** The tree's windowed list, pinned (happy-dom lays nothing out): a
 * 220px box of 22px rows — ten rows in view. */
const TREE_PX = 220;
const TREE_ROW_PX = 22;

const workspace: WorkspaceSnapshot = {
  id: "ws-1",
  instance: "instance-1",
  name: "app",
  cwd: "/repo",
  panes: [],
  teams: [],
};

const dir = (name: string): FsEntry => ({
  name,
  path: `/repo/${name}`,
  kind: "dir",
});
const file = (name: string, size = 10): FsEntry => ({
  name,
  path: `/repo/${name}`,
  kind: "file",
  size,
});

/** A fake project fs keyed by path — enough to drive the tab end to end. */
function makeFs() {
  const dirs: Record<string, FsEntry[]> = {
    "/repo": [file("readme.md"), dir("src")],
    "/repo/src": [file("main.ts", 42)],
  };
  const files: Record<string, FsFile> = {
    "/repo/readme.md": {
      path: "/repo/readme.md",
      text: "# title\nsecond line",
      isBinary: false,
      size: 19,
      truncated: false,
      readBytes: 19,
    },
  };
  const watchers = new Map<string, Set<() => void>>();
  return {
    dirs, // exposed so a test can mutate a listing, then fireChange
    readDir: vi.fn(async (path: string) => dirs[path] ?? []),
    readFile: vi.fn(
      async (path: string): Promise<FsFile> =>
        files[path] ?? {
          path,
          text: "",
          isBinary: false,
          size: 0,
          truncated: false,
          readBytes: 0,
        },
    ),
    watch: vi.fn((path: string, onChange: () => void) => {
      let set = watchers.get(path);
      if (!set) {
        set = new Set();
        watchers.set(path, set);
      }
      set.add(onChange);
      return { ready: Promise.resolve(), dispose: () => void present(set, "the set").delete(onChange) };
    }),
    /** Simulate an OS change event for a watched directory. */
    fireChange: (path: string) => watchers.get(path)?.forEach((cb) => cb()),
    opener: { openUrl: vi.fn(async () => {}), openPath: vi.fn(async () => {}) },
  };
}

function makeCtx(fs: ReturnType<typeof makeFs>): FilesPorts {
  return inertPorts({
    services: {
      fs: fsOf({ readDir: fs.readDir, readFile: fs.readFile, watch: fs.watch }),
      opener: fs.opener,
    },
    log: { info: vi.fn(), warn: vi.fn(), error: vi.fn() },
  });
}

const treeNames = () =>
  [...document.querySelectorAll(".files__name")].map((n) => n.textContent);

const rowByName = (name: string) =>
  Array.from(document.querySelectorAll<HTMLElement>(".files__row")).find(
    (row) => row.querySelector(".files__name")?.textContent === name,
  );

/** The keyboard-focused row's name (the `--sel` highlight follows the cursor). */
const activeName = () =>
  document.querySelector(".files__row--sel .files__name")?.textContent ?? null;

/** Double-click a row — opening a file is a double-click gesture; a single
 * click only selects. */
const dblclick = (el: HTMLElement) =>
  el.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));

/** Fire an arrow key on the focusable tree container. */
const press = (key: string) =>
  act(() => {
    present(document
      .querySelector(".files__tree"), "the .files__tree element")
      .dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
  });

describe("FilesTab", () => {
  let fs: ReturnType<typeof makeFs>;
  let host: HTMLElement;
  let root: Root;
  const facts: VisibleView = { place: "panel", interactive: true, workspace, selectedPaneId: null, places: [{ id: "repo#1", cwd: "/repo" }] };
  let view: ViewInstance | undefined;

  function instance() {
    return view ??= createFilesView(facts, makeCtx(fs));
  }

  // The real composition: the tab (navigator) plus the resident overlay (the
  // peek's single consumer) — opens flow from one to the other over the bus.
  const mount = async () => {
    await act(async () => {
      root.render(
        createElement(
          Fragment,
          null,
          createElement(instance().Component),
          createElement(FilesOverlay, null),
        ),
      );
    });
    // Flush the root readDir kicked off on mount.
    await act(async () => {});
  };

  /** Fire the watcher under a virtual clock, then let its debounced read
   * finish in React. Wall time and machine load play no part in this step. */
  const refreshFromWatch = async (path: string) => {
    vi.useFakeTimers();
    try {
      await act(async () => {
        fs.fireChange(path);
        await vi.advanceTimersByTimeAsync(250);
      });
    } finally {
      vi.useRealTimers();
    }
  };

  let restoreViewport: () => void = () => {};
  beforeEach(() => {
    installResizeObserver();
    restoreViewport = pinListViewport("files__scroll", TREE_PX, 300, TREE_ROW_PX);
    vi.clearAllMocks();
    takeOpenRequest(); // a leftover parked request must not leak between tests
    fs = makeFs();
    setRuntime(makeCtx(fs));
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    view?.dispose();
    view = undefined;
    setRuntime(null);
    restoreViewport();
  });

  it("loads the workspace root and lists children directories-first", async () => {
    await mount();
    expect(fs.readDir).toHaveBeenCalledWith("/repo");
    expect(treeNames()).toEqual(["src", "readme.md"]);
  });

  it("lazily loads a directory's children only when it is expanded", async () => {
    await mount();
    expect(fs.readDir).not.toHaveBeenCalledWith("/repo/src");

    await act(async () => present(rowByName("src"), "the row named \"src\"").click());
    await act(async () => {});

    expect(fs.readDir).toHaveBeenCalledWith("/repo/src");
    expect(treeNames()).toEqual(["src", "main.ts", "readme.md"]);
  });

  it("auto-refreshes a watched directory when it changes on disk", async () => {
    await mount();
    expect(treeNames()).toEqual(["src", "readme.md"]);
    // The root is watched from the first load.
    expect(fs.watch).toHaveBeenCalledWith("/repo", expect.any(Function));

    // A new file lands on disk; the OS watcher fires for that directory.
    fs.dirs["/repo"] = [file("readme.md"), dir("src"), file("new.ts")];
    await refreshFromWatch("/repo");

    expect(treeNames()).toEqual(["src", "new.ts", "readme.md"]);
  });

  it("a single click only selects a file — no peek, no read", async () => {
    await mount();
    await act(async () => present(rowByName("readme.md"), "the row named \"readme.md\"").click());
    await act(async () => {});
    expect(document.querySelector(".peek")).toBeNull();
    expect(fs.readFile).not.toHaveBeenCalled();
    // The click did take the cursor, so keyboard flow continues from here.
    expect(activeName()).toBe("readme.md");
  });

  it("previews a file's text when it is opened", async () => {
    await mount();

    await act(async () => dblclick(present(rowByName("readme.md"), "the row named \"readme.md\"")));
    await act(async () => {});

    expect(fs.readFile).toHaveBeenCalledWith("/repo/readme.md");
    expect(document.querySelector(".peek__name")?.textContent).toBe(
      "readme.md",
    );
    expect(document.body.textContent).toContain("second line");
  });

  it("toggles line wrapping in the peek", async () => {
    await mount();
    // The wrap control belongs to the raw line view — readme.md opens as a
    // rendered document now — so exercise it on a code file.
    await act(async () => present(rowByName("src"), "the row named \"src\"").click());
    await act(async () => {});
    await act(async () => dblclick(present(rowByName("main.ts"), "the row named \"main.ts\"")));
    await act(async () => {});
    const wrapBtn = present(document.querySelector<HTMLButtonElement>(
      'button[aria-label="Toggle line wrapping"]',
    ), "the button[aria-label=\"Toggle line wrapping\"] element");
    expect(document.querySelector(".kd-code--wrap")).toBeNull();
    await act(async () => wrapBtn.click());
    expect(document.querySelector(".kd-code--wrap")).not.toBeNull();
  });

  it("closes the peek on a backdrop click", async () => {
    await mount();
    await act(async () => dblclick(present(rowByName("readme.md"), "the row named \"readme.md\"")));
    await act(async () => {});
    expect(document.querySelector(".peek")).not.toBeNull();
    await act(async () =>
      present(document.querySelector<HTMLElement>(".peek"), "the .peek element").click(),
    );
    expect(document.querySelector(".peek")).toBeNull();
  });

  it("tags tree rows with their path for dragging into a pane", async () => {
    await mount();
    expect(present(rowByName("readme.md"), "the row named \"readme.md\"").getAttribute("data-kd-drag-path")).toBe(
      "/repo/readme.md",
    );
    expect(present(rowByName("src"), "the row named \"src\"").getAttribute("data-kd-drag-path")).toBe("/repo/src");
  });

  it("opening a file does not read it as a directory", async () => {
    await mount();
    await act(async () => dblclick(present(rowByName("readme.md"), "the row named \"readme.md\"")));
    await act(async () => {});
    // Opening a file drives readFile, never readDir on that path.
    expect(fs.readFile).toHaveBeenCalledWith("/repo/readme.md");
    expect(fs.readDir).not.toHaveBeenCalledWith("/repo/readme.md");
  });

  it("moves the cursor down and up with the arrow keys", async () => {
    await mount();
    press("ArrowDown"); // no cursor yet → first row
    expect(activeName()).toBe("src");
    press("ArrowDown");
    expect(activeName()).toBe("readme.md");
    press("ArrowUp");
    expect(activeName()).toBe("src");
    // Arrows only move the cursor now — they never open a file.
    expect(fs.readFile).not.toHaveBeenCalled();
  });

  it("expands with Right, descends into the child, and returns to the parent with Left", async () => {
    await mount();
    press("ArrowDown"); // src
    press("ArrowRight"); // expand src
    await act(async () => {});
    expect(fs.readDir).toHaveBeenCalledWith("/repo/src");
    expect(activeName()).toBe("src"); // expand keeps the cursor put

    press("ArrowRight"); // step into main.ts
    expect(activeName()).toBe("main.ts");

    press("ArrowLeft"); // back to the parent
    expect(activeName()).toBe("src");

    press("ArrowLeft"); // collapse src
    expect(document.querySelector(".files__row[aria-expanded='false']")).not.toBeNull();
  });

  it("opens the focused file with Enter and closes the preview with Escape", async () => {
    await mount();
    press("ArrowDown"); // src
    press("ArrowDown"); // readme.md (a file)
    press("Enter"); // open it
    await act(async () => {});
    expect(fs.readFile).toHaveBeenCalledWith("/repo/readme.md");
    expect(document.querySelector(".peek__name")?.textContent).toBe(
      "readme.md",
    );

    // Escape from the detail drills back out to the tree.
    await act(async () => {
      present(document
        .querySelector(".peek"), "the .peek element")
        .dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(document.querySelector(".peek")).toBeNull();
    expect(document.querySelector(".files__scroll")).not.toBeNull();
  });

  it("Enter on a directory toggles it instead of opening a preview", async () => {
    await mount();
    press("ArrowDown"); // src (a directory)
    press("Enter"); // expand
    await act(async () => {});
    expect(fs.readDir).toHaveBeenCalledWith("/repo/src");
    expect(fs.readFile).not.toHaveBeenCalled();
    expect(document.querySelector(".peek")).toBeNull();
  });

  it("consumes an open request parked BEFORE mount (activation races the click)", async () => {
    requestOpen({ path: "/repo/readme.md" });
    await mount();
    await act(async () => {});
    expect(document.querySelector(".peek__name")?.textContent).toBe(
      "readme.md",
    );
    // A terminal-link open has no tree root: the breadcrumb shows the
    // ABSOLUTE path, not a fake root-relative remainder.
    expect(document.querySelector(".peek__path")?.textContent).toBe(
      "/repo/readme.md",
    );
    expect(document.body.textContent).toContain("second line");
  });

  it("binds a tree open to its workspace and retires the viewer before external opening", async () => {
    let live = true;
    let changed = () => {};
    const ctx = makeCtx(fs);
    const capture = vi.fn(() => ({
      current: () => live,
      subscribe(listener: () => void) {
        changed = listener;
        return () => { changed = () => {}; };
      },
    }));
    ctx.services.fs.previewScope = capture;
    view = createFilesView(facts, ctx);
    await mount();
    await act(async () => { dblclick(present(rowByName("readme.md"), "file row")); });
    expect(capture).toHaveBeenCalledWith("/repo/readme.md", { id: workspace.id, instance: workspace.instance });
    const external = present(document.querySelector<HTMLButtonElement>('[aria-label="Open readme.md in the default app"]'), "system opener");
    live = false;
    act(() => external.click());
    expect(fs.opener.openPath).not.toHaveBeenCalled();
    act(() => changed());
    expect(document.querySelector(".peek")).toBeNull();
    expect(document.body.textContent).not.toContain("second line");
  });

  it("opens a live request while already mounted", async () => {
    await mount();
    expect(document.querySelector(".peek")).toBeNull();
    await act(async () => requestOpen({ path: "/repo/readme.md" }));
    await act(async () => {});
    expect(document.querySelector(".peek")).not.toBeNull();
  });

  it("survives StrictMode's double-invoked effects — the parked request still opens", async () => {
    // The dev app renders under StrictMode: mount effects run twice. The
    // root-reset effect's SECOND run used to wipe the preview the consumer's
    // first run had just set — the dock reveal then "opened nothing".
    requestOpen({ path: "/repo/readme.md" });
    await act(async () => {
      root.render(
        createElement(
          StrictMode,
          null,
          createElement(instance().Component),
          createElement(FilesOverlay, null),
        ),
      );
    });
    await act(async () => {});
    expect(document.querySelector(".peek__name")?.textContent).toBe(
      "readme.md",
    );
  });
  describe("a long folder", () => {
    const many = Array.from({ length: 200 }, (_, i) => file(`f${String(i).padStart(3, "0")}.ts`));
    const list = () => present(document.querySelector<HTMLElement>(".files__scroll"), "the .files__scroll element");

    it("returns to the selected file and scroll anchor after transfer and two hidden visits", async () => {
      fs.dirs["/repo/src"] = [{ ...dir("nested"), path: "/repo/src/nested" }];
      fs.dirs["/repo/src/nested"] = [{ ...dir("lib"), path: "/repo/src/nested/lib" }];
      fs.dirs["/repo/src/nested/lib"] = many.map((item) => ({
        ...item, path: `/repo/src/nested/lib/${item.name}`,
      }));
      await mount();
      for (const name of ["src", "nested", "lib"]) {
        await act(async () => present(rowByName(name), name).click());
      }
      const top = 43 * TREE_ROW_PX + 5;
      await act(async () => {
        list().scrollTop = top;
        list().dispatchEvent(new Event("scroll"));
      });
      await act(async () => present(rowByName("f043.ts"), "the selected file").click());
      for (const place of ["window", "hidden", "hidden"] as const) {
        act(() => instance().update(place === "hidden" ? { place } : { ...facts, place }));
        if (place === "hidden") expect(document.querySelector(".files__scroll")).toBeNull();
        act(() => root.render(null));
        if (place === "hidden") instance().update(facts);
        await mount();
        expect(list().scrollTop).toBe(top);
        expect(activeName()).toBe("f043.ts");
      }
    });

    it("mounts only the rows in view", async () => {
      fs.dirs["/repo"] = many;
      await mount();
      const shown = treeNames();
      expect(shown[0]).toBe("f000.ts");
      expect(shown.length).toBeGreaterThan(5);
      expect(shown.length).toBeLessThan(40);
    });

    it("keeps the cursor in view as it moves past the edge", async () => {
      fs.dirs["/repo"] = many;
      await mount();
      for (let i = 0; i < 15; i++) press("ArrowDown");
      await act(async () => {});
      expect(activeName()).toBe("f014.ts");
      // Row 14 ends at 15 × 22 = 330px; a 220px box shows it at its foot.
      expect(list().scrollTop).toBe(15 * TREE_ROW_PX - TREE_PX);
    });

    it("pages the cursor by the rows in view, and Home/End reach the ends — the tree holds the keys", async () => {
      fs.dirs["/repo"] = many;
      await mount();
      press("ArrowDown");
      press("PageDown");
      await act(async () => {});
      // Ten rows in a 220px box of 22px rows.
      expect(activeName()).toBe("f010.ts");
      press("End");
      // The scroll event a browser sends after the reveal scrolls (happy-dom
      // sends none): the window follows the scroll from it.
      await act(async () => void list().dispatchEvent(new Event("scroll")));
      expect(activeName()).toBe("f199.ts");
      expect(list().scrollTop).toBe(200 * TREE_ROW_PX - TREE_PX);
      press("Home");
      await act(async () => void list().dispatchEvent(new Event("scroll")));
      expect(activeName()).toBe("f000.ts");
    });

    it("leaves a hand scroll where it is — the cursor is shown when it moves, not on every render", async () => {
      fs.dirs["/repo"] = many;
      await mount();
      press("ArrowDown");
      await act(async () => {
        list().scrollTop = 1000;
        list().dispatchEvent(new Event("scroll"));
      });
      // A re-render the cursor took no part in: a file lands on disk and
      // the listing reloads (past the watcher's 250ms debounce).
      fs.dirs["/repo"] = [...many, file("zzz.ts")];
      await refreshFromWatch("/repo");
      expect(fs.readDir).toHaveBeenCalledTimes(2);
      expect(list().scrollTop).toBe(1000);
    });
  });
});
