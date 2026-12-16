#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NumberError {
    Truncated,
    Overflow,
}

pub(super) fn read_u32(bytes: &[u8], at: usize) -> Result<u32, NumberError> {
    let end = at.checked_add(4).ok_or(NumberError::Overflow)?;
    let word = bytes.get(at..end).ok_or(NumberError::Truncated)?;
    Ok(u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
}

pub(super) fn read_u32_verified(bytes: &[u8], at: usize) -> u32 {
    read_u32(bytes, at).expect("a verified u32 lies in its section")
}

pub(super) fn read_varint(bytes: &[u8], at: &mut usize) -> Result<u64, NumberError> {
    let mut pos = *at;
    let mut value = 0_u64;
    for index in 0..10 {
        let byte = *bytes.get(pos).ok_or(NumberError::Truncated)?;
        pos = pos.checked_add(1).ok_or(NumberError::Overflow)?;
        if index == 9 {
            if byte & !0x01 != 0 {
                return Err(NumberError::Overflow);
            }
            value |= u64::from(byte) << 63;
            *at = pos;
            return Ok(value);
        }
        value |= u64::from(byte & 0x7f) << (index * 7);
        if byte & 0x80 == 0 {
            *at = pos;
            return Ok(value);
        }
    }
    Err(NumberError::Overflow)
}

pub(super) fn read_varint_verified(bytes: &[u8], at: &mut usize) -> u64 {
    read_varint(bytes, at).expect("a verified varint is whole and fits u64")
}

pub(super) fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

#[cfg(test)]
mod tests;
