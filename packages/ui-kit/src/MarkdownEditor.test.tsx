// @vitest-environment happy-dom
import { act, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, onTestFinished } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { Markdown } from "./Markdown";
import { MarkdownEditor } from "./MarkdownEditor";

function edit(initial: string) {
  function Draft() {
    const [value, setValue] = useState(initial);
    const field = useRef<HTMLTextAreaElement>(null);
    return <MarkdownEditor field={field} label="Reply" value={value} onChange={setValue}
      preview={<Markdown mode="message" text={value} onOpenUrl={() => {}} onCopyCode={async () => {}} />} />;
  }
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  onTestFinished(() => {
    act(() => root.unmount());
    host.remove();
  });
  act(() => root.render(<Draft />));
  const field = present(host.querySelector("textarea"), "reply");
  const click = (name: string) => {
    const button = present([...host.querySelectorAll("button")].find((item) => item.textContent === name), name);
    act(() => {
      button.focus();
      button.click();
    });
  };
  const key = (init: KeyboardEventInit) => {
    const event = new KeyboardEvent("keydown", { key: "e", metaKey: true, bubbles: true, cancelable: true, ...init });
    act(() => void field.dispatchEvent(event));
    return event.defaultPrevented;
  };
  return { host, field, click, key };
}

function typeInto(input: HTMLInputElement | HTMLTextAreaElement, value: string) {
  const proto = input instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  const setter = present(Object.getOwnPropertyDescriptor(proto, "value")?.set, "value setter");
  act(() => {
    setter.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

it.each(["click", "key"])("wraps multiline inline selections without an invalid language by %s", (how) => {
  const code = "one\n\ntwo";
  const { host, field, click, key } = edit(code);
  typeInto(present(host.querySelector("input"), "code language"), "bad name");
  expect(host.querySelector('[role="status"]')?.textContent).toContain("omit the language");
  field.setSelectionRange(0, code.length);
  if (how === "click") click("Inline code");
  else expect(key({})).toBe(true);
  expect(field.value).toBe("```\n" + code + "\n```");
  expect(field.value.slice(field.selectionStart, field.selectionEnd)).toBe(code);
});

it("keeps a long preview expanded while editing the same draft", () => {
  const draft = "line\n".repeat(205);
  const { host, field, click } = edit(draft);
  click("Preview");
  click("Show full message");
  typeInto(field, draft + "**changed**");
  expect(host.querySelector("strong")?.textContent).toBe("changed");
  click("Collapse message");
  expect(host.querySelector("strong")).toBeNull();
});

it.each(["`name`", "two``ticks", " a ", "   ", "🧭"])("previews the exact inline selection %j", (code) => {
  const { host, field, click } = edit("See " + code + " now");
  field.setSelectionRange(4, 4 + code.length, "backward");
  click("Inline code");
  expect(document.activeElement).toBe(field);
  expect(field.selectionDirection).toBe("backward");
  expect(field.value.slice(field.selectionStart, field.selectionEnd)).toBe(code);
  const draft = field.value;
  click("Preview");
  expect(host.querySelector("p")?.textContent).toBe("See " + code + " now");
  expect(host.querySelector("code")?.textContent).toBe(code);
  click("Preview");
  expect(host.querySelector("p")).toBeNull();
  expect(field.value).toBe(draft);
  expect(field.value.slice(field.selectionStart, field.selectionEnd)).toBe(code);
});

it("keeps blank lines and nested fences intact between surrounding paragraphs", () => {
  const code = "\n\n```ts\nfind([\"ATLAS\"], \"atlas\")\n```\n\n";
  const { host, field, click, key } = edit("Before" + code + "After");
  field.setSelectionRange(6, 6 + code.length);
  expect(key({ shiftKey: true })).toBe(true);
  expect(field.value).toBe("Before\n````\n" + code + "\n````\nAfter");
  click("Preview");
  expect(host.querySelector("pre code")?.textContent).toBe(code);
  expect([...host.querySelectorAll("p")].map((p) => p.textContent)).toEqual(["Before", "After"]);
});

it("ignores composition and key repeats and leaves the caret inside an empty span", () => {
  const { field, key } = edit("中文");
  field.setSelectionRange(1, 1);
  expect(key({ isComposing: true })).toBe(false);
  expect(key({ keyCode: 229 })).toBe(false);
  expect(key({ key: "Dead" })).toBe(false);
  expect(key({ repeat: true })).toBe(true);
  expect(field.value).toBe("中文");
  expect(key({})).toBe(true);
  expect(field.value).toBe("中``文");
  expect([field.selectionStart, field.selectionEnd]).toEqual([2, 2]);
});

it("inserts an empty fence at a line boundary without duplicating context lines", () => {
  const { field, click } = edit("before\nafter");
  field.setSelectionRange(7, 7);
  click("Code block");
  expect(field.value).toBe("before\n```\n\n```\nafter");
  expect([field.selectionStart, field.selectionEnd]).toEqual([11, 11]);
});
