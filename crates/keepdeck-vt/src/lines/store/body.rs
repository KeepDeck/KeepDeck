use super::super::block::{Block, BlockView};
use super::super::line::{Encoded, Shape};
use super::super::pack::{Cache, Source, Unpacked};
use super::super::Need;

/// One block's bytes and, for a record without a local source, the forms
/// that belong to the protected cache pair.
pub(super) struct BlockRead<'a> {
    pub(super) bytes: Unpacked<'a>,
    pub(super) shapes: Option<&'a [Shape]>,
}

/// Block `block`'s bytes and forms for a read that does not fill the cache.
pub(super) fn peek_block<'a>(
    cache: &'a Cache,
    block: &'a Block,
) -> Result<BlockRead<'a>, Need> {
    match block.source() {
        Ok(source) => Ok(BlockRead {
            bytes: cache.peek(block.made, source),
            shapes: None,
        }),
        Err(need) => {
            let Some((bytes, shapes)) = cache.resident(block.made) else {
                return Err(need);
            };
            Ok(BlockRead {
                bytes: Unpacked::Bytes(bytes),
                shapes: Some(shapes),
            })
        }
    }
}

/// Block `block`'s bytes and forms for a read through the cache.
pub(super) fn take_block<'a>(
    cache: &'a mut Cache,
    block: &'a Block,
) -> Result<BlockRead<'a>, Need> {
    match block.source() {
        Ok(source) => Ok(BlockRead {
            bytes: cache.take(block.made, source),
            shapes: None,
        }),
        Err(need) => {
            let Some((bytes, shapes)) = cache.resident(block.made) else {
                return Err(need);
            };
            Ok(BlockRead {
                bytes: Unpacked::Bytes(bytes),
                shapes: Some(shapes),
            })
        }
    }
}

/// Line `index` from `block`'s view and the shape belonging to it.
pub(super) fn line<'a>(
    block: &Block,
    view: &BlockView<'a>,
    shapes: Option<&[Shape]>,
    index: usize,
) -> (Encoded<'a>, Shape) {
    match shapes {
        Some(shapes) => (view.line(index), shapes[index]),
        None => block.line(view, index),
    }
}

/// The need of block `block` when it can be read from neither the cache nor
/// its original source.
pub(super) fn missing(cache: &Cache, block: &Block) -> Option<Need> {
    match block.source() {
        Ok(_) => None,
        Err(need) => {
            if cache.resident(block.made).is_some() {
                None
            } else {
                Some(need)
            }
        }
    }
}

/// Whether block `block` can be read from the cache or its original source.
pub(super) fn available(cache: &Cache, block: &Block) -> bool {
    missing(cache, block).is_none()
}

/// Block `block`'s body for a read that does not fill the cache.
pub(super) fn peek<'a>(cache: &'a Cache, block: &'a Block) -> Result<Unpacked<'a>, Need> {
    match block.source() {
        Ok(source) => Ok(cache.peek(block.made, source)),
        Err(need) => {
            if cache.resident(block.made).is_none() {
                return Err(need);
            }
            Ok(Unpacked::Bytes(
                cache.get(block.made).expect("the resident body is cached"),
            ))
        }
    }
}

/// Block `block`'s body if memory holds it unpacked.
pub(super) fn held<'a>(cache: &'a Cache, block: &'a Block) -> Option<Unpacked<'a>> {
    match block.source() {
        Ok(Source::Packed(_)) => cache.get(block.made).map(Unpacked::Bytes),
        Ok(source) => Some(cache.peek(block.made, source)),
        Err(_) => cache
            .resident(block.made)
            .map(|(bytes, _)| Unpacked::Bytes(bytes)),
    }
}

/// Block `block`'s body for a read through the cache.
pub(super) fn take<'a>(cache: &'a mut Cache, block: &'a Block) -> Result<Unpacked<'a>, Need> {
    match block.source() {
        Ok(source) => Ok(cache.take(block.made, source)),
        Err(need) => {
            if cache.resident(block.made).is_none() {
                return Err(need);
            }
            cache.touch(block.made);
            Ok(Unpacked::Bytes(
                cache.get(block.made).expect("the resident body is cached"),
            ))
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
