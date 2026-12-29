use super::{regular, Document, Error, Request, Result};
use crate::domain::{self, page, Binding, IMAGE_LIMIT, TEXT_LIMIT};
use keepdeck_fs::beneath::{stat_beneath, stat_of, Stat};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use url::Url;

/// Resolve once against the referring document. The caller must still confine
/// the decoded file path and walk it with open_beneath, never fs::read.
pub fn local_target(document: &Path, source: &str) -> Option<PathBuf> {
    let source = source.trim();
    if source.is_empty()
        || source.starts_with(['/', '?', '#'])
        || source.contains('\\')
        || source.chars().any(|c| c.is_ascii_control())
        || Url::parse(source) != Err(url::ParseError::RelativeUrlWithoutBase)
        || !document.is_absolute()
    {
        return None;
    }
    Url::from_file_path(document)
        .ok()?
        .join(source)
        .ok()?
        .to_file_path()
        .ok()
}

pub(super) struct Resources<'a> {
    request: &'a Request,
    doc: &'a Document,
    binding: &'a Binding,
    remaining_text: usize,
    remaining_data: usize,
    remaining_pixels: u64,
    attempts: usize,
    seen: BTreeMap<PathBuf, Stat>,
    enabled: bool,
}

impl<'a> Resources<'a> {
    pub fn new(request: &'a Request, doc: &'a Document, binding: &'a Binding) -> Self {
        let root = Path::new(&binding.directory.cwd);
        let enabled = root
            .canonicalize()
            .is_ok_and(|root| !(request.owner.unbounded)(&root));
        Self {
            request,
            doc,
            binding,
            remaining_text: (TEXT_LIMIT - doc.stat.len) as usize,
            remaining_data: page::MAX_DATA,
            remaining_pixels: 8_000_000,
            attempts: 0,
            seen: BTreeMap::new(),
            enabled,
        }
    }

    fn allowed(&self, path: &Path) -> bool {
        let Some(name) = path.to_str() else {
            return false;
        };
        name.len() <= 4096
            && super::normal(name)
            && domain::select(&(self.request.owner.roots)(), name).as_ref() == Ok(self.binding)
    }

    fn load(&mut self, base: &Path, source: &str, limit: usize) -> Option<(PathBuf, Vec<u8>)> {
        if !self.enabled
            || self.attempts >= page::MAX_RESOURCES
            || source.len() > 4096
            || self.request.check().is_err()
        {
            return None;
        }
        self.attempts += 1;
        let target = local_target(base, source)?;
        if !self.allowed(&target) {
            return None;
        }
        let relative = target.strip_prefix(&self.binding.directory.cwd).ok()?;
        let (mut file, stat) = regular(&self.doc.dir, relative).ok()?;
        if stat.len > limit as u64 || self.seen.get(&target).is_some_and(|s| *s != stat) {
            return None;
        }
        let mut bytes = vec![0; stat.len as usize];
        file.read_exact(&mut bytes).ok()?;
        if stat_of(&file).ok() != Some(stat) || !self.allowed(&target) {
            return None;
        }
        self.seen.insert(target.clone(), stat);
        Some((target, bytes))
    }

    pub fn stylesheet(&mut self, base: &Path, source: &str) -> Option<(PathBuf, String)> {
        let (path, bytes) = self.load(base, source, self.remaining_text)?;
        self.remaining_text -= bytes.len();
        Some((path, String::from_utf8(bytes).ok()?))
    }

    pub fn image(&mut self, base: &Path, source: &str) -> Option<String> {
        if self.remaining_pixels == 0 || self.remaining_data == 0 {
            return None;
        }
        let (_, bytes) = self.load(base, source, IMAGE_LIMIT as usize)?;
        let image = super::raster::decode(&bytes).ok()?;
        let pixels = u64::from(image.width) * u64::from(image.height);
        if pixels > self.remaining_pixels || image.src.len() > self.remaining_data {
            return None;
        }
        self.remaining_pixels -= pixels;
        self.remaining_data -= image.src.len();
        Some(image.src)
    }

    pub fn finish(&self) -> Result<()> {
        for (path, stat) in &self.seen {
            if !self.allowed(path) {
                return Err(Error::Denied);
            }
            let relative = path
                .strip_prefix(&self.binding.directory.cwd)
                .map_err(|_| Error::Denied)?;
            if stat_beneath(&self.doc.dir, relative).ok() != Some(*stat) {
                return Err(Error::Changed);
            }
        }
        Ok(())
    }
}
