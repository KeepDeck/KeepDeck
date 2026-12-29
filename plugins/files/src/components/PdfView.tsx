import type { FsPreview, FsPreviewResult } from "@keepdeck/plugin-api";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { previewError } from "./useDocument";

type Page = Extract<FsPreviewResult, { kind: "pdf" }>;
type View = { page: number; pages?: number; image?: Page; error?: string };

function PageNumber({ page, pages, jump }: {
  page: number; pages: number; jump(page: number): void;
}) {
  return <form className="files__page" onSubmit={event => {
    event.preventDefault();
    const input = event.currentTarget.elements.namedItem("page");
    if (input instanceof HTMLInputElement && input.checkValidity()) jump(input.valueAsNumber);
  }}>
    <input key={page} name="page" type="number" defaultValue={page} min={1} max={pages}
      aria-label="Page number" required onFocus={event => event.currentTarget.select()} />
    <span>of {pages}</span>
  </form>;
}

export function PdfView({ document }: { document: FsPreview }) {
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState<View>({ page: 1 });
  const [attempt, retry] = useState(0);
  const [zoom, setZoom] = useState(100);
  const [width, setWidth] = useState(0);
  const { page, pages, image, error } = view;

  useLayoutEffect(() => {
    const node = box.current;
    if (!node) return;
    const observer = new ResizeObserver(() => {
      // Measure the border box. Scrollbars appearing after a render must
      // not trigger another render when the page fills the available width.
      if (node.offsetWidth) setWidth(node.offsetWidth);
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, []);
  const pixels = width && Math.max(128, Math.min(4096, Math.ceil(width * zoom / 100 * window.devicePixelRatio)));

  useLayoutEffect(() => {
    if (box.current) {
      box.current.scrollLeft = 0;
      box.current.scrollTop = 0;
    }
  }, [page]);
  useEffect(() => {
    if (!pixels) return;
    // Keep a visible page while its sharper replacement is being rendered.
    // Page turns drop the old raster and read immediately. A resize burst
    // should only send the last requested size to the native renderer.
    const controller = new AbortController();
    const { signal } = controller;
    const failed = (reason: unknown) => {
      if (!signal.aborted) setView(current => ({ page, pages: current.pages, error: previewError(reason) }));
    };
    const render = () => {
      void document.render({ pdf: { page, width: pixels } }, signal).then(result => {
        if (signal.aborted) return;
        if (result.kind !== "pdf" || result.page !== page || result.pages < page) {
          failed("invalid");
          return;
        }
        setView({ page, pages: result.pages, image: result });
      }, failed);
    };
    const timer = box.current?.querySelector("img") ? window.setTimeout(render, 150) : undefined;
    if (timer === undefined) render();
    return () => {
      if (timer !== undefined) window.clearTimeout(timer);
      controller.abort();
    };
  }, [document, page, pixels, attempt]);

  function jump(next: number) {
    if (pages && next >= 1 && next <= pages && page !== next) setView({ page: next, pages });
  }
  return <section className="files__image" aria-label="PDF preview">
    {pages && <div className="files__zoom">
      <button type="button" aria-label="Previous page" disabled={page <= 1} onClick={() => jump(page - 1)}>‹</button>
      <PageNumber page={page} pages={pages} jump={next => {
        box.current?.focus({ preventScroll: true });
        jump(next);
      }} />
      <button type="button" aria-label="Next page" disabled={page >= pages} onClick={() => jump(page + 1)}>›</button>
      <button type="button" aria-pressed={zoom === 100} onClick={() => setZoom(100)}>Fit width</button>
      <button type="button" aria-label="Zoom out" disabled={zoom <= 25} onClick={() => setZoom(zoom - 25)}>−</button>
      <output>{zoom}%</output>
      <button type="button" aria-label="Zoom in" disabled={zoom >= 400} onClick={() => setZoom(zoom + 25)}>+</button>
    </div>}
    <div className="files__pdf" ref={box} tabIndex={0} role="region" aria-label="PDF page"
      onKeyDown={event => {
        if (event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
        if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
          event.preventDefault();
          jump(page + (event.key === "ArrowRight" ? 1 : -1));
        }
      }}>
      {image ? <img src={image.src} alt={`Page ${page} of ${pages}`}
        style={{ width: zoom + "%" }} draggable={false}
        onError={() => setView({ page, pages, error: previewError("invalid") })} /> :
        <p className="peek__note" role={error ? "alert" : "status"}>
          {error ?? `Loading page ${page}…`}
          {" "}{error && <button type="button" className="kd-btn kd-btn--secondary kd-btn--sm" onClick={() => {
            box.current?.focus({ preventScroll: true });
            setView({ page, pages });
            retry(n => n + 1);
          }}>Retry</button>}
        </p>}
    </div>
  </section>;
}
