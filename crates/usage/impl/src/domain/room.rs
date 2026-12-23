//! When the store gives back the room it does not use.

/// More than one page in so many is free before the store is rewritten.
const FREE_SHARE: u64 = 3;

/// The pages of the store's file, all of them and the unused, and their size.
#[derive(Clone, Copy, Debug)]
pub struct Pages {
    pub all: u64,
    pub free: u64,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rewrite {
    /// So few pages are free that later bookings fill them.
    NotWorthIt,
    /// It takes more bytes for the time than the disk has.
    NoRoom { needed: u64 },
    Now,
}

/// Whether to rewrite a store of these pages with `room` bytes free beside it.
/// It is written twice before the file shrinks: aside, and into its log.
pub fn rewrite(pages: Pages, room: u64) -> Rewrite {
    let needed = 2 * pages.all.saturating_sub(pages.free) * pages.bytes;
    match pages.free * FREE_SHARE > pages.all {
        false => Rewrite::NotWorthIt,
        true if room < needed => Rewrite::NoRoom { needed },
        true => Rewrite::Now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_is_rewritten_once_over_a_third_of_it_is_free_and_the_disk_has_room_for_two() {
        let of = |free, room| rewrite(Pages { all: 9, free, bytes: 10 }, room);
        assert_eq!([of(0, 1_000), of(3, 1_000)], [Rewrite::NotWorthIt; 2]);
        assert_eq!([of(4, 100), of(4, 99)], [Rewrite::Now, Rewrite::NoRoom { needed: 100 }]);
        assert_eq!(of(3, 0), Rewrite::NotWorthIt, "what is not due needs no room");
    }
}
