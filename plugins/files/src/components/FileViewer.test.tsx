// @vitest-environment happy-dom
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FsFile, FsPreview } from "@keepdeck/plugin-api";
import { setRuntime, type FilesPorts } from "../runtime";
import { fsOf, inertPorts } from "../filesPorts.test-support";
import { FileViewer } from "./FileViewer";
import { present } from "@keepdeck/plugin-api/testing";
import { recordOf } from "@keepdeck/plugin-api/testing";
import { installTokenWorker, type TokenRequest } from "@keepdeck/code-kit/testing";

const TS_TEXT = 'const s = "hi" // note\n\nexport default s\n';

const fsFile = (path: string, text: string): FsFile => ({
  path,
  text,
  isBinary: false,
  size: text.length,
  truncated: false,
  readBytes: text.length,
});

function makeCtx(files: Record<string, FsFile>): FilesPorts {
  return inertPorts({
    services: {
      fs: fsOf({
        readDir: vi.fn(async () => []),
        readFile: vi.fn(async (path: string) => files[path]),
        watch: vi.fn(() => ({ ready: Promise.resolve(), dispose: () => {} })),
      }),
      opener: { openUrl: vi.fn(async () => {}), openPath: vi.fn(async () => {}) },
    },
    log: { info: vi.fn(), warn: vi.fn(), error: vi.fn() },
  });
}

const rowTexts = () =>
  [...document.querySelectorAll(".kd-code__text")].map((n) => n.textContent);

const styledSpans = () =>
  document.querySelectorAll(".kd-code__text span[style]");

/** Flush React until `ready`. A colored row is the token worker's microtask,
 * the client's promise, the hook's state and one render — a few flushes,
 * ten is room to spare; no clock is involved. */
async function settle(ready: () => boolean, flushes = 10) {
  for (let flush = 0; !ready(); flush++) {
    if (flush === flushes) throw new Error(`settle: condition never held in ${flushes} flushes`);
    await act(async () => {});
  }
}

describe("FileViewer", () => {
  let host: HTMLElement;
  let root: Root;
  // Colors are this viewer's input, not its subject: what a real grammar
  // makes of a text is code-kit's own suite.
  let asked: readonly TokenRequest[];
  let askedBefore: number;
  /** What this test asked to be colored. */
  const askedHere = () => asked.slice(askedBefore);

  const mount = async (path: string, files: Record<string, FsFile>, readImage?: FilesPorts["services"]["fs"]["readImage"]) => {
    const ctx = makeCtx(files);
    if (readImage) ctx.services.fs.readImage = readImage;
    setRuntime(ctx);
    const onClose = vi.fn();
    await act(async () => {
      root.render(
        createElement(FileViewer, { path, root: "/repo", onClose }),
      );
    });
    // Flush the readFile kicked off on mount.
    await act(async () => {});
    return onClose;
  };

  let restore: () => void;
  beforeEach(() => {
    installResizeObserver();
    restore = pinListViewport("peek__body", 400, 800, 20);
    asked = installTokenWorker();
    askedBefore = asked.length;
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    restore();
    setRuntime(null);
  });

  async function show(path: string, preview: NonNullable<FilesPorts["services"]["fs"]["preview"]>, serial = 1) {
    const ctx = makeCtx({});
    ctx.services.fs.preview = preview;
    setRuntime(ctx);
    const onClose = vi.fn();
    await act(async () => root.render(createElement(FileViewer, { path, serial, root: "/repo", onClose })));
    return { ...ctx, onClose };
  }

  const press = async (label: string) => {
    const target = Array.from(host.querySelectorAll("button")).find(button =>
      button.getAttribute("aria-label") === label || button.textContent === label);
    await act(async () => present(target, label).click());
  };

  it.each(["htm", "HTML"])("shows source first for %s and renders only the sandboxed host response", async ext => {
    const path = "/repo/page." + ext;
    const file = fsFile(path, "<html>source</html>");
    const render = vi.fn<FsPreview["render"]>()
      .mockResolvedValueOnce({ kind: "html", html: "<h1>safe</h1>" })
      .mockRejectedValueOnce("changed");
    await show(path, async () => ({ file, kind: "text", render }));
    expect(render).not.toHaveBeenCalled();
    expect(rowTexts()).toContain(file.text);
    await press("Preview");
    const frame = present(host.querySelector("iframe"), "HTML frame");
    expect(frame.getAttribute("sandbox")).toBe("");
    expect(frame.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(frame.srcdoc).toBe("<h1>safe</h1>");
    await press("Source");
    expect(host.querySelector("iframe")).toBeNull();
    await press("Preview");
    expect(host.querySelector('[role="alert"]')?.textContent).toContain("changed");
    await press("Source");
    expect(rowTexts()).toContain(file.text);
  });

  it("leaves Home and End with the mode controls and puts host controls on both sides of HTML", async () => {
    const path = "/repo/page.html";
    const file = fsFile(path, "<p>text</p>");
    const { onClose } = await show(path, async () => ({
      file, kind: "text", render: async () => ({ kind: "html" as const, html: "<p>text</p>" }),
    }));
    const body = present(host.querySelector<HTMLElement>(".peek__body"), "body");
    const radios = host.querySelectorAll<HTMLButtonElement>('[role="radio"]');
    const key = (node: HTMLElement, key: string) => act(() => {
      node.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
    });
    body.scrollTop = 90;
    radios[0].focus();
    key(radios[0], "Home");
    expect(body.scrollTop).toBe(90);
    key(radios[0], "End");
    key(radios[1], "End");
    expect(document.activeElement).toBe(radios[1]);
    expect(body.scrollTop).toBe(90);
    key(radios[1], "Home");
    expect(document.activeElement).toBe(radios[0]);
    expect(body.scrollTop).toBe(90);
    await press("Preview");
    const frame = present(host.querySelector("iframe"), "frame");
    const back = present(body.querySelector("button"), "return to source");
    expect([...body.querySelectorAll("iframe,button")]).toEqual([frame, back]);
    expect([body.tabIndex, frame.tabIndex, back.tabIndex]).toEqual([0, 0, 0]);
    back.focus();
    key(back, "Escape");
    body.focus();
    key(body, "Escape");
    expect(onClose).toHaveBeenCalledTimes(2);
    await act(async () => back.click());
    expect(host.querySelector("iframe")).toBeNull();
    expect(rowTexts()).toContain(file.text);
  });

  it("keeps a partial HTML document in source and never submits a render request", async () => {
    const path = "/repo/partial.html";
    const render = vi.fn();
    await show(path, async () => ({ file: { ...fsFile(path, "<h1>"), truncated: true }, kind: "text", render }));
    expect(host.querySelector('[aria-label="HTML view"]')).toBeNull();
    expect(host.textContent).toContain("truncated");
    expect(render).not.toHaveBeenCalled();
  });

  it.each<[number, number, boolean]>([
    [100, 100, false],
    [600, 100, true],
    [100, 500, true],
    [400, 400, false],
  ])("pans %d × %d at 150%% only when it overflows", async (width, height, pan) => {
    const path = "/repo/picture.png";
    const file = { ...fsFile(path, ""), text: null, isBinary: true };
    const observe = ResizeObserver.prototype.observe;
    const size = vi.spyOn(ResizeObserver.prototype, "observe");
    try {
      size.mockImplementation(function (this: ResizeObserver, node) {
        if (node.classList.contains("files__pixels")) {
          Object.defineProperties(node, { clientWidth: { value: 800 }, clientHeight: { value: 600 } });
        }
        observe.call(this, node);
      });
      await show(path, async () => ({
        file, kind: "image", render: async () => ({ kind: "image" as const, width, height, src: "data:image/png;base64,AAAA" }),
      }));
      await press("Zoom in");
      const box = present(host.querySelector(".files__pixels"), "image viewport");
      expect(box.getAttribute("data-pan")).toBe(String(pan));
      await press("Fit");
      expect(box.getAttribute("data-pan")).toBe("false");
    } finally {
      size.mockRestore();
    }
  });

  it("drops the old image on same-path reopen and clears the active image on close", async () => {
    const path = "/repo/unknown";
    const file = { ...fsFile(path, ""), text: null, isBinary: true };
    const image = { kind: "image" as const, width: 1200, height: 900, src: "data:image/png;base64,AAAA" };
    let finish!: () => void;
    const render = vi.fn<FsPreview["render"]>()
      .mockImplementationOnce(() => new Promise(resolve => {
        finish = () => resolve({ ...image, width: 10 });
      })).mockResolvedValueOnce(image);
    const open = async () => ({ file, kind: "image" as const, render });
    await show(path, open);
    await show(path, open, 2);
    expect(render.mock.calls[0][1]?.aborted).toBe(true);
    await act(async () => finish());
    await press("100%");
    const img = present(host.querySelector("img"), "raster");
    expect(img.style.width).toBe("1200px");
    await press("Zoom in");
    expect(img.style.width).toBe("1800px");
    await press("Fit");
    expect(host.querySelector('[aria-pressed="true"]')?.textContent).toBe("Fit");
    act(() => root.render(null));
    expect(render.mock.calls[1][1]?.aborted).toBe(true);
    expect(host.querySelector("img")).toBeNull();
  });

  it("does not fall back to a second read when the host refuses the file", async () => {
    const ctx = await show("/repo/private", async () => { throw "denied"; });
    expect(ctx.services.fs.readFile).not.toHaveBeenCalled();
    expect(host.querySelector('[role="alert"]')?.textContent).toContain("outside");
  });

  it("turns PDF pages without showing a stale page, scales and releases the pending read on close", async () => {
    const path = "/repo/manual";
    const file = { ...fsFile(path, ""), text: null, isBinary: true };
    const result = (page: number) => ({
      kind: "pdf" as const, src: "data:image/png;base64,AAAA", width: 400, height: 600, page, pages: 300,
    });
    let second!: () => void;
    const render = vi.fn<FsPreview["render"]>()
      .mockResolvedValueOnce(result(1))
      .mockImplementationOnce(() => new Promise(resolve => { second = () => resolve(result(2)); }))
      .mockResolvedValueOnce(result(3))
      .mockImplementationOnce(() => new Promise(() => {}));
    await show(path, async () => ({ file, kind: "pdf", render }));
    expect(render.mock.calls[0][0]).toEqual({ pdf: { page: 1, width: 800 } });
    expect(host.querySelector("img")?.alt).toBe("Page 1 of 300");
    await press("Next page");
    expect(host.querySelector("img")).toBeNull();
    await press("Next page");
    expect(render.mock.calls[1][1]?.aborted).toBe(true);
    await act(async () => second());
    expect(host.querySelector("img")?.alt).toBe("Page 3 of 300");
    await press("Zoom in");
    expect(host.querySelector("img")?.style.width).toBe("125%");
    await press("Fit width");
    expect(host.querySelector("img")?.style.width).toBe("100%");
    const input = present(host.querySelector("input"), "jump to page");
    input.value = "300";
    await act(async () => input.form?.requestSubmit());
    expect(render.mock.calls[3][0]).toEqual({ pdf: { page: 300, width: 800 } });
    expect(host.querySelector<HTMLButtonElement>('[aria-label="Next page"]')?.disabled).toBe(true);
    act(() => root.render(null));
    expect(render.mock.calls[3][1]?.aborted).toBe(true);
  });

  it("coalesces PDF resizes behind the pending renderer and uses the last width", async () => {
    const path = "/repo/book.pdf";
    const file = { ...fsFile(path, ""), isBinary: true, text: null };
    const first = { kind: "pdf" as const, src: "data:image/png;base64,AAAA", width: 400, height: 600, page: 1, pages: 2 };
    let finish!: () => void;
    const render = vi.fn<FsPreview["render"]>()
      .mockImplementationOnce(() => new Promise(resolve => { finish = () => resolve(first); }))
      .mockResolvedValueOnce(first)
      .mockRejectedValueOnce("tooLarge")
      .mockResolvedValueOnce(first);
    const observe = ResizeObserver.prototype.observe;
    let resize!: (width: number) => void;
    const observer = vi.spyOn(ResizeObserver.prototype, "observe").mockImplementation(function (this: ResizeObserver, node) {
      if (node.classList.contains("files__pdf")) {
        resize = width => {
          Object.defineProperty(node, "offsetWidth", { configurable: true, value: width });
          observe.call(this, node);
        };
      }
      observe.call(this, node);
    });
    vi.useFakeTimers();
    const tick = async () => act(async () => { await vi.advanceTimersByTimeAsync(150); });
    try {
      await show(path, async () => ({ file, kind: "pdf", render }));
      for (const width of [590, 600, 650, 700]) {
        await act(async () => resize(width));
      }
      await tick();
      expect(render).toHaveBeenCalledTimes(1);
      expect(render.mock.calls[0][1]?.aborted).toBe(false);
      await act(async () => finish());
      expect(render).toHaveBeenCalledTimes(2);
      expect(render.mock.calls[1][0]).toEqual({ pdf: { page: 1, width: 700 } });
      await press("Zoom in");
      await tick();
      expect(host.querySelector('[role="alert"]')).not.toBeNull();
      await press("Fit width");
      await tick();
      expect(render.mock.calls[3][0]).toEqual({ pdf: { page: 1, width: 700 } });
      expect(host.querySelector("img")?.alt).toBe("Page 1 of 2");
    } finally {
      observer.mockRestore();
      vi.useRealTimers();
    }
  });

  it.each(["busy", "tooLarge", "invalid"])("keeps PDF navigation and retries a %s page", async reason => {
    const path = "/repo/book.pdf";
    const file = { ...fsFile(path, ""), isBinary: true, text: null };
    const first = { kind: "pdf" as const, src: "data:image/png;base64,AAAA", width: 400, height: 600, page: 1, pages: 2 };
    const render = vi.fn<FsPreview["render"]>()
      .mockResolvedValueOnce(first)
      .mockRejectedValueOnce(reason)
      .mockResolvedValueOnce({ ...first, page: 2 })
      .mockResolvedValueOnce(first);
    const { onClose } = await show(path, async () => ({ file, kind: "pdf", render }));
    const input = present(host.querySelector("input"), "jump to page");
    input.focus();
    input.value = "2";
    await act(async () => input.form?.requestSubmit());
    const body = present(host.querySelector<HTMLElement>('[aria-label="PDF page"]'), "page");
    expect(document.activeElement).toBe(body);
    expect(host.querySelector('[role="alert"]')).not.toBeNull();
    expect(host.textContent).toContain("Fit width");
    expect(host.textContent).toContain("of 2");
    await press("Retry");
    expect(host.querySelector("img")?.alt).toBe("Page 2 of 2");
    expect(document.activeElement).toBe(body);
    await act(async () => {
      body.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }));
    });
    expect(host.querySelector("img")?.alt).toBe("Page 1 of 2");
    body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("keeps Escape in the PDF preview after leaving a failed page from Retry", async () => {
    const path = "/repo/book.pdf";
    const file = { ...fsFile(path, ""), isBinary: true, text: null };
    const first = { kind: "pdf" as const, src: "data:image/png;base64,AAAA", width: 400, height: 600, page: 1, pages: 2 };
    const render = vi.fn<FsPreview["render"]>()
      .mockResolvedValueOnce(first)
      .mockRejectedValueOnce("busy")
      .mockResolvedValueOnce(first);
    const { onClose } = await show(path, async () => ({ file, kind: "pdf", render }));
    await press("Next page");
    const retry = present(host.querySelector<HTMLButtonElement>('[role="alert"] button'), "Retry");
    retry.focus();
    const key = async (key: string) => act(async () => {
      document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
    });
    await key("ArrowRight");
    expect(document.activeElement).toBe(retry);
    await key("ArrowLeft");
    expect(host.querySelector("img")?.alt).toBe("Page 1 of 2");
    expect(document.activeElement).toBe(host.querySelector('[aria-label="PDF page"]'));
    await key("Escape");
    expect(onClose).toHaveBeenCalledOnce();
  });

  it.each(["ArrowLeft", "Escape"])("keeps %s working when a resize replaces the focused Retry", async pressed => {
    const path = "/repo/book.pdf";
    const file = { ...fsFile(path, ""), isBinary: true, text: null };
    const first = { kind: "pdf" as const, src: "data:image/png;base64,AAAA", width: 400, height: 600, page: 1, pages: 2 };
    const render = vi.fn<FsPreview["render"]>()
      .mockResolvedValueOnce(first)
      .mockRejectedValueOnce("busy")
      .mockResolvedValueOnce({ ...first, page: 2 })
      .mockResolvedValue(first);
    const observe = ResizeObserver.prototype.observe;
    let resize!: (width: number) => void;
    const observer = vi.spyOn(ResizeObserver.prototype, "observe").mockImplementation(function (this: ResizeObserver, node) {
      if (node.classList.contains("files__pdf")) {
        resize = width => {
          Object.defineProperty(node, "offsetWidth", { configurable: true, value: width });
          observe.call(this, node);
        };
      }
      observe.call(this, node);
    });
    vi.useFakeTimers();
    try {
      const { onClose } = await show(path, async () => ({ file, kind: "pdf", render }));
      await act(async () => resize(600));
      await press("Next page");
      present(host.querySelector<HTMLButtonElement>('[role="alert"] button'), "Retry").focus();
      await act(async () => resize(700));
      await act(async () => { await vi.advanceTimersByTimeAsync(150); });
      const body = host.querySelector('[aria-label="PDF page"]');
      expect(document.activeElement).toBe(body);
      await act(async () => {
        document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: pressed, bubbles: true, cancelable: true }));
      });
      if (pressed === "Escape") expect(onClose).toHaveBeenCalledOnce();
      else expect(host.querySelector("img")?.alt).toBe("Page 1 of 2");
    } finally {
      observer.mockRestore();
      vi.useRealTimers();
    }
  });

  it.each(["locked", "invalid"])("keeps a %s PDF outside the page renderer on failure", async failure => {
    const path = "/repo/book.pdf";
    const file = { ...fsFile(path, ""), isBinary: true, text: null };
    await show(path, async () => ({ file, kind: "pdf", render: async () => { throw failure; } }));
    expect(host.querySelector('[role="alert"]')?.textContent)
      .toContain(failure === "locked" ? "password" : "decoded");
    expect(host.querySelector("img,iframe,object,embed")).toBeNull();
    expect(host.querySelector('[aria-label="Open book.pdf in the default app"]')).not.toBeNull();
  });

  it("colors a known language's lines without changing their text", async () => {
    const path = "/repo/src/main.ts";
    await mount(path, { [path]: fsFile(path, TS_TEXT) });
    await settle(() => styledSpans().length > 0);

    expect(askedHere()).toEqual([{ text: TS_TEXT, lang: "typescript" }]);
    // Coloring must not change a single visible character: each row reads
    // exactly as the plain path would render it (empty line = one space).
    expect(rowTexts()).toEqual(
      TS_TEXT.split("\n").map((line) => line || " "),
    );
    // The gutter opts OUT of the peek's selection island, or a copied file
    // body arrives with line numbers welded into it.
    for (const cell of document.querySelectorAll(".kd-code__number")) {
      expect(cell.classList.contains("kd-inert")).toBe(true);
    }
    // And the runs it was handed render as runs, each in its own color —
    // which runs a grammar would draw is code-kit's to test.
    const firstRow = present(document.querySelector(".kd-code__row"), "the .kd-code__row element");
    const colors = new Set(
      [...firstRow.querySelectorAll<HTMLElement>("span[style]")].map(
        (span) => span.style.color,
      ),
    );
    expect(colors.size).toBeGreaterThan(1);
  });

  it("keeps an unknown language plain — no spans ever arrive", async () => {
    const path = "/repo/NOTES";
    await mount(path, { [path]: fsFile(path, "just words\nno grammar\n") });
    await settle(() => rowTexts().length > 0);

    // Not "no colors yet": nothing was asked to color it at all.
    expect(askedHere()).toEqual([]);
    expect(styledSpans().length).toBe(0);
    expect(rowTexts()[0]).toBe("just words");
  });

  const MD_TEXT = [
    "# Title",
    "",
    "Some [docs](https://example.com/docs) and [local](./other.md).",
    "",
    "```ts",
    "const x = 1",
    "```",
    "",
  ].join("\n");

  const toggleButton = () =>
    document.querySelector<HTMLButtonElement>(
      'button[aria-label="Toggle Markdown source view"]',
    );

  it("renders markdown as a document by default and toggles to raw source", async () => {
    const path = "/repo/README.md";
    await mount(path, { [path]: fsFile(path, MD_TEXT) });

    // Rendered: a real heading element, no line-numbered rows, no wrap toggle
    // (nothing to wrap in a document).
    expect(document.querySelector(".files__md h1")?.textContent).toBe("Title");
    expect(document.querySelector(".kd-code")).toBeNull();
    expect(
      document.querySelector('button[aria-label="Toggle line wrapping"]'),
    ).toBeNull();

    await act(async () => present(toggleButton(), "the toggleButton").click());

    // Raw: the exact line view every other text file gets.
    expect(document.querySelector(".files__md")).toBeNull();
    expect(rowTexts()[0]).toBe("# Title");
    expect(
      document.querySelector('button[aria-label="Toggle line wrapping"]'),
    ).not.toBeNull();

    await act(async () => present(toggleButton(), "the toggleButton").click());
    expect(document.querySelector(".files__md h1")?.textContent).toBe("Title");
  });

  it("routes find from the focused source toggle and closes only find from its buttons", async () => {
    const path = "/repo/README.md";
    const close = await mount(path, { [path]: fsFile(path, MD_TEXT) });
    const source = present(toggleButton(), "source toggle");
    source.focus();
    await act(async () => source.click());
    const key = (key: string, metaKey = false) => act(async () => {
      document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key, metaKey, bubbles: true }));
    });
    expect(document.activeElement).toBe(source);
    await key("f", true);
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Find in file");
    const next = present(host.querySelector<HTMLButtonElement>('[aria-label="Next match"]'), "next");
    next.focus();
    await act(async () => next.click());
    await key("Escape");
    expect(close).not.toHaveBeenCalled();
    expect(host.querySelector(".kd-code__find")).toBeNull();
    expect(document.activeElement).toBe(host.querySelector(".peek__body"));
    await key("Escape");
    expect(close).toHaveBeenCalledTimes(1);
  });

  it("colors fenced code inside the rendered document", async () => {
    const path = "/repo/README.md";
    await mount(path, { [path]: fsFile(path, MD_TEXT) });

    await settle(
      () => document.querySelectorAll(".files__md pre span[style]").length > 0,
    );
    // In the fence's own language, as the fence names it.
    expect(askedHere()).toEqual([{ text: "const x = 1", lang: "ts" }]);
    expect(
      document.querySelector(".files__md pre code")?.textContent,
    ).toContain("const x = 1");
  });

  const pixel = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

  it("uses the opened path and original sources for centered, inline and Markdown images", async () => {
    const path = "/repo/docs/README.md";
    const requested = "~/docs/README.md";
    const text = [
      '<div align="center">',
      '<img src="../icons/logo@2x.png" width="96" height="96" alt="Logo">',
      "# Heading",
      "<img src='docs/team.png' width='880' alt='Team > plans' />",
      "</div>",
      'See <img alt="Inline" src="./item.png"> and ![Plan](pic%20one.png).',
      '<div align=center><img src="diagram.png" alt="Diagram"></div>',
    ].join("\n\n");
    const read = vi.fn(async () => pixel);
    await mount(requested, { [requested]: fsFile(path, text) }, read);
    expect(read.mock.calls).toEqual(["../icons/logo@2x.png", "docs/team.png", "./item.png", "pic%20one.png", "diagram.png"]
      .map((source) => [path, source]));
    const centered = host.querySelector(".kd-md-center");
    expect(centered?.querySelector("h1")?.textContent).toBe("Heading");
    expect([...host.querySelectorAll(".kd-md-center img")].map((image) => image.getAttribute("alt")))
      .toEqual(["Logo", "Team > plans", "Diagram"]);
    expect(centered?.querySelector("img")?.getAttribute("height")).toBe("96");
    expect(centered?.querySelectorAll("img")[1]?.getAttribute("width")).toBe("880");
    expect([...host.querySelectorAll(".files__md img")].map((img) => img.getAttribute("src"))).toEqual(Array(5).fill(pixel));
  });

  it("does not turn code, active HTML or denied sources into image requests", async () => {
    const path = "/repo/guide.md";
    const example = '<img src="example.png">';
    const text = [
      "`" + example + "`", "    " + example,
      "```html\n" + example + "\n![code](code.png)\n```",
      '<img src="event.png" onerror="attack()">',
      '<img style="display:none" src="styled.png">',
      '<img src="https://example.invalid/track" alt="Tracker">',
      '![Private](file:///a) ![Other](//example.invalid/a) ![Missing](gone.png)',
      '![Bad](unsafe.png) ![Remote](https://example.invalid/picture.png)',
    ].join("\n\n");
    const read = vi.fn(async (_document: string, source: string) => {
      if (source === "gone.png") throw new Error("denied");
      return "https://example.invalid/redirect";
    });
    await mount(path, { [path]: fsFile(path, text) }, read);
    expect(read.mock.calls).toEqual([[path, "gone.png"], [path, "unsafe.png"]]);
    const preview = present(host.querySelector(".files__md"), "document");
    expect(preview.querySelectorAll("img")).toHaveLength(1);
    expect(preview.querySelector("img")?.getAttribute("src")).toBe("https://example.invalid/picture.png");
    for (const alt of ["Tracker", "Private", "Other", "Missing", "Bad"]) expect(preview.textContent).toContain(alt);
    await mount("/repo/b.md", { "/repo/b.md": fsFile("/repo/b.md", "![No service](a.png)") });
    expect(host.querySelector(".files__md img")).toBeNull();
    expect(host.textContent).toContain("No service");
  });

  it("shares reads, bounds concurrency and abandons queued work when the document changes", async () => {
    const a = "/repo/a.md";
    const b = "/repo/sub/b.md";
    let finish!: (data: string) => void;
    const pending = new Promise<string>((resolve) => { finish = resolve; });
    const read = vi.fn((path: string, _source: string) => path === a ? pending : Promise.resolve(pixel));
    const many = Array.from({ length: 60 }, (_, i) => "![" + i + "](" + i + ".png)").join(" ");
    await mount(a, { [a]: fsFile(a, "![repeat](0.png) " + many) }, read);
    const started = read.mock.calls.length;
    expect(started).toBeGreaterThan(0);
    expect(started).toBeLessThanOrEqual(4);
    expect(read.mock.calls.filter(([, source]) => source === "0.png")).toHaveLength(1);
    await mount(b, { [b]: fsFile(b, "![New](0.png)") }, read);
    await act(async () => finish("data:image/png;base64,OLD"));
    expect(read.mock.calls.slice(started)).toEqual([[b, "0.png"]]);
    expect(host.querySelector(".files__md img")?.getAttribute("src")).toBe(pixel);
  });

  it("keeps scripts and event handlers in the document inert", async () => {
    const path = "/repo/README.md";
    const hostile =
      '# Hi\n\n<script>window.pwned = true</script>\n<img src="x" onerror="window.pwned = true">\n';
    await mount(path, { [path]: fsFile(path, hostile) });

    expect(document.querySelector(".files__md script")).toBeNull();
    expect(document.querySelector(".files__md img")).toBeNull();
    expect(recordOf(window, "window")).not.toHaveProperty("pwned");
  });

  it("routes external links to the opener and keeps relative ones inert", async () => {
    const path = "/repo/README.md";
    const files = { [path]: fsFile(path, MD_TEXT) };
    setRuntime(null);
    const ctx = makeCtx(files);
    setRuntime(ctx);
    await act(async () => {
      root.render(
        createElement(FileViewer, { path, root: "/repo", onClose: vi.fn() }),
      );
    });
    await act(async () => {});

    const links = [...document.querySelectorAll<HTMLAnchorElement>(".files__md a")];
    const external = present(links.find((a) => a.textContent === "docs"), "the matching item");
    const relative = present(links.find((a) => a.textContent === "local"), "the matching item");
    const openUrl = vi.mocked(ctx.services.opener.openUrl);

    await act(async () => external.click());
    expect(openUrl).toHaveBeenCalledWith("https://example.com/docs");

    await act(async () => relative.click());
    expect(openUrl).toHaveBeenCalledTimes(1); // still only the external one
  });

  it("a second file opened over the first starts at the top", async () => {
    // FilesOverlay keeps ONE viewer across open requests, so a terminal link
    // followed while a preview is open swaps `path` on the mounted component
    // — the previous file's scroll offset is right there to be inherited.
    const files = {
      "/repo/a.ts": fsFile("/repo/a.ts", TS_TEXT),
      "/repo/b.ts": fsFile("/repo/b.ts", TS_TEXT),
    };
    await mount("/repo/a.ts", files);
    const body = present(host.querySelector<HTMLElement>(".peek__body"), "the .peek__body element");
    body.scrollTop = 720;
    body.scrollLeft = 90;

    await mount("/repo/b.ts", files);

    expect(host.querySelector(".peek__body")).toBe(body);
    expect(body.scrollTop).toBe(0);
    expect(body.scrollLeft).toBe(0);
  });

  it("the Markdown source is its own thing to read, from its own top", async () => {
    const path = "/repo/README.md";
    await mount(path, { [path]: fsFile(path, "# Title\n\nsome prose\n") });
    const body = present(host.querySelector<HTMLElement>(".peek__body"), "the .peek__body element");
    body.scrollTop = 500;

    await act(async () =>
      present(host
        .querySelector<HTMLElement>('[aria-label="Toggle Markdown source view"]'), "the [aria-label=\"Toggle Markdown source view\"] element")
        .click(),
    );

    // A document and its source share a path but not a single line, and the
    // rendered view is the shorter of the two — carrying the offset over
    // would have clamped it away and lost the place in both.
    expect(host.querySelector(".kd-code")).not.toBeNull();
    expect(host.querySelector(".peek__body")).toBe(body);
    expect(body.scrollTop).toBe(0);
  });

  it("toggling wrap holds the reader's line, not their pixel offset", async () => {
    const path = "/repo/wide.ts";
    const text = Array.from({ length: 40 }, (_, i) => `line ${i}`).join("\n");
    await mount(path, { [path]: fsFile(path, text) });
    const body = present(host.querySelector<HTMLElement>(".peek__body"), "the .peek__body element");
    act(() => {
      body.scrollTop = 100;
      body.dispatchEvent(new Event("scroll"));
    });
    await act(async () =>
      present(host.querySelector<HTMLElement>('[aria-label="Toggle line wrapping"]'), "wrap").click(),
    );
    expect(host.querySelector(".kd-code--wrap [data-line='5']")?.textContent).toBe("line 5");
    expect(body.scrollTop).toBe(100);
  });

  it("copies the original file from the focused peek even after scrolling and rewrapping", async () => {
    const path = "/repo/source";
    const text = "\talpha 🧭\r\n".repeat(200) + "last";
    await mount(path, { [path]: fsFile(path, text) });
    const body = present(host.querySelector<HTMLElement>(".peek__body"), "preview");
    expect(document.activeElement).toBe(body);
    act(() => {
      body.dispatchEvent(new KeyboardEvent("keydown", { key: "ф", code: "KeyA", metaKey: true, bubbles: true }));
      body.scrollTop = 1000;
      body.dispatchEvent(new Event("scroll"));
    });
    const wrap = present(host.querySelector<HTMLElement>('[aria-label="Toggle line wrapping"]'), "wrap");
    wrap.focus();
    await act(async () => wrap.click());
    expect(document.activeElement).toBe(wrap);
    expect(host.querySelector('[data-index="0"]')).toBeNull();
    const clipboardData = new DataTransfer();
    document.activeElement?.dispatchEvent(new ClipboardEvent("copy", { bubbles: true, cancelable: true, clipboardData }));
    expect(clipboardData.getData("text/plain")).toBe(text);
  });

  it("keeps truncation visible and never mounts text for a binary file", async () => {
    const path = "/repo/large";
    await mount(path, { [path]: { ...fsFile(path, "line\n".repeat(60_000)), truncated: true } });
    expect(rowTexts().length).toBeGreaterThan(0);
    expect(rowTexts().length).toBeLessThan(40);
    expect(host.textContent).toContain("Preview truncated");
    const binary = "/repo/data.bin";
    await mount(binary, { [binary]: { ...fsFile(binary, ""), isBinary: true, text: null } });
    expect(host.textContent).toContain("Binary file");
    expect(host.querySelector(".kd-code")).toBeNull();
    expect(host.textContent).not.toContain("Preview truncated");
  });
});
