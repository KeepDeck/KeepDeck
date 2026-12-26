// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { isOpenPickerTarget, isTypingTarget } from "./typingTarget";

describe("isOpenPickerTarget", () => {
  it("is an open picker's trigger, or inside what it opened — not a closed one's, nor a disclosure's", () => {
    const at = (html: string) => {
      document.body.innerHTML = html;
      return document.querySelector("b");
    };
    expect(isOpenPickerTarget(at("<button aria-haspopup='listbox' aria-expanded='true'><b>x</b></button>"))).toBe(true);
    expect(isOpenPickerTarget(at("<ul role='listbox'><li><b>x</b></li></ul>"))).toBe(true);
    expect(isOpenPickerTarget(at("<ul role='menu'><li><b>x</b></li></ul>"))).toBe(true);
    expect(isOpenPickerTarget(at("<button aria-haspopup='listbox' aria-expanded='false'><b>x</b></button>"))).toBe(false);
    expect(isOpenPickerTarget(at("<button aria-expanded='true'><b>x</b></button>"))).toBe(false);
    expect(isOpenPickerTarget(null)).toBe(false);
  });
});

describe("isTypingTarget", () => {
  it("is a field, an area, or inside an editable region — not a button, the page, or nothing", () => {
    const at = (html: string, selector: string) => {
      document.body.innerHTML = html;
      return document.querySelector(selector);
    };
    expect(isTypingTarget(at("<input>", "input"))).toBe(true);
    expect(isTypingTarget(at("<textarea></textarea>", "textarea"))).toBe(true);
    expect(isTypingTarget(at("<div contenteditable='true'><b>x</b></div>", "b"))).toBe(true);
    expect(isTypingTarget(at("<button>x</button>", "button"))).toBe(false);
    expect(isTypingTarget(document.body)).toBe(false);
    expect(isTypingTarget(null)).toBe(false);
  });
});
