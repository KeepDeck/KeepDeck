use super::*;

#[test]
fn decode_reads_the_epoch_from_the_offset() {
    assert_eq!(decode(15.0, MARKER), Some(5));
    assert_eq!(decode(15.4, MARKER), Some(5));
    assert_eq!(decode(16.6, MARKER), None);
    assert_eq!(decode(381.0, MARKER), Some(127));
    assert_eq!(decode(384.0, MARKER), None, "k == period");
    assert_eq!(decode(-3.0, MARKER), None);
}
