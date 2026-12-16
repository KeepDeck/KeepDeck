use super::Palette;

fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

#[test]
fn palette_style_access_reads_first_last_and_rejects_missing_ids() {
    let offsets = words(&[0, 2, 5]);
    let palette = Palette {
        offsets: &offsets,
        bytes: b"aa12b3",
    };
    assert_eq!(palette.style(0), Some(&b"aa"[..]));
    assert_eq!(palette.style(1), Some(&b"12b"[..]));
    assert_eq!(palette.style(2), Some(&b"3"[..]));
    assert_eq!(palette.style(3), None);
    assert_eq!(palette.style(u32::MAX), None);

    let beyond = words(&[0, 4]);
    let palette = Palette {
        offsets: &beyond,
        bytes: b"abc",
    };
    assert_eq!(palette.style(0), None);
    assert_eq!(palette.style(1), None);
}
