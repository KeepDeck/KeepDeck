//! The even grid: as square as the tiles allow, filled row by row.

#[cfg(test)]
mod tests;

/// The even arrangement of `n` tiles, row by row: rows of ⌈√n⌉ tiles, the
/// last one holding what is left — each entry a row's tile count. No tiles,
/// no rows. How many tiles a team may have is the deck's rule, not this one.
pub fn rows(n: usize) -> Vec<usize> {
    let across = side(n);
    let mut rows = Vec::new();
    let mut left = n;
    while left > 0 {
        let row = left.min(across);
        rows.push(row);
        left -= row;
    }
    rows
}

/// ⌈√n⌉, in whole numbers: the least side whose square holds `n`.
fn side(n: usize) -> usize {
    let mut side = 0;
    while side * side < n {
        side += 1;
    }
    side
}
