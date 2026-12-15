# keepdeck-terminal-api

What the terminal (`crates/terminal/impl`) offers other features, and
nothing else. Another feature depends on the terminal only through this
crate, never its `impl`.

It holds the rule that counts a hole's cells, and what that rule is counted
with:
- `Grid`, a terminal's size in cells, and `CellMetrics`, one cell in the
  window's physical pixels — moved here from the terminal's domain, which
  names them by their old paths still;
- `CellFacts`, the display's facts a count needs: the cell, the scale and
  the scrollbar's track;
- `StageArea`, the stage's area in CSS px, and `HoleForm`, a tile's hole as
  a form of that area, and its size at an area, `HoleForm::at`;
- `cells_of` and `cells_in`, the count of a hole's cells as a `Fit`: the
  grid a terminal is sized to, never below one cell either way, and whether
  the hole holds a whole cell — a hole a float's noise short of a cell
  holds it;
- `hole_for`, the count turned around: the hole that holds a grid, with
  that noise to spare.

The arrangement counts a tile's first size with it, and the terminal's views
count their grids with it: one function over the same inputs gives the same
grid, so a tile's first size is the size its first layout keeps.

It is pure: no IO, no clock, no threads. A test reads its source and holds
it to serde and ts-rs.
