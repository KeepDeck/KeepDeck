use super::super::block::Block;
#[cfg(test)]
use super::super::pack::Source;
use super::super::pack::{Cache, Unpacked};
use super::super::Need;

/// The need of block `block` when it can be read from neither the cache nor
/// its original source.
pub(super) fn missing(cache: &Cache, block: &Block) -> Option<Need> {
    if cache.get(block.made).is_some() {
        return None;
    }
    block.source().err()
}

/// Whether block `block` can be read from the cache or its original source.
pub(super) fn available(cache: &Cache, block: &Block) -> bool {
    missing(cache, block).is_none()
}

/// Block `block`'s body for a read that does not fill the cache.
pub(super) fn peek<'a>(cache: &'a Cache, block: &'a Block) -> Result<Unpacked<'a>, Need> {
    match block.source() {
        Ok(source) => Ok(cache.peek(block.made, source)),
        Err(need) => cache.get(block.made).map(Unpacked::Bytes).ok_or(need),
    }
}

/// Block `block`'s body for a read through the cache.
pub(super) fn take<'a>(cache: &'a mut Cache, block: &'a Block) -> Result<Unpacked<'a>, Need> {
    match block.source() {
        Ok(source) => Ok(cache.take(block.made, source)),
        Err(need) => {
            if cache.touch(block.made) {
                Ok(Unpacked::Bytes(
                    cache.get(block.made).expect("the body was just touched"),
                ))
            } else {
                Err(need)
            }
        }
    }
}

#[cfg(test)]
fn peek_with<'a>(
    cache: &'a Cache,
    made: u64,
    source: impl FnOnce() -> Result<Source<'a>, Need>,
) -> Result<Unpacked<'a>, Need> {
    if let Some(bytes) = cache.get(made) {
        return Ok(Unpacked::Bytes(bytes));
    }
    let source = source()?;
    Ok(cache.peek(made, source))
}

#[cfg(test)]
fn take_with<'a>(
    cache: &'a mut Cache,
    made: u64,
    source: impl FnOnce() -> Result<Source<'a>, Need>,
) -> Result<Unpacked<'a>, Need> {
    if cache.get(made).is_some() {
        cache.touch(made);
        return Ok(Unpacked::Bytes(
            cache.get(made).expect("the body was just touched"),
        ));
    }
    let source = source()?;
    Ok(cache.take(made, source))
}

#[cfg(test)]
mod tests;
