import { beforeEach, describe, expect, it, vi } from "vitest";
import { linkHint, openErrorHint, openLink, resolvePath } from "./links";
import type { PaneHint } from "./PaneHint";

describe("resolvePath", () => {
  const cwd = "/Users/me/proj";

  it("returns an absolute path unchanged", () => {
    expect(resolvePath("/a/b/x.ts", cwd)).toBe("/a/b/x.ts");
  });

  it("resolves a relative path against the pane cwd", () => {
    expect(resolvePath("src/foo.ts", cwd)).toBe("/Users/me/proj/src/foo.ts");
  });

  it("leaves a ~ path for the backend to expand", () => {
    expect(resolvePath("~/notes.md", cwd)).toBe("~/notes.md");
  });

  it("tolerates a trailing slash on cwd", () => {
    expect(resolvePath("a/b.ts", "/c/")).toBe("/c/a/b.ts");
  });

  it("strips nothing: a :line(:col) is the link's, cut where it is found", () => {
    expect(resolvePath("notes:12", cwd)).toBe("/Users/me/proj/notes:12");
  });
});

describe("openErrorHint", () => {
  it("names the missing file on a notFound rejection", () => {
    expect(
      openErrorHint({ kind: "notFound", path: "/Users/me/gone.rs" }, "gone.rs"),
    ).toBe("File not found: /Users/me/gone.rs");
  });

  it("falls back to the clicked target on a generic failed rejection", () => {
    expect(openErrorHint({ kind: "failed", message: "os error" }, "/a/b")).toBe(
      "Couldn't open /a/b",
    );
  });

  it("handles open_url's plain-string rejection", () => {
    expect(openErrorHint("launch error", "https://x.dev")).toBe(
      "Couldn't open https://x.dev",
    );
  });

  it("does not trust a malformed notFound (no path) with the specific wording", () => {
    expect(openErrorHint({ kind: "notFound" }, "x.ts")).toBe(
      "Couldn't open x.ts",
    );
  });

  it("tolerates undefined/null rejections", () => {
    expect(openErrorHint(undefined, "x.ts")).toBe("Couldn't open x.ts");
    expect(openErrorHint(null, "x.ts")).toBe("Couldn't open x.ts");
  });
});

describe("openLink — a link the terminal found, opened where it leads", () => {
  // The open primitives are injected on the target, not imported: a test
  // hands in `vi.fn()`s directly, no ipc module to mock.
  const opener = {
    openUrl: vi.fn(async (_url: string) => {}),
    openPath: vi.fn(async (_path: string): Promise<void | { notice?: string }> => {}),
  };
  let showHint: ReturnType<typeof vi.fn<(hint: PaneHint) => void>>;
  const target = (cwd: string | null) => ({ cwd, showHint, ...opener });
  const flush = async () => {
    await Promise.resolve();
    await Promise.resolve();
  };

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

  it("shows an opener's notice at the click; a silent resolution shows nothing", async () => {
    opener.openPath.mockResolvedValueOnce({ notice: "Opened externally" });
    openLink({ kind: "path", target: "a.md" }, { x: 7, y: 8 }, target("/wt"));
    await flush();
    expect(showHint).toHaveBeenCalledWith({ text: "Opened externally", x: 7, y: 8 });
    showHint.mockClear();
    openLink({ kind: "path", target: "b.md" }, { x: 7, y: 8 }, target("/wt"));
    await flush();
    expect(showHint).not.toHaveBeenCalled();
  });

  it("has a plain click on a link say how to open it", () => {
    expect(linkHint({ x: 3, y: 4 })).toEqual({ text: "⌘-click to open", x: 3, y: 4 });
  });
});
