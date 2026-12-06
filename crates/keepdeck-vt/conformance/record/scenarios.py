"""Writes the diff-run's scenario streams (JSONL) into the directory given:

    python3 -I crates/keepdeck-vt/conformance/record/scenarios.py crates/keepdeck-vt/tests/conformance/streams

Each scenario is built here as text and control sequences and written as a
header and hex steps; a stream is changed here, never by hand, and its xterm
snapshots are made anew with `VT_CONFORMANCE=write pnpm test:vt`."""
import json
import os
import sys

OUT = sys.argv[1]
ESC = "\x1b"
CSI = ESC + "["
OSC = ESC + "]"
BEL = "\x07"
ST = ESC + "\\"
DCS = ESC + "P"


class Stream:
    def __init__(self, name, cols, rows, source, scrollback=1000):
        self.name = name
        self.lines = [json.dumps({"cols": cols, "rows": rows, "scrollback": scrollback, "source": source})]

    def b(self, data):
        if isinstance(data, str):
            data = data.encode("utf-8", "surrogatepass")
        if data:
            self.lines.append(json.dumps({"bytes": data.hex()}))
        return self

    def q(self):
        self.lines.append(json.dumps({"quiet": True}))
        return self

    def bq(self, data):
        return self.b(data).q()

    def r(self, cols, rows):
        self.lines.append(json.dumps({"resize": [cols, rows]}))
        return self

    def write(self):
        if json.loads(self.lines[-1]) != {"quiet": True}:
            self.q()
        with open(os.path.join(OUT, self.name + ".jsonl"), "w") as f:
            f.write("\n".join(self.lines) + "\n")


def numbered(count, start=0, width=0):
    return "".join(f"line {i}{'.' * (i % width) if width else ''}\r\n" for i in range(start, start + count))


# --- SGR ---------------------------------------------------------------------
s = Stream("sgr-matrix", 40, 12, "SGR: every attribute on and off, colours in every form, underline styles and colours, SGR 0 under a link")
for code in list(range(0, 10)) + [21, 22, 23, 24, 25, 27, 28, 29, 53, 55]:
    s.b(f"{CSI}{code}mA{CSI}0m")
s.q()
for base in (30, 40, 90, 100):
    s.b("\r\n" + "".join(f"{CSI}{base + i}m{i}" for i in range(8)) + f"{CSI}39;49m.")
s.q()
s.b(f"\r\n{CSI}38;5;196mx{CSI}48;5;21my{CSI}38;5;8mz{CSI}48;5;255mw{CSI}m")
s.b(f"{CSI}38;2;1;2;3mr{CSI}48;2;250;128;0mg{CSI}38:2::10:20:30mc{CSI}38:2:40:50:60md{CSI}38:5:99me{CSI}0m")
s.b(f"{CSI}38;5mT{CSI}38;2;1mU{CSI}38;2;1;2mV{CSI}48;5;300mW{CSI}0m").q()
s.b("\r\n" + "".join(f"{CSI}4:{n}mu{n}" for n in range(6)) + f"{CSI}4m4{CSI}21md{CSI}24mn{CSI}0m")
s.b(f"{CSI}4;58;5;9mc{CSI}58:2::1:2:3md{CSI}58;2;4;5;6me{CSI}59mf{CSI}24;58;5;3mg{CSI}4mh{CSI}0m").q()
s.b(f"\r\n{OSC}8;;https://example.com/a{BEL}link{CSI}0m still{CSI}1m bold{OSC}8;;{BEL} out{CSI}m")
s.b(f"\r\n{CSI}1;2;3;4;5;7;8;9;53mall{CSI}22;23;24;25;27;28;29;55mnone{CSI}m")
s.b(f"\r\n{CSI}7m{CSI}2K{CSI}0minverse erase{CSI}41m{CSI}K{CSI}0m")
s.write()

# --- Charsets ------------------------------------------------------------------
s = Stream("charsets", 40, 10, "Charsets: DEC graphics in G0 and G1, SO/SI, LS2/LS3, national sets, ESC %, ESC /, unknown finals")
s.b(f"{ESC}(0lqqk\r\nx  x\r\nmqqj{ESC}(B ok\r\n").q()
s.b(f"{ESC})0a\x0eabc\x0fabc\r\n{ESC}(Aa#b{ESC}(B#\r\n{ESC}(4a{ESC}(B\r\n").q()
s.b(f"{ESC}(Kabc[\\]{{|}}~{ESC}(B\r\n{ESC}(Rabc[\\]{ESC}(B\r\n{ESC}(Z{ESC}(B z\r\n").q()
s.b(f"{ESC}%G{ESC}%@{ESC}/A{ESC}(B dec\r\n{ESC}*0{ESC}n lqk {ESC}+0{ESC}o lqk {ESC}(B\x0f").q()
s.b(f"{ESC}(0\x1b#8{ESC}(B")
s.write()

# --- Tabs ----------------------------------------------------------------------
s = Stream("tabs", 40, 8, "Tabs: HT, HTS, TBC 0 and 3, CHT/CBT, TBC 3 then a resize, a custom stop past the width")
s.b("a\tb\tc\td\te\r\n").q()
s.b(f"{CSI}3g{CSI}5G{ESC}H{CSI}12G{ESC}H\rx\ty\tz\r\n").q()
s.b(f"{CSI}12G{CSI}0g\r1\t2\t3\r\n{CSI}2I*{CSI}Z#{CSI}3Z!\r\n").q()
s.r(30, 8).b("\tA\tB\tC\r\n").q()
s.b(f"{CSI}3g{CSI}28G{ESC}H").r(20, 8).b("\r\tP\tQ\r\n").q()
s.r(50, 8).b("\r\tR\tS\tT\tU\r\n")
s.write()

# --- Regions ---------------------------------------------------------------------
s = Stream("regions", 30, 10, "Scroll regions with a status line below, IL/DL/SU/SD/RI inside, origin mode")
s.b(numbered(9)).b(f"{CSI}10;1Hstatus line{CSI}1;9r{CSI}9;1H").q()
s.b("".join(f"\r\nscroll {i}" for i in range(5))).q()
s.b(f"{CSI}3;7r{CSI}3;1H{ESC}M{ESC}Mri{CSI}5;1H{CSI}2Lil{CSI}1Mdl{CSI}2S{CSI}1T").q()
s.b(f"{CSI}?6h{CSI}1;1Horigin{CSI}20;5Hclamped{CSI}?6l{CSI}1;1Htop").q()
s.b(f"{CSI}r{CSI}10;1H\r\nafter reset\r\n")
s.write()

# --- Alternate screen -------------------------------------------------------------
s = Stream("alt-screen", 30, 8, "The alternate screen: 47/1047/1048/1049 in and out and nested, resizes inside it")
s.b(numbered(12)).b("main prompt").q()
s.b(f"{CSI}?1049h{CSI}H{CSI}2Jalt full width line ......{CSI}5;3Hmid").q()
s.r(20, 6).bq(f"{CSI}6;1Hnarrow")
s.r(40, 10).bq(f"{CSI}10;1Hwide bottom")
s.b(f"{CSI}?1049l").q()
s.b(f"{CSI}?47hin 47{CSI}?1047hin 1047{CSI}?1048h{CSI}3;3H{CSI}?1048l{CSI}?47l").q()
s.b(f"{CSI}?1047h{CSI}2Jalt again{CSI}?1049h{CSI}?1049l{CSI}?1047l").q()
s.b(f"{CSI}?1048h{CSI}5;5H{CSI}?1049h{CSI}?1049l{CSI}?1048lback")
s.write()

# --- Height ------------------------------------------------------------------------
s = Stream("height", 20, 10, "Height shrink and grow with the cursor at the top, in the middle and at the bottom, with history")
s.b(numbered(25)).b("prompt").q()
s.r(20, 6).q().r(20, 12).q().r(20, 10).q()
s.b(f"{CSI}3;1Hmiddle").r(20, 5).q().r(20, 14).q()
s.b(f"{CSI}1;1Htop").r(20, 3).q().r(20, 10).q()
s.b(f"{CSI}2J{CSI}H").r(20, 4).q().r(20, 9)
s.write()

# --- Width -----------------------------------------------------------------------
s = Stream("width", 30, 10, "Width narrowing and widening: long wrapped lines, written trailing spaces, wide characters at the edge, the cursor in a wrapped line")
s.b("a long line that wraps over the edge of the screen twice or more, to be rewrapped\r\n")
s.b("spaces at the end:           \r\n")
s.b("x" * 29 + "漢字" + "\r\n")
s.b("a" * 28 + "😀😀" + "\r\n")
s.b("the cursor stays inside this wrapped line" + f"{CSI}D" * 15).q()
s.r(17, 10).q().r(11, 10).q().r(45, 10).q().r(80, 12).q().r(23, 10).q().r(30, 10)
s.write()

# --- Narrowing far below the cursor ---------------------------------------------
# With no history, every row a line gains moves the cursor down and pops the
# last line; xterm's reflow still reads the popped lines and rewraps them.
for count, cols in ((8, 2), (6, 3)):
    s = Stream(f"narrow-popped-{count}", 12, 8, f"{count} full lines, the cursor home, narrowed to {cols} columns: the reflow pops lines it has still to rewrap")
    s.b("".join(chr(ord("A") + i) * 12 + "\r\n" for i in range(count - 1)) + chr(ord("A") + count - 1) * 12 + f"{CSI}H").q()
    s.r(cols, 8)
    s.write()

# --- A left shift on the alternate screen after a narrowing ---------------------
# xterm keeps an alternate line past a narrowing; DCH and SL move what it kept
# into the columns ours cut to blanks (`reflow`).
s = Stream("alt-dch-after-narrow", 12, 3, "The alternate screen narrowed under a full row, then DCH 2 at its start")
s.bq(f"{CSI}?1049h" + "abcdefghijkl").r(4, 3).q()
s.b(f"{CSI}1;1H{CSI}2P")
s.write()
s = Stream("alt-decaln-narrow-sl", 12, 3, "DECALN on the alternate screen made narrow, SL 2, then widened")
s.b(f"{CSI}?1049h").r(4, 3).bq(f"{ESC}#8{CSI}1;1H{CSI}2 @").r(6, 3)
s.write()

# --- Wide characters and clusters ---------------------------------------------------
s = Stream("clusters", 24, 12, "Wide characters and clusters at the edges; VS16, ZWJ, modifiers, flags, keycaps; marks after CR, SGR and a step boundary; DECAWM off over a wide tail")
s.b("x" * 23 + "漢" + "\r\n").q()
s.b("❤️ ❤ 👍🏽 👨‍👩‍👧 🇩🇪 #️⃣ 1️⃣ ✌️ ☝🏽\r\n").q()
s.b("é ạ̈ क्ष कि कोः ကြ ගී\r\n").q()
s.b("각 ｶﾞ ｶ゙ ア゙\r\n").q()
s.b("a\ŕb\r\n").b(f"c{CSI}31ḿd{CSI}0m\r\n").b("e").b("́f\r\n").q()
s.b(f"{CSI}?7l" + "y" * 22 + "漢字z" + f"{CSI}?7h\r\n").q()
s.b(f"{CSI}?7l" + "w" * 23 + "漢" + f"\r{CSI}23Gv{CSI}?7h\r\n").q()
s.b("a​b ​⁠c ️d ­\r\n").q()
s.b("x" * 22 + "कोः" + "\r\n" + "y" * 21 + "👨‍👩‍👧" + "z\r\n")
s.write()

# --- UTF-8 split after E2 80 --------------------------------------------------------
s = Stream("utf8-split", 30, 6, "A UTF-8 sequence split after E2 80 across two steps, and other splits")
s.b(b"dash \xe2\x80").b(b"\x94 after\r\n").q()
s.b(b"split \xe6").b(b"\xbc").b(b"\xa2 kanji\r\n").q()
s.b(b"emoji \xf0\x9f").b(b"\x98\x80 done\r\n").q()
s.b(b"bad \xe2\x80x \xc3( \xff ok\r\n")
s.write()

# --- LNM, IRM, reverse wrap ---------------------------------------------------------
s = Stream("modes", 20, 8, "LNM toggled, insert mode, reverse wrap, DECCKM, bracketed paste, mouse modes, focus reporting")
s.b(f"{CSI}20hone\ntwo\x0bthree\x0cfour\r\n{CSI}20lfive\nsix\r\n").q()
s.b(f"abcdef{CSI}3G{CSI}4hXY{CSI}4l{CSI}10GZ\r\n").q()
s.b("x" * 20 + "next" + f"{CSI}?45h\r\x08\x08\x08R{CSI}?45l\r\x08L\r\n").q()
s.b(f"{CSI}?1h{CSI}?2004h{CSI}?1000h{CSI}?1006h{CSI}?1004h").q()
s.b(f"{CSI}?1002h{CSI}?1016h{CSI}?1l").q()
s.b(f"{CSI}?1003h{CSI}?1006l{CSI}?2004l{CSI}?1004l{CSI}?9h").q()
s.b(f"{CSI}?1000l{CSI}?25l").q().b(f"{CSI}?25h{ESC}c")
s.write()

# --- DECSC/DECRC with a full history, ED3 ------------------------------------------
s = Stream("save-full-history", 20, 6, "DECSC and DECRC across a history at its limit, and ED3")
s.b(numbered(8)).b(f"{CSI}3;5H{ESC}7").q()
s.b(numbered(1010, 8)).q()
s.b(f"{ESC}8saved").q()
s.b(f"{CSI}2;2H{ESC}7").b(f"{CSI}3J").b(f"{ESC}8back{CSI}s").b(numbered(3, 2000)).b(f"{CSI}uu")
s.write()

# --- Erases and edits ----------------------------------------------------------------
s = Stream("edits", 20, 10, "ED/EL/ECH/ICH/DCH/IL/DL/SU/SD, REP after a print, a control, a CSI and itself, DECALN")
s.b(f"{ESC}#8").q()
s.b(f"{CSI}2;5H{CSI}0K{CSI}3;5H{CSI}1K{CSI}4;5H{CSI}2K{CSI}5;5H{CSI}4X{CSI}6;5H{CSI}3@{CSI}7;5H{CSI}3P").q()
s.b(f"{CSI}8;5H{CSI}0J").q().b(f"{CSI}2;10H{CSI}1J").q()
s.b(f"{CSI}2J{CSI}H" + numbered(9) + f"{CSI}3;1H{CSI}2L{CSI}5;1H{CSI}1M{CSI}2S{CSI}1T").q()
s.b(f"{CSI}2J{CSI}Hab{CSI}3bX\r{CSI}5b{CSI}1;1H{CSI}2b\r\nq{CSI}3b{CSI}2b\r\n漢{CSI}2b\r\né{CSI}3b\r\n").q()
s.b("z" + f"{CSI}30b" + "\r\n" + f"{CSI}7l" + "w" + f"{CSI}40b{CSI}7h")
s.write()

# --- ED1 in the last column ------------------------------------------------------------
s = Stream("ed1-last-column", 12, 6, "ED1 with the cursor in the last column, on a middle row and on the last row, with history")
s.b("".join(f"{i:02d}" + "w" * 18 + "\r\n" for i in range(10))).b("tail").q()
s.b(f"{CSI}3;12H{CSI}1J").q()
s.b("".join(f"{i:02d}" + "v" * 18 for i in range(4))).q()
s.b(f"{CSI}6;12H{CSI}1J").q()
s.b("x" * 12 + f"{CSI}?1J")
s.write()

s = Stream("ed1-last-row-no-history", 10, 4, "ED1 with the cursor on the last row and no history: xterm reads past its ring")
s.b("one\r\ntwo\r\nthree").q()
s.b(f"{CSI}4;10H{CSI}1J")
s.write()

# --- Start-up probes and strings ---------------------------------------------------------
s = Stream("probes", 30, 8, "Start-up probes, non-ASCII inside a CSI and an APC, a C1 inside an OSC")
s.b(f"{CSI}c{CSI}>c{CSI}>0q{CSI}?u{CSI}6n{CSI}5n{CSI}?2026$p{CSI}?1004$p{OSC}10;?{BEL}{OSC}11;?{ST}{DCS}$qm{ST}{CSI}14t{CSI}18t").q()
s.b(f"{CSI}1é2mX{CSI}0m{ESC}_apc é payload{ST}after apc\r\n").q()
s.b(f"{OSC}0;title \u009c tail{BEL}visible\r\n{OSC}2;t\x9cx{BEL}more\r\n").q()
s.b(f"{CSI}>4;2m{CSI}=c{DCS}+q544e{ST}{CSI}?996n{CSI}>1u{CSI}<u").q()
s.b(f"{ESC}^pm string{ST}{ESC}Xsos string{ST}ok")
s.write()

# --- Ink-like frames and a kimi-like redraw ---------------------------------------------
s = Stream("ink-frames", 40, 12, "Ink-like redraws inside 2026 frames (points inside a frame are skipped) and a kimi-like 2J H 3J redraw")
s.b(numbered(20)).q()
for frame in range(4):
    rows = "".join(f"{CSI}{r + 1};1H{CSI}2K frame {frame} row {r} " + "▏" * (frame + r % 3) for r in range(6, 12))
    s.b(f"{CSI}?2026h{CSI}?25l").q().b(rows).q().b(f"{CSI}?25h{CSI}?2026l").q()
s.b(f"{CSI}?2026h{CSI}2J{CSI}H{CSI}3J" + numbered(5) + f"{CSI}?2026l").q()
s.b(f"{CSI}2J{CSI}H{CSI}3Jredrawn\r\n> ")
s.write()

# --- OSC titles and colours ---------------------------------------------------------------
s = Stream("osc", 30, 6, "OSC titles, colours set, queried and reset, links")
s.b(f"{OSC}0;both{BEL}{OSC}1;icon{ST}{OSC}2;window{BEL}text\r\n").q()
s.b(f"{OSC}4;1;#102030;200;rgb:ff/00/80{BEL}{OSC}4;1;?;200;?{BEL}{OSC}10;#aabbcc{BEL}{OSC}10;?{BEL}").q()
s.b(f"{OSC}11;rgb:1/2/3{ST}{OSC}11;?{ST}{OSC}12;red{BEL}{OSC}12;?{BEL}").q()
s.b(f"{OSC}104;1{BEL}{OSC}4;1;?{BEL}{OSC}110{BEL}{OSC}111{BEL}{OSC}112{BEL}{OSC}10;?;?;?{BEL}").q()
s.b(f"{OSC}8;id=x;https://e.com{ST}one{OSC}8;;{ST} two {OSC}8;;file:///tmp/a b{BEL}three{OSC}8;;{BEL}").q()
s.b(f"\r\n{OSC}8;;https://e.com{ST}{CSI}4mline{CSI}4:3mcurly{CSI}24m{OSC}8;;{ST}")
s.write()

# --- 10 000 lines of history ---------------------------------------------------------------
s = Stream("scrollback-10000", 12, 5, "A history of 10 000 lines filled past its limit (lines numbered modulo 97)", scrollback=10000)
s.b("".join(f"{i % 97}\r\n" for i in range(5000))).q()
s.b("".join(f"{i % 97}\r\n" for i in range(5000, 10200))).q()
s.b(f"{CSI}3Jcleared")
s.write()
