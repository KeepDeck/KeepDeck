/// <reference types="vitest/config" />
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const root = (path: string): string => fileURLToPath(new URL(path, import.meta.url));

// keepdeck-vt's conformance generators: xterm 5.5's own code (and V8's
// Unicode properties) as the executable standard, each writing the fixture the
// crate's Rust tests read. Run apart from `pnpm test`: `pnpm test:vt`.
// The aliases resolve xterm's own module paths to its sources; its `const
// enum`s live in a declaration file esbuild cannot read, so their values come
// from a shim beside the generators.
export default defineConfig({
  resolve: {
    alias: [
      { find: /^common\/Types$/, replacement: root("crates/keepdeck-vt/conformance/xterm/types.ts") },
      { find: /^common\//, replacement: `${root("node_modules/@xterm/xterm/src/common")}/` },
      { find: /^browser\//, replacement: `${root("node_modules/@xterm/xterm/src/browser")}/` },
    ],
  },
  esbuild: {
    // CoreMouseService's and ThemeService's parameter decorators.
    tsconfigRaw: { compilerOptions: { experimentalDecorators: true } },
  },
  test: {
    environment: "node",
    include: ["crates/keepdeck-vt/conformance/**/*.test.ts"],
  },
});
