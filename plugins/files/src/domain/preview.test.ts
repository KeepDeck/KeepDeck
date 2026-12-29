import { expect, it, vi } from "vitest";
import type { FsPreview } from "@keepdeck/plugin-api";
import { viewerFor } from "./preview";

it("offers HTML preview independently of the source grammar only for complete text", () => {
  for (const path of ["/repo/Dockerfile.html", "/repo/.htm", "/repo/PAGE.HTM"]) {
    const file = { path, text: "", size: 0, readBytes: 0, isBinary: false, truncated: false };
    const doc: FsPreview = { kind: "text", file, render: vi.fn() };
    expect(viewerFor(path, doc)).toBe("html");
    expect(viewerFor(path, { ...doc, kind: "binary" })).toBe("binary");
    expect(viewerFor(path, { ...doc, file: { ...file, truncated: true } })).toBe("source");
  }
});
