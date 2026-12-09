import { describe, it, expect, vi } from "vitest";
import {
  createPasteHandler,
  normalizeSelection,
  osc52Text,
  type ClipboardEventLike,
} from "./clipboard";

describe("normalizeSelection", () => {
  it("strips per-line trailing whitespace, keeping newlines and inner spacing", () => {
    expect(normalizeSelection("abc   \nde f\t\n")).toBe("abc\nde f\n");
  });

  it("leaves clean text untouched", () => {
    expect(normalizeSelection("hello world")).toBe("hello world");
  });

  it("is a no-op on the empty string", () => {
    expect(normalizeSelection("")).toBe("");
  });
});

describe("osc52Text", () => {
  // "0L/RgNC40LLQtdGC" = base64 of the UTF-8 bytes of "привет".
  it("decodes a write request's base64 payload as UTF-8", () => {
    expect(osc52Text("c;0L/RgNC40LLQtdGC")).toBe("привет");
  });

  it("ignores which selection the program targets", () => {
    expect(osc52Text(";aGk=")).toBe("hi");
    expect(osc52Text("ps0;aGk=")).toBe("hi");
  });

  it("refuses to answer a query request", () => {
    expect(osc52Text("c;?")).toBeNull();
  });

  it("yields nothing for empty or undecodable payloads", () => {
    expect(osc52Text("c;")).toBeNull();
    expect(osc52Text("c;!!not-base64!!")).toBeNull();
    // "//4=" = bytes FF FE — not valid UTF-8.
    expect(osc52Text("c;//4=")).toBeNull();
    expect(osc52Text("no-separator")).toBeNull();
  });
});

describe("createPasteHandler", () => {
  const pasteEvent = (): ClipboardEventLike & {
    preventDefault: ReturnType<typeof vi.fn>;
    stopImmediatePropagation: ReturnType<typeof vi.fn>;
  } => ({
    preventDefault: vi.fn(),
    stopImmediatePropagation: vi.fn(),
  });

  const noText = () => Promise.reject<string>(new Error("no text"));
  const noImage = () => Promise.resolve<string | null>(null);

  it("owns the event and pastes the clipboard text", async () => {
    const paste = vi.fn();
    const handler = createPasteHandler(
      () => Promise.resolve("привет"),
      noImage,
      paste,
    );
    const ev = pasteEvent();

    handler(ev);
    // WebKit's default insertion and xterm's own paste listener must both be
    // cancelled synchronously, before the async read resolves.
    expect(ev.preventDefault).toHaveBeenCalledOnce();
    expect(ev.stopImmediatePropagation).toHaveBeenCalledOnce();

    await vi.waitFor(() => expect(paste).toHaveBeenCalledWith("привет"));
  });

  it("prefers the text when the clipboard holds both text and an image", async () => {
    const paste = vi.fn();
    const readImage = vi.fn(() => Promise.resolve("/tmp/kd.png"));
    const handler = createPasteHandler(
      () => Promise.resolve("caption"),
      readImage,
      paste,
    );

    handler(pasteEvent());
    await vi.waitFor(() => expect(paste).toHaveBeenCalledWith("caption"));
    // The image must not even be read — no temp file for a text paste.
    expect(readImage).not.toHaveBeenCalled();
  });

  it("pastes the temp-image path when the clipboard holds an image but no text", async () => {
    const paste = vi.fn();
    const handler = createPasteHandler(
      noText,
      () => Promise.resolve("/tmp/keepdeck_clipboard_1.png"),
      paste,
    );
    const ev = pasteEvent();

    handler(ev);
    // Still owned synchronously — the image read is async too.
    expect(ev.preventDefault).toHaveBeenCalledOnce();
    expect(ev.stopImmediatePropagation).toHaveBeenCalledOnce();

    await vi.waitFor(() =>
      expect(paste).toHaveBeenCalledWith("/tmp/keepdeck_clipboard_1.png"),
    );
  });

  it("pastes nothing when the clipboard text is empty and there is no image", async () => {
    const paste = vi.fn();
    const handler = createPasteHandler(() => Promise.resolve(""), noImage, paste);

    handler(pasteEvent());
    await Promise.resolve();
    await Promise.resolve();
    expect(paste).not.toHaveBeenCalled();
  });

  it("pastes nothing when both reads fail (no text, image read rejects)", async () => {
    const paste = vi.fn();
    const handler = createPasteHandler(
      noText,
      () => Promise.reject(new Error("no image")),
      paste,
    );
    const ev = pasteEvent();

    handler(ev);
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    expect(paste).not.toHaveBeenCalled();
    // The event stays owned — a failed read must not fall back to WebKit.
    expect(ev.preventDefault).toHaveBeenCalledOnce();
  });
});
