"""A curses program for the diff-run's recorded streams: a bordered window,
colours and attributes, a scrolling region, a status line, wide text and a
redraw on each key. Run under `script -r` with keys from a pipe; `q` quits."""

import curses
import locale


def main(screen):
    curses.start_color()
    curses.use_default_colors()
    for pair, colour in enumerate(
        (curses.COLOR_RED, curses.COLOR_GREEN, curses.COLOR_YELLOW, curses.COLOR_BLUE), start=1
    ):
        curses.init_pair(pair, colour, -1)
    rows, cols = screen.getmaxyx()
    body = curses.newwin(rows - 4, cols - 4, 1, 2)
    body.scrollok(True)
    status = curses.newwin(1, cols, rows - 1, 0)
    lines = 0
    while True:
        screen.box()
        screen.addstr(0, 3, " curses demo ", curses.A_BOLD)
        screen.refresh()
        status.erase()
        status.addstr(0, 0, f" lines {lines}  wide 漢字  q quits ", curses.A_REVERSE)
        status.refresh()
        key = screen.getch()
        if key == ord("q"):
            break
        attr = (curses.A_BOLD, curses.A_UNDERLINE, curses.A_DIM, curses.A_NORMAL)[lines % 4]
        body.addstr(f"line {lines} key {chr(key)!r} ", curses.color_pair(lines % 4 + 1) | attr)
        body.addstr("é漢字 \n")
        body.refresh()
        lines += 1


locale.setlocale(locale.LC_ALL, "")
curses.wrapper(main)
