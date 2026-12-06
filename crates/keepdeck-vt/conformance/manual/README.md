# Manual check of the key tables

`keys.json` is generated from the characters macOS gives each key of the ABC
and Russian – PC layouts (`../layouts.ts`) and from WebKit's rules for the
event a page sees (`../webkit.ts`). What macOS gives with Option, Ctrl or Cmd
held is read from the layouts' data, not recorded from a real key press, so
those rows are marked `"assumed": true`. A person confirms them once;
`assumed-events.json` lists each such event as the generator expects it.

This is a person's check, not an agent's: no synthetic input is used.

## Steps

1. Open `keylog.html` in Safari (WebKit, as the pane). It loads nothing from
   the network.
2. Switch the input source to **ABC**. Focus the upper box and press the keys
   of the `"layout": "abc"` lines of `assumed-events.json`, each with the
   modifiers its line holds.
3. Switch to **Russian – PC** and repeat with the `"layout": "russian"` lines.
4. Copy the log, save it beside `assumed-events.json` (it is not committed)
   and compare: each line's keydown `key` and `keyCode`, and the `charCode`
   of the keypress that follows it (`null` in the expected file: no
   keypress).

The page cancels a keydown with Cmd held, so Safari does not act on it; xterm
sends nothing on a keypress with Cmd held, so the keypress this suppresses
changes no byte. Shortcuts macOS takes before the page (Cmd+Q, Cmd+W, Cmd+Tab,
Cmd+H, Cmd+M, Ctrl+Space) cannot be checked here; leave them out.

## On a mismatch

Fix `../layouts.ts` or `../webkit.ts`, regenerate the fixtures
(`VT_CONFORMANCE=write pnpm test:vt`) and commit them; the Rust table tests
then hold the corrected rows.
