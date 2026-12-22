//! Records appended to one file, each read back where it was put.

use super::super::segment::{AppendError, Segment};
use super::super::write::write_sections;
use super::*;

/// Two different records, each with its own file's bytes to go by.
struct Two {
    first: Written,
    second: Written,
    first_bytes: Vec<u8>,
    second_bytes: Vec<u8>,
}

fn two(root: &TemporaryDir) -> Two {
    let mut dir = root.spill(reserve(FIRST.0));
    let first = write_record(&mut dir, emulator_with_packed_block(FIRST.1), reserve(FIRST.0));
    let second = write_record(&mut dir, emulator_with_packed_block(SECOND.1), reserve(SECOND.0));
    assert_ne!(first.expected.as_bytes(), second.expected.as_bytes());
    let first_bytes = fs::read(&first.file.path).expect("the first record");
    let second_bytes = fs::read(&second.file.path).expect("the second record");
    Two {
        first,
        second,
        first_bytes,
        second_bytes,
    }
}

/// The two records' ids, and the number their lines count from.
const FIRST: (u64, u32) = (110, 0);
const SECOND: (u64, u32) = (111, 1000);

/// `record`, [`FIRST`] or [`SECOND`], measured to be appended by `append`.
fn append<T>((id, from): (u64, u32), append: impl FnOnce(&Measured<'_>) -> T) -> T {
    with_prepared(emulator_with_packed_block(from), reserve(id), |prepared| {
        append(&measure(prepared).expect("the record's length"))
    })
}

fn assert_reads(path: &Path, at: Address, written: &Written) {
    let [whole, geometry] = read_at(path, at, written);
    let body = whole.expect("the record reads").expect("with its body");
    assert_eq!(body, written.expected.as_bytes());
    geometry.expect("its geometry reads");
}

#[test]
fn records_appended_are_each_read_where_they_lie() {
    let root = TemporaryDir::new();
    let two = two(&root);
    let path = root.0.join("segment");
    let mut segment = Segment::create(&path).expect("a new segment");

    let first = append(FIRST, |record| segment.append(record)).expect("the first appended");
    let second = append(SECOND, |record| segment.append(record)).expect("the second appended");
    let (first_len, second_len) = (two.first_bytes.len() as u64, two.second_bytes.len() as u64);
    assert_eq!((first.offset, first.len), (0, first_len));
    assert_eq!((second.offset, second.len), (first_len, second_len));
    let together = [two.first_bytes, two.second_bytes].concat();
    assert!(fs::read(&path).expect("the segment") == together, "one after the other");
    assert_reads(&path, first, &two.first);
    assert_reads(&path, second, &two.second);
}

#[test]
fn a_record_goes_in_up_to_the_last_byte_of_room_and_not_past_it() {
    let root = TemporaryDir::new();
    let two = two(&root);
    let (first_len, second_len) = (two.first_bytes.len() as u64, two.second_bytes.len() as u64);

    let path = root.0.join("a-byte-short");
    let mut segment = Segment::with_capacity(&path, first_len + second_len - 1).expect("a segment");
    let first = append(FIRST, |record| segment.append(record)).expect("the first appended");
    match append(SECOND, |record| segment.append(record)) {
        Err(AppendError::Full { room }) => assert_eq!(room, second_len - 1),
        other => panic!("there is no room for it: {other:?}"),
    }
    assert!(fs::read(&path).expect("the segment") == two.first_bytes, "nothing written");
    assert_reads(&path, first, &two.first);

    let path = root.0.join("just-enough");
    let mut segment = Segment::with_capacity(&path, first_len + second_len).expect("a segment");
    append(FIRST, |record| segment.append(record)).expect("the first appended");
    let second = append(SECOND, |record| segment.append(record)).expect("the second fits");
    assert_reads(&path, second, &two.second);
    match append(FIRST, |record| segment.append(record)) {
        Err(AppendError::Full { room: 0 }) => {}
        other => panic!("the segment is full: {other:?}"),
    }
}

/// The second record cut short before its first byte and in its middle, the
/// file able to be cut back and not.
#[test]
fn a_record_cut_short_leaves_the_one_before_it_and_no_address() {
    let root = TemporaryDir::new();
    let two = two(&root);
    let first_len = two.first_bytes.len() as u64;
    for room in [0, two.second_bytes.len() / 2] {
        for cut_back in [true, false] {
            let path = root.0.join(format!("cut-{room}-{cut_back}"));
            let mut segment = Segment::create(&path).expect("a new segment");
            let first = append(FIRST, |record| segment.append(record)).expect("the first");
            let told = append(SECOND, |record| {
                segment.append_by(record, |file, record| {
                    let mut short = Short {
                        file: &mut *file,
                        room,
                        failing: || {},
                    };
                    let told = write_sections(&mut short, record);
                    if !cut_back {
                        // Opened to read, a file is not to be cut.
                        *file = File::open(&path).expect("the segment to read");
                    }
                    told
                })
            });

            let left = fs::read(&path).expect("the segment");
            assert_reads(&path, first, &two.first);
            if cut_back {
                match told {
                    Err(AppendError::Cut(write)) => {
                        assert_eq!(write.kind(), ErrorKind::StorageFull);
                    }
                    other => panic!("cut short at {room} and back: {other:?}"),
                }
                assert!(left == two.first_bytes, "cut back to the first record");
                let again = append(SECOND, |record| segment.append(record)).expect("the second");
                assert_eq!(again.offset, first_len);
                assert_reads(&path, again, &two.second);
                assert_reads(&path, first, &two.first);
            } else {
                match told {
                    Err(AppendError::Torn { write, bytes, .. }) => {
                        assert_eq!(write.kind(), ErrorKind::StorageFull);
                        assert_eq!(bytes, room as u64);
                    }
                    other => panic!("cut short at {room} and left: {other:?}"),
                }
                let (whole, rest) = left.split_at(two.first_bytes.len());
                assert!(whole == two.first_bytes, "the first record as it was");
                assert!(rest == &two.second_bytes[..room], "what reached the file");
                match append(SECOND, |record| segment.append(record)) {
                    Err(AppendError::Closed) => {}
                    other => panic!("nothing follows a torn record: {other:?}"),
                }
                assert!(fs::read(&path).expect("the segment") == left, "nothing written");
            }
        }
    }
}
