import type { FsPreviewResult } from "@keepdeck/plugin-api";
import { useLayoutEffect, useRef, useState } from "react";

type ImagePreview = Extract<FsPreviewResult, { kind: "image" }>;
type Drag = { x: number; y: number; pointer: number };

export function ImageView({ image }: { image: ImagePreview }) {
  const box = useRef<HTMLDivElement>(null);
  const drag = useRef<Drag | null>(null);
  const [zoom, setZoom] = useState<number | null>(null);
  const [capacity, setCapacity] = useState(Infinity);
  const [failed, fail] = useState(false);
  const { width, height } = image;
  // Fit never upscales a small image. Panning starts only once the
  // magnified pixels actually extend beyond a viewport edge.
  const scale = zoom ?? Math.min(1, capacity);
  const canPan = scale > capacity;
  useLayoutEffect(() => {
    const node = box.current;
    if (!node) return;
    function resize() {
      if (node && node.clientWidth && node.clientHeight) {
        setCapacity(Math.min(node.clientWidth / width, node.clientHeight / height));
      }
    }
    const observer = new ResizeObserver(resize);
    observer.observe(node);
    resize();
    return () => observer.disconnect();
  }, [width, height, failed]);

  // Keep the part being inspected at the centre when zooming. In fit mode
  // both scroll offsets are clamped back to zero by the viewport.
  const centre = useRef<{ x: number; y: number } | null>(null);
  function magnify(next: number | null) {
    const node = box.current;
    if (!node || next === zoom) return;
    centre.current = {
      x: (node.scrollLeft + node.clientWidth / 2) / Math.max(node.clientWidth, width * scale),
      y: (node.scrollTop + node.clientHeight / 2) / Math.max(node.clientHeight, height * scale),
    };
    setZoom(next);
  }
  useLayoutEffect(() => {
    const node = box.current;
    const target = centre.current;
    if (!node || !target) return;
    centre.current = null;
    node.scrollLeft = Math.max(0, width * scale * target.x - node.clientWidth / 2);
    node.scrollTop = Math.max(0, height * scale * target.y - node.clientHeight / 2);
  }, [zoom, scale, width, height]);

  if (failed) return <p className="peek__note peek__note--bad" role="alert">Could not display this image.</p>;
  return <section className="files__image" aria-label="Image preview">
    <div className="files__zoom">
      <span>{width} × {height}</span>
      <button type="button" aria-pressed={zoom === null} onClick={() => magnify(null)}>Fit</button>
      <button type="button" aria-pressed={zoom === 1} onClick={() => magnify(1)}>100%</button>
      <button type="button" disabled={scale <= 1 / 64} aria-label="Zoom out"
        onClick={() => magnify(Math.max(scale / 1.5, 1 / 64))}>−</button>
      <output>{Math.round(scale * 100)}%</output>
      <button type="button" disabled={scale >= 8} aria-label="Zoom in"
        onClick={() => magnify(Math.min(scale * 1.5, 8))}>+</button>
    </div>
    <div className="files__pixels kd-inert" ref={box} tabIndex={0} role="region" aria-label="Pan image"
      data-pan={canPan}
      onPointerDown={event => {
        if (event.button !== 0 || !event.isPrimary || !canPan) return;
        const node = event.currentTarget;
        node.setPointerCapture(event.pointerId);
        drag.current = { x: node.scrollLeft + event.clientX, y: node.scrollTop + event.clientY, pointer: event.pointerId };
      }}
      onLostPointerCapture={() => { drag.current = null; }}
      onPointerMove={event => {
        const from = drag.current;
        if (canPan && from && from.pointer === event.pointerId) {
          event.currentTarget.scrollLeft = from.x - event.clientX;
          event.currentTarget.scrollTop = from.y - event.clientY;
        }
      }}>
      <img src={image.src} alt="Preview" draggable={false} onError={() => fail(true)}
        style={{ width: width * scale, height: height * scale }} />
    </div>
  </section>;
}
