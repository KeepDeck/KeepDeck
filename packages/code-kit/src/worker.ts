/**
 * The highlight worker's entry: `serve` (serve.ts) on the worker's port.
 * Built inline into the plugin's bundle (`?worker&inline` in highlighter.ts),
 * so it carries its own parsers and needs nothing from the host.
 */
import { serve } from "./serve";

self.addEventListener("message", (event: MessageEvent<unknown>) => {
  serve(event.data, (message) => {
    const lines = "lines" in message ? message.lines : null;
    const transfer = lines ? [lines.rows.buffer, lines.runs.buffer] : [];
    self.postMessage(message, { transfer });
  });
});
