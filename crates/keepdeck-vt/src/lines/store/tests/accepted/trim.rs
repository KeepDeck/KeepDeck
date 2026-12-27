use super::super::assert_same_rows;
use super::{assert_same_reading, confirm_record};
use crate::lines::block::tests::recorded_of;
use crate::lines::tests::printed;
use crate::lines::LineStore;

fn control_store() -> LineStore {
    let mut store = LineStore::new(usize::MAX, 4);
    let rows = |text: &str| printed(text.as_bytes(), 4, 20);
    store.push(&rows("Z"), 0, Some(2));
    store.push(&rows("ONE"), 1, Some(2));
    store.push(&rows("abcdefgh"), 2, Some(2));
    let x = rows("x");
    for number in 3..=253 {
        store.push(&x, number, Some(2));
    }
    store.push(&rows("ijklmn"), 254, Some(2));
    store.push(&rows("LAST"), 255, Some(2));
    store
}

#[test]
fn confirmed_control_survives_width_change_and_partial_pull() {
    let expected = |start: u64, end: u64| -> Vec<(u64, String)> {
        (start..=end)
            .map(|number| {
                let text = match number {
                    0 => "Z",
                    1 => "ONE",
                    2 => "abcdefgh",
                    3..=253 => "x",
                    254 => "ijklmn",
                    255 => "LAST",
                    _ => unreachable!(),
                };
                (number, text.to_string())
            })
            .collect()
    };
    let mut plain = control_store();
    let mut accepted = control_store();
    assert_eq!(plain.lines(), 256);
    assert_eq!(plain.arrival(), 512);
    assert_eq!(plain.blocks.len(), 1);
    confirm_record(&mut accepted);
    assert!(recorded_of(&plain.blocks[0]).is_none());
    assert!(recorded_of(&accepted.blocks[0]).is_some());
    for store in [&plain, &accepted] {
        store.check().expect("the initial store is valid");
    }
    assert_same_reading(&mut accepted, &mut plain, 4, &expected(0, 255));

    plain.set_limit(509);
    accepted.set_limit(509);
    assert_eq!(plain.fit(0), 0);
    assert_eq!(accepted.fit(0), 0);
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after fit");
        assert_eq!(store.blocks[0].base, 0);
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.blocks[0].end, 256);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 254);
        assert_eq!(store.arrival(), 508);
        assert_eq!(store.rows_at(4).expect("the body is available"), 256);
        assert_eq!(store.rows_at(2).expect("the body is available"), 260);
        assert!(!store.holds(0));
        assert!(!store.holds(1));
        assert!(store.holds(2));
        assert!(store.holds(255));
    }
    assert_same_reading(&mut accepted, &mut plain, 4, &expected(2, 255));

    let left = plain.pull().expect("a line is pulled from the plain store");
    let right = accepted
        .pull()
        .expect("a line is pulled from the accepted store");
    assert_eq!(left.number, 255);
    assert_eq!(right.number, 255);
    assert_eq!(left.arrival, Some(2));
    assert_eq!(right.arrival, Some(2));
    assert_eq!(left.rows.len(), 1);
    assert_eq!(right.rows.len(), 1);
    assert_same_rows(&left.rows, &right.rows, "pulled LAST");
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after pull 255");
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.blocks[0].end, 255);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 253);
        assert_eq!(store.arrival(), 506);
        assert_eq!(store.rows_at(4).expect("the body is available"), 255);
        assert_eq!(store.rows_at(2).expect("the body is available"), 258);
        assert!(!store.holds(255));
        assert!(store.holds(254));
    }
    assert_same_reading(&mut accepted, &mut plain, 4, &expected(2, 254));

    plain.set_width(2).expect("the body is available");
    accepted.set_width(2).expect("the body is available");
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid at width 2");
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.blocks[0].end, 255);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 253);
        assert_eq!(store.arrival(), 506);
        assert_eq!(store.rows_at(2).expect("the body is available"), 258);
        assert_eq!(store.rows_at(4).expect("the body is available"), 255);
    }
    assert_same_reading(&mut accepted, &mut plain, 2, &expected(2, 254));
    for store in [&plain, &accepted] {
        let block = &store.blocks[0];
        let shape = block.shape(2);
        assert_eq!(shape.cells(), 8);
        assert_eq!(shape.width(), 4);
        assert_eq!(block.rows(2), 4);
        assert_eq!(store.index_of(2, 3, 2).expect("the body is available"), 3);
        assert_eq!(store.index_of(3, 0, 2).expect("the body is available"), 4);
    }
    let mut rows = Vec::new();
    let mut starts = Vec::new();
    let mut walk = accepted.rows_from(0, 2).expect("the body is available");
    assert_eq!(
        walk.next_line(&mut rows, &mut starts)
            .expect("the body is available"),
        Some((2, 0))
    );
    assert_eq!(starts, [0, 2, 4, 6]);
    assert_eq!(rows.len(), 4);
    assert_eq!(
        walk.next_line(&mut rows, &mut starts)
            .expect("the body is available"),
        Some((3, 0))
    );
    assert_eq!(rows.len(), 5);

    let left = plain.pull().expect("line 254 is pulled from plain");
    let right = accepted.pull().expect("line 254 is pulled from accepted");
    assert_eq!(left.number, 254);
    assert_eq!(right.number, 254);
    assert_eq!(left.arrival, Some(2));
    assert_eq!(right.arrival, Some(2));
    assert_eq!(left.rows.len(), 3);
    assert_eq!(right.rows.len(), 3);
    assert_same_rows(&left.rows, &right.rows, "pulled ijklmn");
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after pull 254");
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.blocks[0].end, 254);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 252);
        assert_eq!(store.arrival(), 504);
        assert_eq!(store.rows_at(2).expect("the body is available"), 255);
        assert_eq!(store.rows_at(4).expect("the body is available"), 253);
        assert!(!store.holds(254));
        assert!(store.holds(253));
    }
    assert_same_reading(&mut accepted, &mut plain, 2, &expected(2, 253));

    let left = plain.pull().expect("line 253 is pulled from plain");
    let right = accepted.pull().expect("line 253 is pulled from accepted");
    assert_eq!(left.number, 253);
    assert_eq!(right.number, 253);
    assert_eq!(left.arrival, Some(2));
    assert_eq!(right.arrival, Some(2));
    assert_eq!(left.rows.len(), 1);
    assert_eq!(right.rows.len(), 1);
    assert_same_rows(&left.rows, &right.rows, "pulled x");
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after pull 253");
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.blocks[0].end, 253);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 251);
        assert_eq!(store.arrival(), 502);
        assert_eq!(store.rows_at(2).expect("the body is available"), 254);
        assert_eq!(store.rows_at(4).expect("the body is available"), 252);
        assert!(!store.holds(253));
        assert!(store.holds(252));
    }
    assert_same_reading(&mut accepted, &mut plain, 2, &expected(2, 252));
}
