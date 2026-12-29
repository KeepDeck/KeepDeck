// @vitest-environment happy-dom
import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { readManifest, type KeepDeckPlugin, type PluginFs } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import manifest from "../plugins/files/manifest.json";
import { startDeck } from "../src/testing/host/deck";
import { useHost } from "../src/testing/host/host";

describe("Files preview service", () => {
  const host = useHost();

  it("uses the same host raster for a file and a relative HTML image, and rejects a replaced source", async () => {
    const h = host();
    const parsed = readManifest(manifest);
    if (!parsed.ok) throw new Error(parsed.errors.join(", "));
    const ports: NonNullable<PluginFs["preview"]>[] = [];
    const probe: KeepDeckPlugin = {
      activate(ctx) { ports.push(present(ctx.services.fs.preview, "preview service")); },
    };
    const install = { source: "files", manifest: parsed.manifest, load: async () => probe };
    const d = await startDeck(h, {}, { plugins: [install] });
    try {
      await d.workspaceUp();
      await d.runtime.plugins.pluginHost.setEnabled(manifest.id, true);
      const open = present(ports[0], "built-in activation");
      const image = join(h.work, "icon.png");
      const path = join(h.work, "docs", "index.htm");
      mkdirSync(join(h.work, "docs"));
      copyFileSync("src-tauri/icons/32x32.png", image);
      writeFileSync(path, '<h1>Title</h1><img src="../icon.png"><script>untrusted()</script>');
      const doc = await open(path);
      expect(doc.file.text).toContain("untrusted()");
      const raster = await (await open(image)).render("image");
      expect(raster).toMatchObject({ kind: "image", width: 32, height: 32 });
      if (raster.kind !== "image") throw new Error("Missing image");
      const page = await doc.render("html");
      if (page.kind !== "html") throw new Error("Missing HTML");
      expect(raster.src).toMatch(/^data:image\/png;base64,[A-Za-z0-9+/]+={0,2}$/);
      const html = new DOMParser().parseFromString(page.html, "text/html");
      expect(html.querySelector("img")?.getAttribute("src")).toBe(raster.src);
      expect(page.html).not.toContain("untrusted()");
      writeFileSync(path, "<p>Other content</p>");
      await expect(doc.render("html")).rejects.toBe("changed");
      expect((await open(path)).file.text).toContain("Other content");
    } finally {
      d.dispose();
    }
  });
});
