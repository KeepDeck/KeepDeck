import { expect, it } from "vitest";
import { sentence } from "./sentence";

it("gives words a capital first, and leaves the rest and nothing as they are", () => {
  expect(sentence("still blocked by task-1231")).toBe("Still blocked by task-1231");
  expect(sentence("MCP servers")).toBe("MCP servers");
  expect(sentence("")).toBe("");
});
