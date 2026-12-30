import { describe, expect, it } from "vitest";
import { extractJson, plainText, runOpencode, tail } from "./exec";
import { fakeOpencode } from "./fakeOpencode.test-support";

/**
 * The scanner could not be reached without spawning something while it lived
 * inside the fork recipe. It is a reader for one text protocol and nothing
 * else, so these are the cases that protocol actually produces.
 */
describe("reading what opencode printed", () => {
  it("takes the payload out from under the line that rides ahead of it", () => {
    const text = 'Exporting session: ses_1\r\n{"info":{"id":"ses_1"}}';
    expect(extractJson(text)).toBe('{"info":{"id":"ses_1"}}');
  });

  /**
   * The reason it is a scanner and not a slice from the first `{` to the last
   * `}`: stdout is a TTY, so opencode may print after the payload as well as
   * before it.
   */
  it("stops at the payload's own closing brace, not the last one in the output", () => {
    const text = '{"a":1}\r\nDone {not json}\r\n';
    expect(extractJson(text)).toBe('{"a":1}');
  });

  it("is not fooled by braces inside strings", () => {
    const text = '{"title":"a } brace","n":1}';
    expect(extractJson(text)).toBe(text);
  });

  it("is not fooled by an escaped quote before one", () => {
    const text = '{"title":"say \\"}\\" once","n":1}';
    expect(extractJson(text)).toBe(text);
  });

  it("says so when there is no payload at all", () => {
    expect(() => extractJson("error: no such session\r\n")).toThrow(
      /no JSON payload/,
    );
  });

  /**
   * A truncated payload has to fail here rather than reach `JSON.parse` as a
   * shorter, still-parseable object — the import that followed would write a
   * conversation with its tail missing.
   */
  it("says so when the payload was cut off", () => {
    expect(() => extractJson('{"info":{"id":"ses_1"}')).toThrow(
      /truncated or unbalanced/,
    );
  });

  it("keeps the end of a failed command's output, which is where it says why", () => {
    expect(tail(`${"noise ".repeat(100)}fatal: nope`)).toMatch(/fatal: nope$/);
    expect(tail("  short  ")).toBe("short");
  });
});

describe("output as words", () => {
  it("drops the colour codes 1.x prints around `Error:`, and the PTY's carriage returns", () => {
    // As captured from 1.19.3 (isolated/v1193/export-missing).
    expect(plainText("\x1b[91m\x1b[1mError: \x1b[0mSession not found: ses_1\r\n")).toBe(
      "Error: Session not found: ses_1\n",
    );
  });
});

describe("a command held to a size", () => {
  const printing = (text: string) => fakeOpencode({ generation: 2, answer: () => ({ text, code: 0 }) });

  it("is stopped once it printed more, and gives no part of it", async () => {
    const { ports, kills } = printing("x".repeat(11));
    await expect(runOpencode(ports, ["api"], "/r", 1_000, 10)).rejects.toThrow("opencode api printed more than 10 bytes");
    expect(kills.count).toBe(1);
  });

  it("gives all it printed up to there", async () => {
    const { ports, kills } = printing("x".repeat(10));
    expect(await runOpencode(ports, ["api"], "/r", 1_000, 10)).toEqual({ text: "x".repeat(10), code: 0 });
    expect(kills.count).toBe(0);
  });
});
