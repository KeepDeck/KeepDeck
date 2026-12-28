import { describe, expect, it, vi } from "vitest";
import { tokenize, warm } from "./engine";
import { indexSource } from "./source";
import { readLine } from "./packed";
import { present } from "@keepdeck/plugin-api/testing";

async function highlighted(text: string, lang: string) {
  const packed = present(await tokenize(text, lang), "the packed highlighting");
  const starts = indexSource(text);
  return Array.from(starts, (_, index) => readLine(text, packed, index, starts));
}

describe("the engine's tokenize", () => {
  it.each(["ts", "tsx", "rs", "js"])("preserves source lines through %s", async (lang) => {
    const text = '// 🧭\r\n\r\n/* π\nβ */ let x = "é";\r\n// lone\rCR\n';
    const lines = await highlighted(text, lang);
    expect(lines.map((line) => line.map((run) => run.text).join(""))).toEqual(text.split(/\r?\n/));
    expect(lines[0][0]).toMatchObject({ color: "#7F848E", italic: true });
    expect(await highlighted("", lang)).toEqual([[]]);
  });

  it("keeps the JSX comment distinct from the expression that follows it", async () => {
    const [line] = await highlighted('const C = () => <b>{/* note */}{42}</b>', "tsx");
    expect(line.find((run) => run.text.includes("note"))).toMatchObject({ color: "#7F848E", italic: true });
    expect(line.find((run) => run.text === "42")?.color).toBe("#D19A66");
  });

  it("updates unchanged lines when an edit changes the enclosing syntax", async () => {
    const prefix = "const a = 1;\r\n".repeat(150);
    const suffix = "const b = 2;\r\n".repeat(150);
    const plain = prefix + "/* 🧭 */\r\n" + suffix;
    const before = await highlighted(plain, "typescript");
    const edited = await highlighted(prefix + "/* 🧭\r\n" + suffix, "ts");
    expect(before[230][0].color).toBe("#C678DD");
    expect(edited[230][0]).toMatchObject({ color: "#7F848E", italic: true });
    expect(await highlighted(plain, "typescript")).toEqual(before);
  });

  it.each(["typescript", "tsx", "rust"])("can still color the next %s file after deep nesting", async (lang) => {
    const text = "(\n".repeat(6000) + "0" + "\n)".repeat(6000);
    const result = await tokenize(text, lang);
    // Stack limits differ across JS engines. Either plain or complete is safe.
    if (result) expect(readLine(text, result, 6000, indexSource(text)).map((run) => run.text).join("")).toBe("0");
    const [next] = await highlighted('let x = "hi";', lang);
    expect(next.find((run) => run.text.includes("hi"))?.color).toBe("#98C379");
  });

  it("returns null for a language the kit did not load", async () => {
    expect(await tokenize("whatever", "brainfuck")).toBeNull();
  });

  it.each(["json", "jsonc"])("leaves deep %s plain and colors the following file", async (lang) => {
    // Every line fits the line limit even at depth 2,000.
    const deep = "[\n".repeat(2000) + "0" + "\n]".repeat(2000);
    expect(await tokenize(deep, lang)).toBeNull();
    const [next] = await highlighted('{"ok":true}', lang);
    expect(next.find((run) => run.text === "true")?.color).toBeDefined();
  });

  it("counts open containers across lines and ignores escaped strings and JSONC comments", async () => {
    const brackets = "[{".repeat(100);
    const value = JSON.stringify('a"//\\' + brackets + "/*\\");
    const prefix = '/* "\n' + brackets + ' */\r\n// "' + brackets + "\r\n";
    const nested = '{"a":['.repeat(64) + value + "]}".repeat(64);
    expect(await tokenize(prefix + nested, "jsonc")).not.toBeNull();
    expect(await tokenize(prefix + "[" + nested + "]", "jsonc")).toBeNull();
    expect(await tokenize("[" + "[],".repeat(300) + "0]", "json")).not.toBeNull();
    expect(await tokenize("[}".repeat(129), "json")).toBeNull();
  });

  it("keeps the depth guard specific to JSON grammars", async () => {
    expect(await tokenize("# " + "[".repeat(200), "py")).not.toBeNull();
  });

  it("accepts grammar aliases — what a Markdown fence names", async () => {
    // "bash" aliases shellscript, "ts" aliases typescript; fences say these.
    expect(await tokenize("echo hi", "bash")).not.toBeNull();
    expect(await tokenize("const x = 1", "ts")).not.toBeNull();
    expect(await tokenize("x = 1", "py")).not.toBeNull();
  });

  it("never stops a slow line part-way and carries its comment state on", async () => {
    // A line that overruns a time limit comes back with the rule stack it
    // stopped in. Stopped just past a comment's opener, everything after it
    // read as comment — on a cold grammar in the webview, the first line took
    // longer than Shiki's default 500 ms. The clock here says every line took
    // 600 ms.
    const text = "/** One-line doc. */\nexport const answer = 1;\n/** Next doc. */\nexport const after = 2;";
    const plain = await highlighted(text, "javascript");
    let calls = 0;
    const clock = vi.spyOn(Date, "now").mockImplementation(() => (calls++ < 2 ? 0 : 600));
    try {
      const slow = await highlighted(text, "javascript");
      expect(slow).toEqual(plain);
    } finally {
      clock.mockRestore();
    }
    // The code lines are code: the keyword is not the comment's color.
    const comment = plain[0][0].color;
    expect(plain[1].find((run) => run.text === "export")?.color).not.toBe(comment);
  });

  it("carries a block comment opened on one line onto the next, and ends it at its closer", async () => {
    // A line's colors depend on the lines before it in the same text — what
    // the token stand-in (testing.ts) models, and what a caller choosing
    // which lines make one document is tested against.
    const lines = await highlighted("/* opened\nstill open */ const after = 1;", "typescript");
    const comment = lines[0].find((run) => run.text.includes("opened"))?.color;
    expect(comment).toBeDefined();
    expect(lines[1].find((run) => run.text.includes("still"))?.color).toBe(comment);
    expect(lines[1].find((run) => run.text === "const")?.color).not.toBe(comment);
  });
});

describe("the engine's warm", () => {
  it("compiles a loaded grammar and passes over what the kit didn't load", async () => {
    await expect(warm(null)).resolves.toBeUndefined();
    await expect(warm("ini")).resolves.toBeUndefined();
    await expect(warm("brainfuck")).resolves.toBeUndefined();
  });
});
