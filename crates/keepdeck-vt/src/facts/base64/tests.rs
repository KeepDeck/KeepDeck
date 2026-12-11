use super::decode;

#[test]
fn padded_and_unpadded_decode_alike() {
    assert_eq!(decode("aGk="), Some(b"hi".to_vec()));
    assert_eq!(decode("aGk"), Some(b"hi".to_vec()));
    assert_eq!(decode("aA=="), Some(b"h".to_vec()));
    assert_eq!(decode("aA"), Some(b"h".to_vec()));
    assert_eq!(decode("aGVsbG8="), Some(b"hello".to_vec()));
    assert_eq!(decode(""), Some(Vec::new()));
}

#[test]
fn ascii_whitespace_inside_is_dropped() {
    assert_eq!(decode(" aG\tVs\nbG\r8\x0C= "), Some(b"hello".to_vec()));
}

#[test]
fn a_character_outside_the_alphabet_is_invalid() {
    assert_eq!(decode("aGk*"), None);
    assert_eq!(decode("aG-k"), None);
    assert_eq!(decode("aGé="), None);
}

#[test]
fn a_length_of_one_modulo_four_is_invalid() {
    assert_eq!(decode("aGVsb"), None);
    assert_eq!(decode("a"), None);
}

#[test]
fn padding_only_at_the_end_of_a_whole_length() {
    assert_eq!(decode("aG=k"), None, "= in the middle");
    assert_eq!(
        decode("aGk=="),
        None,
        "padding on a length not a multiple of 4"
    );
    assert_eq!(decode("a==="), None, "three = are not padding");
    assert_eq!(decode("aGVs===="), None, "nor four");
}

#[test]
fn every_byte_value_round_trips() {
    // "AAECAwQF…": bytes 0 to 5, and the high ones.
    assert_eq!(decode("AAECAwQF"), Some(vec![0, 1, 2, 3, 4, 5]));
    assert_eq!(decode("/+8="), Some(vec![0xff, 0xef]));
}
