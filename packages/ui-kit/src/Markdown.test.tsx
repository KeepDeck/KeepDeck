// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { Markdown, type MarkdownProps } from "./Markdown";

describe("Markdown", () => {
  let root: Root;
  let host: HTMLElement;
  const onOpenUrl = vi.fn();

  beforeEach(() => {
    onOpenUrl.mockClear();
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const render = (text: string, props: Partial<MarkdownProps> = {}) =>
    act(() => root.render(createElement(Markdown, { text, onOpenUrl, ...props })));
  const click = (link: Element) => {
    const event = new MouseEvent("click", { bubbles: true, cancelable: true });
    act(() => void link.dispatchEvent(event));
    return event;
  };

  it("shows raw HTML as the text it is", () => {
    render("A `Vec` of <b>bold</b>\n\n<script>alert(1)</script>\n\n<img src=x onerror=alert(1)>");
    expect(host.querySelector("b, script, img")).toBeNull();
    expect(host.textContent).toContain("<b>bold</b>");
    expect(host.textContent).toContain("<script>alert(1)</script>");
  });

  it("hands over an http(s) link and leaves every other one dead, none navigating the page", () => {
    render("[web](https://a.dev/x) [**deep**](http://b.dev) [js](javascript:alert(1)) [file](file:///etc/passwd) [mail](mailto:a@b.dev) [near](./other.md) [part](#part)");
    const links = [...host.querySelectorAll("a")];
    expect(links).toHaveLength(7);
    for (const link of links) expect(click(link.querySelector("strong") ?? link).defaultPrevented).toBe(true);
    expect(onOpenUrl.mock.calls).toEqual([["https://a.dev/x"], ["http://b.dev"]]);
  });

  it.each([
    ["the middle button opens a link as a click does", 1, [["https://a.dev"]]],
    ["the right button opens nothing", 2, []],
  ])("%s, and the page stays where it is", (_, button, opened) => {
    render("[web](https://a.dev) [near](./other.md)");
    for (const link of host.querySelectorAll("a")) {
      const press = new MouseEvent("auxclick", { bubbles: true, cancelable: true, button });
      act(() => void link.dispatchEvent(press));
      expect(press.defaultPrevented).toBe(true);
    }
    expect(onOpenUrl.mock.calls).toEqual(opened);
  });

  it("holds an override's link to the same rule", () => {
    render("![plan](https://a.dev/plan.png)", { components: { img: ({ src, alt }) => createElement("a", { href: src }, alt) } });
    expect(click(present(host.querySelector("a"), "the image's link")).defaultPrevented).toBe(true);
    expect(onOpenUrl).toHaveBeenCalledWith("https://a.dev/plan.png");
  });

  it("opens message images only on request and keeps a linked badge inside its one outer link", () => {
    render([
      "![plan](https://a.dev/plan.png) ![](https://a.dev/bare.png)",
      "[**![build](https://a.dev/badge.svg)**](https://a.dev/ci)",
      "![local](file:///private.txt)",
      '<img src="https://a.dev/tracker.png">',
    ].join("\n\n"), { mode: "message" });
    expect(host.querySelector("img, a a")).toBeNull();
    expect(host.textContent).toContain('<img src="https://a.dev/tracker.png">');
    expect(onOpenUrl).not.toHaveBeenCalled();
    const links = [...host.querySelectorAll("a")];
    expect(links.map((link) => link.textContent)).toEqual(["plan", "https://a.dev/bare.png", "build", "local"]);
    expect(click(links[0]).defaultPrevented).toBe(true);
    expect(click(links[3]).defaultPrevented).toBe(true);
    const middle = new MouseEvent("auxclick", { bubbles: true, cancelable: true, button: 1 });
    act(() => void present(links[2].querySelector("strong"), "the badge").dispatchEvent(middle));
    expect(middle.defaultPrevented).toBe(true);
    expect(onOpenUrl.mock.calls).toEqual([["https://a.dev/plan.png"], ["https://a.dev/ci"]]);
  });

  it("draws a reference by the surface's own component, in prose and not in code or a link", () => {
    const refs = {
      keysIn: (text: string) => [...text.matchAll(/#\d+/g)].map((found) => ({ key: found[0], from: found.index, to: found.index + found[0].length })),
      Ref: ({ refKey }: { refKey: string }) => createElement("mark", null, refKey),
    };
    const drawn = (text: string) => {
      render(text, { refs });
      return [...host.querySelectorAll("mark")].map((ref) => ref.textContent);
    };
    expect(drawn("See #1, **#2** and _then #3_.")).toEqual(["#1", "#2", "#3"]);
    // The text around them is whole.
    expect(host.textContent).toBe("See #1, #2 and then #3.");
    expect(drawn("| a |\n| - |\n| #4 |")).toEqual(["#4"]);
    expect(drawn("# Of #5\n\n- #6")).toEqual(["#5", "#6"]);
    expect(drawn("`#7`\n\n```\n#8\n```\n\n[#9](https://a.dev/#10) https://a.dev/#11")).toEqual([]);
    expect(drawn("nothing here")).toEqual([]);
  });

  it("draws the same text once, however often its surface renders", () => {
    const strong = vi.fn(() => null);
    const components = { strong };
    render("**once**", { components });
    render("**once**", { components });
    expect(strong).toHaveBeenCalledTimes(1);
    render("**twice**", { components });
    expect(strong).toHaveBeenCalledTimes(2);
  });
});
