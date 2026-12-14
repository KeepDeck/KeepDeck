import { afterEach, expect, it, vi } from "vitest";
import { dirname } from "node:path";
import setup from "./build";

afterEach(() => vi.unstubAllEnvs());

it("hands Vitest the supplied executable and the stub program", () => {
  vi.stubEnv("KEEPDECK_HOST_BINARY", process.execPath);
  const provide = vi.fn();
  setup({ provide });
  expect(provide).toHaveBeenCalledWith("hostBinary", process.execPath);
  expect(provide).toHaveBeenCalledWith("stubAgent", expect.stringMatching(/stubAgent\.mjs$/));
});

it.each(["", dirname(process.execPath), new URL(import.meta.url).pathname])("fails closed on an invalid host path %j", (path) => {
  vi.stubEnv("KEEPDECK_HOST_BINARY", path);
  const provide = vi.fn();
  expect(() => setup({ provide })).toThrow();
  expect(provide).not.toHaveBeenCalled();
});
