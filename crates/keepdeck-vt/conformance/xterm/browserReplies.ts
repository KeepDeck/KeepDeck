// The answers the browser terminal gives that `@xterm/headless` lacks, so a
// headless terminal answers as today's pane does. Ported from
// `browser/Terminal.ts` with only the DOM replaced:
// - colour events through `_handleColorEvent` (189-232), over xterm's own
//   `ThemeService` built on its `OptionsService` with the pane's theme;
// - DECSET 1004's request through `_reportFocus` (1279-1285);
// - the textarea's focus and blur (`_handleTextAreaFocus`,
//   `_handleTextAreaBlur`, 267-298), which fire only when the focus moves.

import type { ITheme, Terminal } from "@xterm/headless";
import { ThemeService } from "browser/services/ThemeService";
import { channels, color } from "common/Color";
import { C0, C1_ESCAPED } from "common/data/EscapeSequences";
import { toRgbString } from "common/input/XParseColor";
import { OptionsService } from "common/services/OptionsService";
import type { ICoreService } from "common/services/Services";
import type { IColorEvent } from "common/Types";
import { ColorRequestType, SpecialColorIndex } from "common/Types";

/** The parts of the headless core the browser terminal's handlers use. */
interface HeadlessCore {
  coreService: ICoreService;
  _inputHandler: {
    onColor(listener: (event: IColorEvent) => void): void;
    onRequestSendFocus(listener: () => void): void;
  };
}

export interface BrowserPane {
  /** The textarea gains (`true`) or loses the focus. */
  setFocused(focused: boolean): void;
}

/** Makes `term` answer colour queries and focus requests as the browser
 * terminal does, with `theme`'s colours, unfocused at first. */
export function answerAsBrowser(term: Terminal, theme: ITheme): BrowserPane {
  const core = (term as unknown as { _core: HeadlessCore })._core;
  const coreService = core.coreService;
  const themeService = new ThemeService(new OptionsService({ theme }));
  let focused = false;

  core._inputHandler.onColor((event) => {
    for (const req of event) {
      let acc: "foreground" | "background" | "cursor" | "ansi";
      let ident = "";
      switch (req.index) {
        case SpecialColorIndex.FOREGROUND:
          acc = "foreground";
          ident = "10";
          break;
        case SpecialColorIndex.BACKGROUND:
          acc = "background";
          ident = "11";
          break;
        case SpecialColorIndex.CURSOR:
          acc = "cursor";
          ident = "12";
          break;
        default:
          acc = "ansi";
          ident = "4;" + req.index;
      }
      switch (req.type) {
        case ColorRequestType.REPORT: {
          const colorRgb = color.toColorRGB(
            acc === "ansi" ? themeService.colors.ansi[req.index] : themeService.colors[acc],
          );
          coreService.triggerDataEvent(`${C0.ESC}]${ident};${toRgbString(colorRgb)}${C1_ESCAPED.ST}`);
          break;
        }
        case ColorRequestType.SET:
          if (acc === "ansi") {
            themeService.modifyColors((colors) => (colors.ansi[req.index] = channels.toColor(...req.color)));
          } else {
            const narrowedAcc = acc;
            themeService.modifyColors((colors) => (colors[narrowedAcc] = channels.toColor(...req.color)));
          }
          break;
        case ColorRequestType.RESTORE:
          themeService.restoreColor(req.index);
          break;
      }
    }
  });

  core._inputHandler.onRequestSendFocus(() => {
    coreService.triggerDataEvent(C0.ESC + (focused ? "[I" : "[O"));
  });

  return {
    setFocused(next) {
      if (next === focused) {
        return;
      }
      focused = next;
      if (coreService.decPrivateModes.sendFocus) {
        coreService.triggerDataEvent(C0.ESC + (next ? "[I" : "[O"));
      }
    },
  };
}
