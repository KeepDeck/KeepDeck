use super::*;

#[test]
fn an_entry_unused_for_max_ticks_stays_and_for_one_more_goes() {
    let mut map = HashMap::from([
        ("old", Kept::new((), Tick(0))),
        ("new", Kept::new((), Tick(1))),
    ]);
    forget_unused(&mut map, Tick(10), 10);
    assert!(map.contains_key("old"), "ten ticks unused: kept");
    forget_unused(&mut map, Tick(11), 10);
    assert!(!map.contains_key("old"), "eleven ticks unused: forgotten");
    assert!(map.contains_key("new"), "ten ticks unused: kept");
}

#[test]
fn a_use_starts_the_count_again() {
    let mut map = HashMap::from([("glyph", Kept::new(7, Tick(0)))]);
    assert_eq!(
        map.get_mut("glyph").map(|kept| *kept.used(Tick(5))),
        Some(7)
    );
    forget_unused(&mut map, Tick(15), 10);
    assert!(map.contains_key("glyph"), "used on tick 5: kept at 15");
    forget_unused(&mut map, Tick(16), 10);
    assert!(!map.contains_key("glyph"));
}

#[test]
fn the_count_wraps() {
    assert_eq!(Tick(u32::MAX).next(), Tick(0));
    let mut map = HashMap::from([("glyph", Kept::new((), Tick(u32::MAX)))]);
    forget_unused(&mut map, Tick(9), 10);
    assert!(map.contains_key("glyph"), "ten ticks across the wrap: kept");
    forget_unused(&mut map, Tick(10), 10);
    assert!(!map.contains_key("glyph"));
}
