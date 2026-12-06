use super::{parse_color, rgb_string};

#[test]
fn rgb_spec_scales_each_channel_by_its_digits() {
    assert_eq!(parse_color("rgb:8/8/8"), Some([0x88; 3]));
    assert_eq!(parse_color("rgb:80/80/80"), Some([0x80; 3]));
    assert_eq!(parse_color("rgb:800/800/800"), Some([0x80; 3]));
    assert_eq!(parse_color("rgb:8000/8000/8000"), Some([0x80; 3]));
    assert_eq!(parse_color("rgb:f/0/7"), Some([255, 0, 119]));
}

#[test]
fn hash_spec_shifts_each_channel() {
    assert_eq!(parse_color("#888"), Some([0x80; 3]));
    assert_eq!(parse_color("#808080"), Some([0x80; 3]));
    assert_eq!(parse_color("#800800800"), Some([0x80; 3]));
    assert_eq!(parse_color("#800080008000"), Some([0x80; 3]));
}

#[test]
fn case_does_not_matter() {
    assert_eq!(parse_color("RGB:A/B/C"), Some([0xAA, 0xBB, 0xCC]));
    assert_eq!(parse_color("#ABC"), Some([0xA0, 0xB0, 0xC0]));
}

#[test]
fn malformed_specs_are_no_colour() {
    for spec in [
        "rgb:f/ff/f",
        "rgb:1/2",
        "rgb:1/2/3/4",
        "rgb:12345/1/1",
        "rgb:g/0/0",
        "#12345",
        "#123456789abcdef",
        "#",
        "",
        "red",
        "rgbi:1/1/1",
        "#+12",
    ] {
        assert_eq!(parse_color(spec), None, "{spec:?}");
    }
}

#[test]
fn rgb_string_doubles_each_byte() {
    assert_eq!(rgb_string([0x12, 0xab, 0]), "rgb:1212/abab/0000");
}
