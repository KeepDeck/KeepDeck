//! Bounded private images shared by recovery operations.
use super::{
    discard::{id, Image},
    Changed, Checkout, Error, Invalid, Unsupported,
};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_at, stat_of, Kind};
use std::os::unix::fs::MetadataExt;
use std::{
    ffi::OsStr,
    fs::File,
    io::{Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

pub(super) fn bytes(out: &mut Vec<u8>, value: &[u8]) {
    out.extend((value.len() as u32).to_be_bytes());
    out.extend(value);
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8], Error> {
    let (value, rest) = input.split_at_checked(n).ok_or(Invalid)?;
    *input = rest;
    Ok(value)
}

pub(super) fn field<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], Error> {
    take(input, N)?.try_into().map_err(|_| Invalid)
}

pub(super) fn read_bytes(input: &mut &[u8]) -> Result<Vec<u8>, Error> {
    let len = u32::from_be_bytes(field(input)?) as usize;
    Ok(take(input, len)?.to_vec())
}

pub(super) fn image(input: &mut &[u8]) -> Result<Option<Image>, Error> {
    match u32::from_be_bytes(field(input)?) {
        u32::MAX => Ok(None),
        mode @ 0..=0o777 => Ok(Some(Image {
            mode,
            data: read_bytes(input)?,
        })),
        _ => Err(Invalid),
    }
}

fn location<'a>(c: &Checkout, path: &'a Path) -> Result<(File, &'a OsStr), Error> {
    c.verify().map_err(|_| Changed)?;
    let parent = path.parent().filter(|p| p.is_absolute()).ok_or(Invalid)?;
    let name = path.file_name().ok_or(Invalid)?;
    let dir = open_dir(parent)?;
    let canonical = parent.canonicalize()?;
    let layout = c.layout();
    if [&layout.root, &layout.private, &layout.common]
        .iter()
        .any(|root| canonical.starts_with(root))
        || dir.metadata()?.mode() & 0o077 != 0
        || id(&dir)? != id(&open_dir(&canonical)?)?
    {
        return Err(Unsupported);
    }
    Ok((dir, name))
}

pub(super) fn load(c: &Checkout, path: &Path, max: usize) -> Result<Vec<u8>, Error> {
    let (dir, name) = location(c, path)?;
    let stamp = stat_at(&dir, name)?;
    if stamp.kind != Kind::File || stamp.len > max as u64 {
        return Err(Unsupported);
    }
    let file = open_beneath(&dir, Path::new(name))?;
    let meta = file.metadata()?;
    if meta.mode() & 0o077 != 0 || meta.nlink() != 1 || stat_of(&file)? != stamp {
        return Err(Unsupported);
    }
    let mut data = Vec::new();
    (&file).take(stamp.len + 1).read_to_end(&mut data)?;
    if data.len() as u64 != stamp.len || stat_of(&file)? != stamp || stat_at(&dir, name)? != stamp {
        return Err(Changed);
    }
    Ok(data)
}

pub(super) fn write(c: &Checkout, path: &Path, data: &[u8]) -> Result<(), Error> {
    let (dir, _) = location(c, path)?;
    let mut file = NamedTempFile::new_in(path.parent().ok_or(Invalid)?)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    let published = file.persist_noclobber(path).map_err(|_| Error::Recording)?;
    published.sync_all()?;
    dir.sync_all()?;
    Ok(())
}
