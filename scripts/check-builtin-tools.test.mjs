import { expect, it } from "vitest";
import { checkBuiltinTools, checkLibraryCollisions } from "./check-builtin-tools.mjs";

it("reserves the core and every conditional command set without starting Tauri", async () => {
  const reserved = await checkBuiltinTools();
  expect(reserved).toEqual(expect.arrayContaining([
    "workspace.list", "task.get", "mail.send", "artifact.read",
  ]));
});

it.each(["library.call", "library.list", "library_call", "library_list"])(
  "rejects %s because OpenCode routes its key to the library",
  (name) => {
    expect(() => checkLibraryCollisions([name])).toThrow(/reserved by OpenCode/);
  },
);

it("keeps other commands with similar names available", () => {
  expect(() => checkLibraryCollisions(["library_lookup", "files_library_list"])).not.toThrow();
});
