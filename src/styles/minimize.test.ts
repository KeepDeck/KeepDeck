// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { appCss, px, readStyles, ruleBody } from "./testSupport";
import { present } from "@keepdeck/plugin-api/testing";
import { MINIMIZED_TRAY_ITEM_MAX_WIDTH } from "../components/deck/MinimizedTray";

describe("minimized overflow popover", () => {
  it("stretches every chip to the row, so the popover is not a ragged stack", () => {
    // The popover is sized to the WIDEST hidden chip (popoverWidth in
    // MinimizedTray), so a chip keeping its own `width: max-content` lands
    // narrower than its row — the popover showed as many widths as it had
    // entries. The stretch has to beat that base rule through the real
    // cascade: asserting the declaration as text would pass even if
    // `.minimized--chip` still won on specificity.
    const sheet = document.createElement("style");
    sheet.textContent = appCss;
    document.head.append(sheet);
    document.body.innerHTML =
      "<div class='minimized-overflow__list'>" +
      "<button class='minimized minimized--chip'></button>" +
      "</div>";

    const chip = getComputedStyle(present(document.querySelector(".minimized--chip"), "the minimized chip"));
    expect(chip.width).toBe("100%");

    sheet.remove();
    document.body.innerHTML = "";
  });
});

describe("the shelf's slot", () => {
  it("keeps a chip and its run's words to the ceiling the row's count reckons with, the words yielding first", () => {
    // The row counts each slot at most MINIMIZED_TRAY_ITEM_MAX_WIDTH
    // (visibleTrayItemCount); a slot that outgrew it would be cut by the
    // row's clip instead of going to the +N popover.
    const sheet = document.createElement("style");
    sheet.textContent = appCss;
    document.head.append(sheet);
    document.body.innerHTML =
      "<div class='deck__tray-items'><span class='deck__tray-slot'>" +
      "<span class='deck__tray-reason'>Behind impl-2:</span>" +
      "<button class='minimized minimized--chip'></button>" +
      "</span></div>";

    const style = (selector: string) => getComputedStyle(present(document.querySelector(selector), selector));
    const slot = style(".deck__tray-slot");
    expect(px(slot.maxWidth)).toBe(MINIMIZED_TRAY_ITEM_MAX_WIDTH);
    expect(slot.flexShrink).toBe("0");
    const reason = style(".deck__tray-reason");
    expect([reason.flexShrink, reason.minWidth, reason.whiteSpace, reason.textOverflow, reason.overflow]).toEqual([
      "1",
      "0",
      "nowrap",
      "ellipsis",
      "hidden",
    ]);
    expect(style(".minimized--chip").flexShrink).toBe("0");

    sheet.remove();
    document.body.innerHTML = "";
  });

  it("says the reason quietly, in the third text tone", () => {
    expect(ruleBody(readStyles("minimize.css"), ".deck__tray-reason").color).toBe("var(--kd-text-3)");
  });
});
