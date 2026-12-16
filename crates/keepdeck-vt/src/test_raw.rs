fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn encode_ends(rows: &[[u32; 3]]) -> Vec<u8> {
    rows.iter()
        .flat_map(|row| row.iter().flat_map(|value| value.to_le_bytes()))
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn raw(
    lines: u32,
    styles: u32,
    offsets: &[u32],
    palette: &[u8],
    ends: &[[u32; 3]],
    text: &[u8],
    runs: &[u8],
    layout: &[u8],
) -> Vec<u8> {
    let lengths = [
        lines,
        styles,
        palette.len() as u32,
        text.len() as u32,
        runs.len() as u32,
        layout.len() as u32,
    ];
    let offsets = words(offsets);
    let ends = encode_ends(ends);
    let mut body = Vec::new();
    for length in lengths {
        body.extend_from_slice(&length.to_le_bytes());
    }
    for part in [
        offsets.as_slice(),
        palette,
        ends.as_slice(),
        text,
        runs,
        layout,
    ] {
        body.extend_from_slice(part);
    }
    body
}
