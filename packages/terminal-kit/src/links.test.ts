import { describe, expect, it } from "vitest";
import { detectLinks, linkTarget, openErrorHint, resolvePath } from "./links";

const kinds = (line: string) =>
  detectLinks(line).map((l) => `${l.kind}:${l.text}`);

describe("detectLinks — URLs", () => {
  it("detects an http(s) URL", () => {
    expect(kinds("see https://github.com/o/r/issues/1")).toEqual([
      "url:https://github.com/o/r/issues/1",
    ]);
  });

  it("trims trailing sentence punctuation from a URL", () => {
    const links = detectLinks("open https://example.com.");
    expect(links[0].text).toBe("https://example.com");
    expect(links[0].kind).toBe("url");
  });

  it("does not also match the URL's path as a file path", () => {
    expect(kinds("https://github.com/a/b.ts")).toEqual([
      "url:https://github.com/a/b.ts",
    ]);
  });
});

describe("detectLinks — paths", () => {
  it("detects an absolute path", () => {
    expect(kinds("at /Users/me/proj/main.rs done")).toEqual([
      "path:/Users/me/proj/main.rs",
    ]);
  });

  it("detects an absolute path without an extension", () => {
    expect(kinds("cd /usr/local/bin")).toEqual(["path:/usr/local/bin"]);
  });

  it("detects ./ ../ ~/ prefixed paths", () => {
    expect(kinds("./src/a.ts")).toEqual(["path:./src/a.ts"]);
    expect(kinds("../pkg/b.rs")).toEqual(["path:../pkg/b.rs"]);
    expect(kinds("~/notes/todo.md")).toEqual(["path:~/notes/todo.md"]);
  });

  it("detects a relative path with an extension", () => {
    expect(kinds("edit src/app/main.tsx now")).toEqual([
      "path:src/app/main.tsx",
    ]);
  });

  it("keeps a trailing :line:col in the match", () => {
    expect(kinds("error in src/foo.ts:42:7")).toEqual(["path:src/foo.ts:42:7"]);
    expect(kinds("/a/b/x.go:10")).toEqual(["path:/a/b/x.go:10"]);
  });

  it("ignores extension-less relative tokens like and/or, n/a", () => {
    expect(detectLinks("either and/or, n/a here")).toEqual([]);
  });

  it("finds several links on one line", () => {
    expect(kinds("see https://x.com and /tmp/log.txt")).toEqual([
      "url:https://x.com",
      "path:/tmp/log.txt",
    ]);
  });
});

describe("linkTarget", () => {
  it("leads a path to its file without its :line(:col)", () => {
    expect(linkTarget({ kind: "path", text: "/a/b/x.ts:9:2" })).toBe("/a/b/x.ts");
    expect(linkTarget({ kind: "path", text: "src/foo.ts:42" })).toBe("src/foo.ts");
  });

  it("leads a URL where it says", () => {
    expect(linkTarget({ kind: "url", text: "https://x.dev:8080" })).toBe("https://x.dev:8080");
  });
});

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
