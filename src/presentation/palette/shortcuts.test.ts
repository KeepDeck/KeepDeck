import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it, vi } from "vitest";
import { modes } from "./session";
import { paletteBindings } from "./shortcuts";
import { sections } from "./view";

it("keeps every section's commands clear of the session and native menu accelerators", () => {
  const menu = readFileSync(join(__dirname, "../../../src-tauri/src/menu.rs"), "utf8");
  const accelerators = [...menu.matchAll(/\.accelerator\("([^"]+)"\)/g)].map(([, keys]) => {
    const parts = keys.split("+");
    const key = parts.pop();
    const modifiers = parts.map((name) => name === "CmdOrCtrl" ? "Meta" : name).sort();
    return [...modifiers, key === "," ? "Comma" : "Key" + key].join("+");
  });
  expect(accelerators.length).toBeGreaterThan(0);
  for (const mode of modes) {
    for (const hidden of [true, false]) {
      const local = sections[mode].actions(hidden, vi.fn());
      const { conflicts } = paletteBindings({ previous: vi.fn(), next: vi.fn(), close: vi.fn(), cycle: vi.fn(), local }, 1, false, false);
      expect(conflicts, mode).toEqual([]);
      for (const { id, chord } of local) {
        expect(accelerators, id).not.toContain(chord.replace("Shift+Meta+", "Meta+Shift+"));
      }
    }
  }
});
