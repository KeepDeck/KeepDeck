use super::super::block::Block;
use super::super::pack::{Cache, Source, Unpacked};
use super::super::Need;

/// Block `block`'s body for a read that does not fill the cache.
pub(super) fn peek<'a>(cache: &'a Cache, block: &'a Block) -> Result<Unpacked<'a>, Need> {
    peek_with(cache, block.made, || block.read_source())
}

/// Block `block`'s body for a read through the cache.
pub(super) fn take<'a>(cache: &'a mut Cache, block: &'a Block) -> Result<Unpacked<'a>, Need> {
    take_with(cache, block.made, || block.read_source())
}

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
