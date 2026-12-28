import { expect, it } from "vitest";
import { checkBuiltinTools } from "./check-builtin-tools.mjs";

it("reserves the core and every conditional command set without starting Tauri", async () => {
  const reserved = await checkBuiltinTools();
  expect(reserved).toEqual(expect.arrayContaining([
    "workspace.list", "task.get", "mail.send", "artifact.read",
  ]));
});
