//! External plugins are read once per scan. The manifest, resources and
//! protocol responses for a generation share that immutable set of bytes.
//! Restart replaces just one id. No request resolves an id against disk.

use crate::fs_beneath as fsb;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::http::{header, Request, Response, StatusCode};
use tauri::utils::mime_type::MimeType;
use tauri::{AppHandle, Manager as _, Runtime, Url};
use zip::ZipArchive;

use crate::plugin_permissions::{csp_connect_sources, host_environment};

/// The external tier's URI scheme. Must match `EXTERNAL_PLUGIN_SCHEME` in
/// `src/plugins/external/url.ts` — this is the single Rust source of the
/// literal, mirrored there.
pub const EXTERNAL_PLUGIN_SCHEME: &str = "kdplugin";

/// The manifest and the generation a caller must use for all of its assets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPluginRecord {
    /// Cosmetic location shown by diagnostics.
    pub dir_name: String,
    pub manifest_json: String,
    pub generation: String,
    /// Which of the two shapes this plugin is. Dev folders are always
    /// `Dev` by definition (see module docs); a `.kdplugin` file is
    /// `Archive` — it only appears here once it has passed
    /// [`validate_archive`].
    pub source: PluginSourceKind,
}

/// The two shapes an installed external plugin can take, as reported to TS.
/// Serializes to exactly `"archive"` / `"dev"` — the union
/// `src/ipc/plugins.ts`'s `InstalledPluginRecord.source` mirrors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginSourceKind {
    Archive,
    Dev,
}

type Files = BTreeMap<String, Vec<u8>>;

struct Snapshot {
    retained_bytes: u64,
    record: InstalledPluginRecord,
    files: Files,
}

#[derive(Default)]
pub struct PluginSources(Mutex<HashMap<String, Arc<Snapshot>>>);

/// Zip-bomb / abuse guards, mirrored from the packer
/// (`scripts/pack-plugin.mjs`'s `MAX_ENTRIES`/`MAX_FILE_BYTES`/
/// `MAX_TOTAL_BYTES`) so a container that packs there loads here: a
/// container over any of these caps is refused outright, no partial serve.
const MAX_ENTRIES: usize = 1000;
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 50 * 1024 * 1024;

/// The container-format revision this build understands, mirroring
/// `CONTAINER_FORMAT` in `scripts/pack-plugin.mjs`. A `container.json` with
/// a HIGHER format was written by a newer KeepDeck this build cannot safely
/// interpret and is refused outright, before anything else is read.
const CONTAINER_FORMAT: u64 = 1;

/// Read all of `entry`, refusing anything beyond [`MAX_FILE_BYTES`] actual
/// bytes — belt-and-suspenders alongside the size check [`validate_archive`]
/// already runs against each entry's DECLARED metadata size: this one bounds
/// the bytes actually read, in case content and metadata ever disagree.
fn read_capped(entry: &mut impl std::io::Read) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    entry.take(MAX_FILE_BYTES + 1).read_to_end(&mut buf).ok()?;
    (buf.len() as u64 <= MAX_FILE_BYTES).then_some(buf)
}

fn validate_entry_name(name: &str) -> Result<(), String> {
    if name.contains('\\') {
        return Err("backslash in an entry name".to_string());
    }
    if name.starts_with('/') {
        return Err("absolute (leading-`/`) entry name".to_string());
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err("drive-letter entry name".to_string());
    }
    if name.split('/').any(|segment| segment == "..") {
        return Err("\"..\" in an entry name".to_string());
    }
    Ok(())
}

/// Parse `container.json`'s `{ "format": N }` and return `N`. Anything else
/// — invalid UTF-8/JSON, not an object, a missing or non-numeric `format`
/// field — is rejected with a reason naming what's wrong.
fn container_format(bytes: &[u8]) -> Result<u64, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("not valid UTF-8 ({e})"))?;
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("not valid JSON ({e})"))?;
    value
        .get("format")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| "missing or non-numeric \"format\" field".to_string())
}

/// The entry count the End Of Central Directory record DECLARES — read
/// raw, without going through [`ZipArchive`]. This is the one number the
/// crate cannot provide faithfully: it resolves the central directory into
/// a name-keyed map as it parses, so two entries sharing a name silently
/// collapse into one before [`ZipArchive::len`] ever sees them. Comparing
/// this declared count against the crate's DEDUPLICATED count is therefore
/// a complete duplicate-name detector (and catches a forged or truncated
/// central directory for free) while keeping the custom parsing surface to
/// one fixed-size record — no walking of per-entry records at all.
///
/// Bounded and seek-based: reads at most the EOCD record plus the maximal
/// zip comment (64 KiB) from the file tail. ZIP64 is refused outright: a
/// container capped at [`MAX_ENTRIES`]/[`MAX_TOTAL_BYTES`] can never need
/// it, so the sentinel values only ever mean someone is probing the parser.
/// Anything that doesn't parse as a well-formed, single-disk EOCD is `Err`,
/// which [`validate_archive`] treats as a rejection — fail closed.
fn eocd_declared_entries(bytes: &[u8]) -> Result<u64, String> {
    use std::io::{Seek, SeekFrom};

    const EOCD_SIG: [u8; 4] = *b"PK\x05\x06";
    const EOCD_LEN: u64 = 22;
    const MAX_COMMENT_LEN: u64 = 65535;
    const ZIP64_U16: u16 = 0xffff;
    const ZIP64_U32: u32 = 0xffff_ffff;

    let mut file = std::io::Cursor::new(bytes);
    let file_len = bytes.len() as u64;
    if file_len < EOCD_LEN {
        return Err("too small to be a zip archive".to_string());
    }

    let tail_len = (EOCD_LEN + MAX_COMMENT_LEN).min(file_len);
    let tail_start = file_len - tail_len;
    file.seek(SeekFrom::Start(tail_start))
        .map_err(|e| format!("seek failed ({e})"))?;
    let mut tail = vec![0u8; tail_len as usize];
    file.read_exact(&mut tail)
        .map_err(|e| format!("read failed ({e})"))?;

    const CENTRAL_SIG: [u8; 4] = *b"PK\x01\x02";

    // Scan backward for a candidate EOCD whose comment length reaches EOF AND
    // whose declared central-directory offset points at a real central-
    // directory file header. The second check is what keeps a FORGED trailing
    // EOCD (appended after a real archive, its comment sized to reach EOF)
    // from being trusted: the `zip` crate this count cross-checks against
    // rejects such a record and falls back to the true, earlier EOCD, so
    // without the CDFH check our finder and the crate could desync and the
    // duplicate-entry guard (declared vs deduplicated count) would be
    // defeated. Requiring the offset -> CDFH makes both select the same EOCD.
    for i in (0..=tail.len() - EOCD_LEN as usize).rev() {
        if tail[i..i + 4] != EOCD_SIG {
            continue;
        }
        // Relaxed like the `zip` crate: the comment must not OVERSHOOT the
        // file, but trailing garbage after it is tolerated (the crate does
        // the same). Disambiguation between multiple candidates is the
        // offset->CDFH probe below, not an exact comment length — which is
        // also what keeps us selecting the same EOCD the crate does.
        let comment_len = u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize;
        if i + EOCD_LEN as usize + comment_len > tail.len() {
            continue;
        }
        let disk = u16::from_le_bytes([tail[i + 4], tail[i + 5]]);
        let entries_this_disk = u16::from_le_bytes([tail[i + 8], tail[i + 9]]);
        let total_entries = u16::from_le_bytes([tail[i + 10], tail[i + 11]]);
        let central_dir_size =
            u32::from_le_bytes([tail[i + 12], tail[i + 13], tail[i + 14], tail[i + 15]]);
        let central_dir_offset =
            u32::from_le_bytes([tail[i + 16], tail[i + 17], tail[i + 18], tail[i + 19]]);
        if total_entries == ZIP64_U16
            || central_dir_size == ZIP64_U32
            || central_dir_offset == ZIP64_U32
        {
            return Err("ZIP64 containers are not supported".to_string());
        }
        if disk != 0 || entries_this_disk != total_entries {
            return Err("multi-disk zip archives are not supported".to_string());
        }
        // Verify the central directory actually starts where this EOCD says.
        // An empty archive (0 entries, 0 size) legitimately has no CDFH, so
        // it's accepted without the signature probe.
        if total_entries == 0 {
            return Ok(0);
        }
        let cd_offset = central_dir_offset as u64;
        if cd_offset + 4 > file_len {
            continue; // offset past EOF — a forged record, keep scanning
        }
        let mut sig = [0u8; 4];
        file.seek(SeekFrom::Start(cd_offset))
            .map_err(|e| format!("seek failed ({e})"))?;
        file.read_exact(&mut sig)
            .map_err(|e| format!("read failed ({e})"))?;
        if sig == CENTRAL_SIG {
            return Ok(total_entries as u64);
        }
        // Offset didn't land on a header — not the real EOCD; keep scanning.
    }
    Err("no end-of-central-directory record found".to_string())
}

/// Parse the same bounded byte buffer for the EOCD and every entry.
fn validate_archive(bytes: &[u8]) -> Result<Files, String> {
    let declared = eocd_declared_entries(bytes)?;
    if declared > MAX_ENTRIES as u64 {
        return Err(format!(
            "{declared} entries exceeds the {MAX_ENTRIES}-entry cap"
        ));
    }

    let mut archive = ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("not a valid zip archive ({e})"))?;
    // The crate deduplicates names while parsing; the declared count doesn't.
    // Equality is therefore the whole duplicate check — after it, the
    // name-keyed view is faithful and everything else can go through it.
    if archive.len() as u64 != declared {
        return Err(format!(
            "central directory declares {declared} entries but {} distinct names parse — duplicate or forged entries",
            archive.len()
        ));
    }

    let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    for name in &names {
        if let Err(reason) = validate_entry_name(name) {
            return Err(format!("{name:?}: {reason}"));
        }
    }

    let mut total_bytes: u64 = 0;
    for name in &names {
        let entry = archive
            .by_name(name)
            .map_err(|e| format!("{name:?}: unreadable ({e})"))?;
        if entry.is_symlink() {
            return Err(format!("{name:?}: symlink entries are not allowed"));
        }
        let size = entry.size();
        if size > MAX_FILE_BYTES {
            return Err(format!(
                "{name:?}: {size} bytes exceeds the {MAX_FILE_BYTES}-byte per-file cap"
            ));
        }
        total_bytes = total_bytes.saturating_add(size);
        if total_bytes > MAX_TOTAL_BYTES {
            return Err(format!(
                "total uncompressed size exceeds the {MAX_TOTAL_BYTES}-byte cap"
            ));
        }
    }
    let mut files = Files::new();
    for name in names {
        let mut entry = archive.by_name(&name).map_err(|e| e.to_string())?;
        let data = read_capped(&mut entry).ok_or_else(|| format!("{name}: unreadable"))?;
        if data.len() as u64 != entry.size() {
            return Err(format!("{name}: size mismatch"));
        }
        files.insert(name, data);
    }
    let container = files
        .get("container.json")
        .ok_or("container.json: required entry is missing")?;
    let format = container_format(container)?;
    if format > CONTAINER_FORMAT {
        return Err(format!(
            "created by a newer KeepDeck (container format {format}, this build reads {CONTAINER_FORMAT})"
        ));
    }
    if !files.contains_key("manifest.json") {
        return Err("manifest.json: required entry is missing".into());
    }
    Ok(files)
}

/// Read a dev tree by descriptor. No component is followed through a
/// symlink. Charge actual bytes and every name, including directories.
fn dev_files(root: &fs::File) -> Option<Files> {
    let mut files = Files::new();
    let mut pending = vec![PathBuf::new()];
    let mut entries = MAX_ENTRIES;
    let mut budget = MAX_TOTAL_BYTES;
    while let Some(prefix) = pending.pop() {
        let dir = if prefix.as_os_str().is_empty() {
            root.try_clone().ok()?
        } else {
            fsb::open_beneath(root, &prefix).ok()?
        };
        let names = fsb::names_in(&dir, entries).ok()??;
        entries -= names.len();
        for name in names {
            let path = prefix.join(&name);
            match fsb::stat_at(&dir, &name).ok()?.kind {
                fsb::Kind::Dir => pending.push(path),
                fsb::Kind::File => {
                    let bytes = fsb::read_at(&dir, &name, budget.min(MAX_FILE_BYTES)).ok()??;
                    budget -= bytes.len() as u64;
                    files.insert(path.to_str()?.to_owned(), bytes);
                }
                _ => return None,
            }
        }
    }
    Some(files)
}

enum Candidate {
    Dev(fs::File),
    Archive(Files),
}

/// Read the identity before walking a dev tree. An invalid tree still
/// claims its id, so a lower-priority archive cannot inherit its consent.
fn read_package(
    root: &fs::File,
    name: &str,
    source: PluginSourceKind,
) -> Option<(String, Candidate)> {
    match source {
        PluginSourceKind::Dev => {
            let dir = fsb::open_at(root, name.as_ref(), libc::O_DIRECTORY).ok()?;
            let manifest = fsb::read_at(&dir, "manifest.json".as_ref(), MAX_FILE_BYTES).ok()??;
            Some((String::from_utf8(manifest).ok()?, Candidate::Dev(dir)))
        }
        PluginSourceKind::Archive => {
            let bytes =
                fsb::read_at(root, name.as_ref(), MAX_TOTAL_BYTES + MAX_FILE_BYTES).ok()??;
            let files = validate_archive(&bytes)
                .map_err(|why| log::warn!("kdplugin: {name}: {why}"))
                .ok()?;
            let raw = std::str::from_utf8(files.get("manifest.json")?)
                .ok()?
                .to_owned();
            Some((raw, Candidate::Archive(files)))
        }
    }
}

impl Candidate {
    fn snapshot(self, raw: &str) -> Option<Files> {
        match self {
            Self::Dev(dir) => {
                let files = dev_files(&dir)?;
                (files.get("manifest.json")?.as_slice() == raw.as_bytes()).then_some(files)
            }
            Self::Archive(files) => Some(files),
        }
    }
}

/// Include source identity as well as file contents. Length prefixes
/// distinguish changes of file boundaries, even for empty assets.
fn generation(dir: &str, source: PluginSourceKind, files: &Files) -> String {
    let mut hash = Sha256::new();
    hash.update([u8::from(source == PluginSourceKind::Dev)]);
    let mut add = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    add(dir.as_bytes());
    for (name, data) in files {
        add(name.as_bytes());
        add(data);
    }
    format!("{:x}", hash.finalize())
}

impl PluginSources {
    fn refresh(
        &self,
        root: Option<&Path>,
        reserved: &[String],
        only: Option<&str>,
        supported: std::ops::RangeInclusive<u64>,
    ) -> Result<Vec<InstalledPluginRecord>, String> {
        // The packer checks Number.isInteger after JSON parsing. An integral
        // decimal such as 98.0 names the same revision as 98.
        let supported = *supported.start() as f64..=*supported.end() as f64;
        // A single aggregate bound covers all selected packages, including
        // disabled ones. A targeted refresh also counts its live neighbours.
        let mut remaining = fsb::COPY_MAX_BYTES;
        if let Some(id) = only {
            let live = self.0.lock().map_err(|_| "plugin index unavailable")?;
            for (other, snapshot) in live.iter() {
                if other != id {
                    remaining = remaining.saturating_sub(snapshot.retained_bytes);
                }
            }
        }
        let mut selected = HashMap::new();
        let mut records = Vec::new();
        // The page can reserve additional ids. Even a direct command with an
        // empty list must never publish an external snapshot for a built-in.
        #[derive(serde::Deserialize)]
        struct Builtin {
            id: String,
        }
        let builtins: Vec<Builtin> =
            serde_json::from_str(include_str!("../../src/plugins/host/builtins.json"))
                .map_err(|e| format!("invalid built-in plugin catalog: {e}"))?;
        let mut claimed: HashSet<String> = builtins.into_iter().map(|entry| entry.id).collect();
        claimed.extend(reserved.iter().cloned());
        let dir = match root.map(fsb::open_dir).transpose() {
            Ok(dir) => dir,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("cannot open plugin directory: {e}")),
        };
        if let Some(dir) = dir {
            let names = fsb::names_in(&dir, MAX_ENTRIES)
                .map_err(|e| format!("cannot list plugin directory: {e}"))?
                .ok_or("too many plugin candidates")?;
            for source in [PluginSourceKind::Dev, PluginSourceKind::Archive] {
                // A tie rejects this id, including any lower-priority source.
                let mut candidates = HashMap::new();
                for name in &names {
                    let Some(name) = name.to_str() else { continue };
                    if source == PluginSourceKind::Archive && !name.ends_with(".kdplugin") {
                        continue;
                    }
                    let Some((raw, candidate)) = read_package(&dir, name, source) else {
                        continue;
                    };
                    let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
                        continue;
                    };
                    let Some(id) = json.get("id").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    if claimed.contains(id) || only.is_some_and(|wanted| wanted != id) {
                        continue;
                    }
                    let slot = match candidates.entry(id.to_owned()) {
                        std::collections::hash_map::Entry::Occupied(mut entry) => {
                            log::warn!("kdplugin: ambiguous {source:?} id {id}");
                            entry.insert(None);
                            continue;
                        }
                        std::collections::hash_map::Entry::Vacant(entry) => entry.insert(None),
                    };
                    let compatible = json
                        .get("minApiVersion")
                        .and_then(|v| v.as_f64())
                        .is_some_and(|v| v.fract() == 0.0 && supported.contains(&v));
                    let files = if compatible {
                        let Some(files) = candidate.snapshot(&raw) else {
                            log::warn!("kdplugin: rejected source for {id}");
                            continue;
                        };
                        files
                    } else {
                        // Only the diagnostic record crosses to the page.
                        Files::from([("manifest.json".into(), raw.as_bytes().to_vec())])
                    };
                    // Charge the returned manifest, the retained copy and all
                    // asset names and bytes before keeping the candidate.
                    let retained_bytes = (raw.len() as u64) * 2
                        + files
                            .iter()
                            .map(|(key, value)| (key.len() + value.len()) as u64)
                            .sum::<u64>();
                    remaining = remaining
                        .checked_sub(retained_bytes)
                        .ok_or("plugin snapshots exceed the aggregate byte limit")?;
                    let record = InstalledPluginRecord {
                        dir_name: name.to_owned(),
                        manifest_json: raw,
                        generation: generation(name, source, &files),
                        source,
                    };
                    *slot = Some((record, compatible.then_some(files), retained_bytes));
                }
                for (id, candidate) in candidates {
                    claimed.insert(id.clone());
                    let Some((record, files, retained_bytes)) = candidate else {
                        continue;
                    };
                    records.push(record.clone());
                    if let Some(files) = files {
                        selected.insert(
                            id,
                            Arc::new(Snapshot {
                                record,
                                files,
                                retained_bytes,
                            }),
                        );
                    }
                }
            }
        }
        records.sort_by(|a, b| {
            (a.source == PluginSourceKind::Archive, &a.dir_name)
                .cmp(&(b.source == PluginSourceKind::Archive, &b.dir_name))
        });
        let mut live = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(id) = only {
            live.remove(id);
            live.extend(selected);
        } else {
            *live = selected;
        }
        Ok(records)
    }

    fn resolve(&self, id: &str, generation: &str) -> Option<Arc<Snapshot>> {
        let live = self.0.lock().ok()?;
        live.get(id)
            .filter(|s| s.record.generation == generation)
            .cloned()
    }
}

#[tauri::command(async)]
pub fn plugins_scan(
    sources: tauri::State<'_, PluginSources>,
    builtin_ids: Vec<String>,
    only_id: Option<String>,
    min_api_version: u64,
    api_version: u64,
) -> Result<Vec<InstalledPluginRecord>, String> {
    let root = crate::paths::keepdeck_home().map(|home| home.join("plugins"));
    sources.refresh(
        root.as_deref(),
        &builtin_ids,
        only_id.as_deref(),
        min_api_version..=api_version,
    )
}

#[tauri::command(async)]
pub fn plugin_external_resource_path(
    sources: tauri::State<'_, PluginSources>,
    id: String,
    generation: String,
    relative: String,
) -> Option<String> {
    let package = sources.resolve(&id, &generation)?;
    let root = crate::paths::keepdeck_home()?.join("plugin-resources");
    external_resource_path_in(&package, &root, &id, &relative)
        .map(|p| p.to_string_lossy().into_owned())
}

/// Materialize the selected bytes for native consumers. A later generation
/// cannot overwrite a path already handed to a running process.
fn external_resource_path_in(
    package: &Snapshot,
    root: &Path,
    id: &str,
    relative: &str,
) -> Option<PathBuf> {
    if !plain_segments(relative) || !plain_segments(id) || id.contains('/') {
        return None;
    }
    let bytes = package.files.get(&format!("resources/{relative}"))?;
    let path = Path::new(id)
        .join(&package.record.generation)
        .join(relative);
    fs::create_dir_all(root).ok()?;
    let mut dir = fsb::open_dir(root).ok()?;
    for name in path.parent()?.iter() {
        if let Err(e) = fsb::make_dir_at(&dir, name, fsb::DIR_MODE) {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return None;
            }
        }
        dir = fsb::open_at(&dir, name, libc::O_DIRECTORY).ok()?;
    }
    let name = path.file_name()?;
    let tmp = fsb::temporary_beside(name);
    let staged = fsb::stage_at(&dir, &tmp, bytes, fsb::FILE_MODE).ok()?;
    if fsb::publish_at(&dir, &staged.name, name, fsb::Publish::Replace).is_err() {
        let _ = fsb::remove_at(&dir, &staged.name, false);
        return None;
    }
    Some(root.join(path))
}

/// `/`-separated plain path segments: no empties, no `.`/`..`, no
/// backslashes — the grammar both webview-supplied inputs above must fit.
fn plain_segments(value: &str) -> bool {
    !value.is_empty()
        && !value.contains('\\')
        && value
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// Resolve a Resource-dir-relative path to an absolute file path, `None`
/// when absent. Backs `ctx.resources.path` for BUILT-IN plugins: in a
/// bundle their built dirs ship as real files under `Resources/plugins/`;
/// in dev the Resource base is `src-tauri/`, so the caller points into the
/// source tree (`../plugins/<dir>/resources/...`). Resolution only — no
/// contents cross this boundary, and the webview is the same trust domain
/// that could read these files through its own asset scope anyway.
#[tauri::command]
pub fn plugin_resource_path<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    path: String,
) -> Option<String> {
    use tauri::Manager as _;
    let resolved = app
        .path()
        .resolve(path, tauri::path::BaseDirectory::Resource)
        .ok()?;
    let canonical = resolved.canonicalize().ok()?;
    canonical
        .is_file()
        .then(|| canonical.to_string_lossy().into_owned())
}

const MAIN_HTML_PATH: &str = "__main__.html";

/// Relative module imports stay inside the selected generation.
const MAIN_HTML_BODY: &[u8] =
    b"<!doctype html><meta charset=\"utf-8\"><script type=\"module\" src=\"./main.js\"></script>";

pub fn handle_request(
    sources: &PluginSources,
    window_origin: &str,
    request: &Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let fail = |status| respond(window_origin, status, None, None, Vec::new());
    let Some(host) = request.uri().host().filter(|h| !h.is_empty()) else {
        return fail(StatusCode::BAD_REQUEST);
    };
    let path = request.uri().path().trim_start_matches('/');
    let Some((generation, relative)) = path.split_once('/') else {
        return fail(StatusCode::NOT_FOUND);
    };
    let Some(package) = sources.resolve(host, generation) else {
        return fail(StatusCode::NOT_FOUND);
    };
    if !plain_segments(relative) {
        return fail(StatusCode::FORBIDDEN);
    }
    let body = if relative == MAIN_HTML_PATH {
        MAIN_HTML_BODY.to_vec()
    } else if let Some(bytes) = package.files.get(relative) {
        bytes.clone()
    } else {
        return fail(StatusCode::NOT_FOUND);
    };
    let content_type = content_type_for(relative);
    let csp = renders_as_document(&content_type).then(|| csp_for(&package.record.manifest_json));
    respond(
        window_origin,
        StatusCode::OK,
        csp.as_deref(),
        Some(&content_type),
        body,
    )
}

/// Build one response, always attaching the headers every branch of
/// [`handle_request`] must carry regardless of success or failure: CORS
/// (scoped to the requesting window, matching how `crates/tauri`'s own
/// "asset" protocol behaves rather than a blanket `*`) and `no-cache` (see
/// [`handle_request`]'s doc comment).
fn respond(
    origin: &str,
    status: StatusCode,
    csp: Option<&str>,
    content_type: Option<&str>,
    body: Vec<u8>,
) -> Response<Vec<u8>> {
    let mut builder = Response::builder()
        .status(status)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin)
        .header(header::CACHE_CONTROL, "no-cache");
    if let Some(content_type) = content_type {
        builder = builder.header(header::CONTENT_TYPE, content_type);
    }
    if let Some(csp) = csp {
        builder = builder.header(header::CONTENT_SECURITY_POLICY, csp);
    }
    // Build fallibly: a header value the http crate rejects (e.g. a CR/LF a
    // hostile manifest smuggled into the CSP) must not panic the whole
    // webview — drop to a bare, self-only response instead. The CSP is
    // additionally sanitized upstream (`csp_for` skips non-hostname domains),
    // so this is defense in depth, not the primary guard.
    match builder.body(body) {
        Ok(response) => response,
        Err(_) => Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "null")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(Vec::new())
            .expect("the minimal fallback response is always valid"),
    }
}

/// Content-Type from the file extension. `tauri_utils::MimeType` covers the
/// web-code types (`.js`/`.mjs` -> `text/javascript` matters — an ES module
/// won't execute under the wrong MIME in a strict context), but its fallback
/// for ANY unrecognized suffix is `text/html`, which silently breaks strict
/// consumers of plugin assets (`.wasm` rejected by `instantiateStreaming`,
/// fonts, source maps). So the common binary asset types are mapped
/// explicitly first, and the true fallback is `application/octet-stream` —
/// never `text/html` for a file we don't recognize.
fn content_type_for(relative: &str) -> String {
    let ext = relative
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        // A recognized web-code/text type -> tauri_utils; anything else it
        // doesn't know becomes octet-stream, not the misleading text/html.
        _ => {
            return match MimeType::parse_from_uri(relative) {
                MimeType::Html if ext != "html" && ext != "htm" => {
                    "application/octet-stream".to_string()
                }
                other => other.to_string(),
            };
        }
    }
    .to_string()
}

/// Whether this `Content-Type` makes the webview parse the body as a
/// *document* — one that can run script and reach the network, and therefore
/// must carry the plugin's CSP. Keyed on the computed type rather than the
/// path suffix: `content_type_for` decides what the body is served AS, and
/// that is what the webview acts on. `image/svg+xml` counts — an SVG framed
/// or navigated to (as opposed to loaded through `<img>`, where script never
/// runs) is a scriptable document in the plugin's own origin.
///
/// Parameters are stripped before matching: a `Content-Type` may legitimately
/// carry `; charset=…`, and a missed match here silently drops the CSP.
fn renders_as_document(content_type: &str) -> bool {
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    matches!(essence.as_str(), "text/html" | "image/svg+xml")
}

/// The CSP for a document response — the Figma `networkAccess` model: the
/// plugin realm's network reach is exactly what its manifest declared, no
/// more. `connect-src` is `'self'` plus the sources the declaration resolves
/// to (`plugin_permissions::csp_connect_sources`, the same resolution the
/// HTTP service and downloads admit by): a literal domain as both schemes,
/// an origin a declared variable chose as itself. A dev-folder manifest
/// never passed TS validation, so whatever does not resolve — a value with
/// a space, `;` or CR/LF included — is dropped, never spliced in.
fn csp_for(manifest_json: &str) -> String {
    let mut connect_src = String::from("'self'");
    for source in csp_connect_sources(manifest_json, host_environment()) {
        connect_src.push(' ');
        connect_src.push_str(&source);
    }
    format!(
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
         connect-src {connect_src}; img-src 'self' data:"
    )
}

/// The requesting webview's current origin (`scheme://host[:port]`), used as
/// [`handle_request`]'s `Access-Control-Allow-Origin`. Computed fresh per
/// request (a webview can navigate) from the live `Webview`'s URL via the
/// stable `get_webview_window` (the singular `get_webview` needs the
/// `unstable` Cargo feature, which this crate doesn't enable). Falls back to
/// `"null"` — a legal, fail-closed `Origin`/ACAO value — when the webview
/// can't be found (shouldn't happen: the request came FROM it) or its URL
/// has no host (a `data:`/`about:` page, which never requests plugin
/// files in practice).
pub fn window_origin<R: Runtime>(app_handle: &AppHandle<R>, webview_label: &str) -> String {
    app_handle
        .get_webview_window(webview_label)
        .and_then(|webview| webview.url().ok())
        .and_then(|url| origin_of(&url))
        .unwrap_or_else(|| "null".to_string())
}

/// `scheme://host[:port]` for `url`, or `None` if it has no host (e.g. a
/// `data:` URL). Hand-built rather than via `Url::origin()` — that method
/// returns an OPAQUE origin (serializing to the literal string `"null"`) for
/// schemes the WHATWG spec doesn't special-case, which includes bespoke
/// schemes like `tauri:`/`kdplugin:`; reading scheme/host/port straight off
/// the URL avoids that trap.
fn origin_of(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    /// A unique temp plugins-root per test (std-only; no tempfile dependency).
    fn temp_root() -> PathBuf {
        std::env::temp_dir().join(format!(
            "kd-plugins-fs-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn manifest(id: &str) -> String {
        format!(
            r#"{{"id":"{id}","name":"n","version":"0.0.1","minApiVersion":98,"capabilities":[]}}"#
        )
    }

    /// Build a `.kdplugin` at `path` from `(name, content)` entries, STORED
    /// (uncompressed) — the same on-disk shape `scripts/pack-plugin.mjs`
    /// writes. `zip`'s writer half is unconditional (not feature-gated, see
    /// `Cargo.toml`'s comment on the dependency), so this needs nothing
    /// beyond what the production code already pulls in.
    fn write_container(path: &Path, entries: &[(String, Vec<u8>)]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            zip.start_file(name.as_str(), options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    /// A minimal, fully VALID container's entries: `container.json` at
    /// format 1, plus a manifest declaring `id`. Individual tests push more
    /// entries on top, or build their own from scratch, to probe one
    /// violation at a time.
    fn valid_container_entries(id: &str) -> Vec<(String, Vec<u8>)> {
        vec![
            ("container.json".to_string(), br#"{"format":1}"#.to_vec()),
            ("manifest.json".to_string(), manifest(id).into_bytes()),
        ]
    }

    /// A hand-rolled minimal STORED zip byte builder, ported from the same
    /// fixed, tiny algorithm `scripts/pack-plugin.mjs` uses (local headers +
    /// central directory + EOCD, no compression) — used ONLY where `zip`'s
    /// own writer refuses to produce the bytes we need to test against (it
    /// rejects a duplicate filename at `start_file` time, which is exactly
    /// the pathological case `validate_archive`'s duplicate guard exists
    /// for). Every other test builds containers through the real crate's
    /// writer via [`write_container`].
    fn raw_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        fn crc32(data: &[u8]) -> u32 {
            let mut crc = 0xFFFF_FFFFu32;
            for &byte in data {
                crc ^= byte as u32;
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
                }
            }
            !crc
        }

        let mut locals = Vec::new();
        let mut centrals = Vec::new();
        let mut offset: u32 = 0;
        for (name, data) in entries {
            let name_bytes = name.as_bytes();
            let crc = crc32(data);

            let mut local = Vec::new();
            local.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            local.extend_from_slice(&20u16.to_le_bytes()); // version needed
            local.extend_from_slice(&0x0800u16.to_le_bytes()); // flags: UTF-8 names
            local.extend_from_slice(&0u16.to_le_bytes()); // method: stored
            local.extend_from_slice(&0u32.to_le_bytes()); // time+date
            local.extend_from_slice(&crc.to_le_bytes());
            local.extend_from_slice(&(data.len() as u32).to_le_bytes());
            local.extend_from_slice(&(data.len() as u32).to_le_bytes());
            local.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            local.extend_from_slice(&0u16.to_le_bytes()); // extra length
            local.extend_from_slice(name_bytes);
            local.extend_from_slice(data);

            let mut central = Vec::new();
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes()); // version made by
            central.extend_from_slice(&20u16.to_le_bytes()); // version needed
            central.extend_from_slice(&0x0800u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes()); // extra length
            central.extend_from_slice(&0u16.to_le_bytes()); // comment length
            central.extend_from_slice(&0u16.to_le_bytes()); // disk number start
            central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name_bytes);

            offset += local.len() as u32;
            locals.push(local);
            centrals.push(central);
        }

        let central_start = offset;
        let central_bytes: Vec<u8> = centrals.concat();

        let mut eocd = Vec::new();
        eocd.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        eocd.extend_from_slice(&0u32.to_le_bytes()); // disk numbers
        eocd.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        eocd.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        eocd.extend_from_slice(&(central_bytes.len() as u32).to_le_bytes());
        eocd.extend_from_slice(&central_start.to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes()); // comment length

        let mut out = Vec::new();
        for local in locals {
            out.extend_from_slice(&local);
        }
        out.extend_from_slice(&central_bytes);
        out.extend_from_slice(&eocd);
        out
    }

    fn scan(root: &Path) -> Vec<InstalledPluginRecord> {
        PluginSources::default()
            .refresh(Some(root), &[], None, 98..=98)
            .unwrap()
    }

    fn resolve(root: &Path, id: &str) -> Option<InstalledPluginRecord> {
        scan(root).into_iter().find(|r| {
            let manifest: serde_json::Value = serde_json::from_str(&r.manifest_json).unwrap();
            manifest["id"] == id
        })
    }

    // ---- scan ----

    #[test]
    fn missing_plugins_dir_scans_empty() {
        assert_eq!(scan(&temp_root()), Vec::new());
    }

    #[test]
    fn scans_two_plugins_sorted_by_folder_name() {
        let root = temp_root();
        write(&root.join("zeta/manifest.json"), &manifest("zeta.plugin"));
        write(&root.join("alpha/manifest.json"), &manifest("alpha.plugin"));

        let found = scan(&root);

        assert_eq!(found.len(), 2);
        assert_eq!(found[0].dir_name, "alpha");
        assert_eq!(found[1].dir_name, "zeta");
    }

    #[test]
    fn broken_json_manifest_is_skipped_not_fatal() {
        let root = temp_root();
        write(&root.join("broken/manifest.json"), "not json at all");
        write(&root.join("good/manifest.json"), &manifest("good.plugin"));

        let found = scan(&root);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].dir_name, "good");
    }

    #[test]
    fn folder_without_a_manifest_file_is_skipped() {
        let root = temp_root();
        fs::create_dir_all(root.join("empty")).unwrap();
        write(&root.join("good/manifest.json"), &manifest("good.plugin"));

        let found = scan(&root);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].dir_name, "good");
    }

    #[test]
    fn manifest_raw_bytes_are_preserved_verbatim() {
        let root = temp_root();
        let raw = manifest("verbatim.plugin");
        write(&root.join("only/manifest.json"), &raw);

        let found = scan(&root);

        assert_eq!(found[0].manifest_json, raw);
    }

    // ---- resolve (id -> folder) ----

    #[test]
    fn resolve_finds_the_folder_by_manifest_id_not_folder_name() {
        let root = temp_root();
        write(
            &root.join("weird-folder-name/manifest.json"),
            &manifest("real.id"),
        );

        assert_eq!(
            resolve(&root, "real.id").map(|r| r.dir_name),
            Some("weird-folder-name".to_string())
        );
    }

    #[test]
    fn resolve_is_none_for_an_unknown_id() {
        let root = temp_root();
        write(&root.join("a/manifest.json"), &manifest("a.plugin"));
        assert_eq!(resolve(&root, "nope").map(|r| r.dir_name), None);
    }

    #[test]
    fn duplicate_manifest_id_rejects_both_folders() {
        let root = temp_root();
        // "alpha" sorts before "zeta"; both manifests declare the same id.
        write(&root.join("zeta/manifest.json"), &manifest("dup.id"));
        write(&root.join("alpha/manifest.json"), &manifest("dup.id"));

        assert_eq!(resolve(&root, "dup.id").map(|r| r.dir_name), None);
    }

    #[test]
    fn resolve_is_none_when_the_plugins_root_folder_does_not_exist() {
        assert_eq!(resolve(&temp_root(), "anything"), None);
    }

    // ---- container validation (validate_archive) ----

    #[test]
    fn valid_container_is_scanned_with_its_manifest_preserved_verbatim() {
        let root = temp_root();
        let raw = manifest("packed.plugin");
        write_container(
            &root.join("Packed.kdplugin"),
            &valid_container_entries("packed.plugin"),
        );

        let found = scan(&root);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].dir_name, "Packed.kdplugin");
        assert_eq!(found[0].manifest_json, raw);
        assert_eq!(found[0].source, PluginSourceKind::Archive);
    }

    #[test]
    fn dev_folders_precede_archives_and_each_tier_is_sorted() {
        let root = temp_root();
        write_container(
            &root.join("zeta.kdplugin"),
            &valid_container_entries("zeta.archive"),
        );
        write_container(
            &root.join("alpha.kdplugin"),
            &valid_container_entries("alpha.archive"),
        );
        write(&root.join("bravo/manifest.json"), &manifest("bravo.dev"));

        let found = scan(&root);

        assert_eq!(
            found
                .iter()
                .map(|r| r.dir_name.as_str())
                .collect::<Vec<_>>(),
            vec!["bravo", "alpha.kdplugin", "zeta.kdplugin"]
        );
    }

    #[test]
    fn container_format_newer_than_this_build_is_skipped_with_the_exact_reason() {
        let root = temp_root();
        let path = root.join("newer.kdplugin");
        write_container(
            &path,
            &[
                ("container.json".to_string(), br#"{"format":2}"#.to_vec()),
                (
                    "manifest.json".to_string(),
                    manifest("newer.plugin").into_bytes(),
                ),
            ],
        );

        assert_eq!(
            validate_archive(&fs::read(&path).unwrap()),
            Err("created by a newer KeepDeck (container format 2, this build reads 1)".to_string())
        );
        assert_eq!(scan(&root), Vec::new());
    }

    #[test]
    fn missing_container_json_is_skipped() {
        let root = temp_root();
        let path = root.join("no-container.kdplugin");
        write_container(
            &path,
            &[("manifest.json".to_string(), manifest("x").into_bytes())],
        );

        assert!(validate_archive(&fs::read(&path).unwrap()).is_err());
        assert_eq!(scan(&root), Vec::new());
    }

    #[test]
    fn missing_manifest_json_is_skipped() {
        let root = temp_root();
        let path = root.join("no-manifest.kdplugin");
        write_container(
            &path,
            &[("container.json".to_string(), br#"{"format":1}"#.to_vec())],
        );

        assert!(validate_archive(&fs::read(&path).unwrap()).is_err());
        assert_eq!(scan(&root), Vec::new());
    }

    #[test]
    fn dotdot_entry_name_is_skipped() {
        let root = temp_root();
        let path = root.join("evil.kdplugin");
        let mut entries = valid_container_entries("evil.plugin");
        entries.push(("../escape.txt".to_string(), b"boo".to_vec()));
        write_container(&path, &entries);

        let err = validate_archive(&fs::read(&path).unwrap()).unwrap_err();
        assert!(err.contains(".."), "expected a \"..\" reason, got: {err}");
        assert_eq!(scan(&root), Vec::new());
    }

    #[test]
    fn duplicate_entry_name_is_skipped() {
        let root = temp_root();
        let path = root.join("dup.kdplugin");
        let manifest_json = manifest("dup.plugin");
        // `zip`'s own writer refuses a duplicate filename outright, so a
        // duplicate entry table has to be forged at the byte level — see
        // `raw_stored_zip`.
        let bytes = raw_stored_zip(&[
            ("container.json", br#"{"format":1}"#),
            ("manifest.json", manifest_json.as_bytes()),
            ("index.js", b"1"),
            ("index.js", b"2"),
        ]);
        fs::create_dir_all(&root).unwrap();
        fs::write(&path, bytes).unwrap();

        let err = validate_archive(&fs::read(&path).unwrap()).unwrap_err();
        assert!(
            err.contains("duplicate"),
            "expected a duplicate reason, got: {err}"
        );
        assert_eq!(scan(&root), Vec::new());
    }

    #[test]
    fn oversized_file_entry_is_skipped() {
        let root = temp_root();
        let path = root.join("huge.kdplugin");
        let mut entries = valid_container_entries("huge.plugin");
        entries.push((
            "huge.bin".to_string(),
            vec![0u8; (MAX_FILE_BYTES + 1) as usize],
        ));
        write_container(&path, &entries);

        let err = validate_archive(&fs::read(&path).unwrap()).unwrap_err();
        assert!(
            err.contains("per-file cap"),
            "expected a per-file-cap reason, got: {err}"
        );
        assert_eq!(scan(&root), Vec::new());
    }

    #[test]
    fn total_uncompressed_size_over_the_cap_is_skipped() {
        let root = temp_root();
        let path = root.join("bloated.kdplugin");
        let mut entries = valid_container_entries("bloated.plugin");
        // Three files just under the per-file cap comfortably clear the
        // smaller total cap without tripping the per-file one individually.
        for i in 0..3 {
            entries.push((format!("f{i}.bin"), vec![0u8; MAX_FILE_BYTES as usize]));
        }
        write_container(&path, &entries);

        let err = validate_archive(&fs::read(&path).unwrap()).unwrap_err();
        assert!(
            err.contains("total"),
            "expected a total-size reason, got: {err}"
        );
        assert_eq!(scan(&root), Vec::new());
    }

    #[test]
    fn too_many_entries_is_skipped() {
        let root = temp_root();
        let path = root.join("swarm.kdplugin");
        let mut entries = valid_container_entries("swarm.plugin");
        for i in 0..1000 {
            entries.push((format!("f{i}.txt"), Vec::new()));
        }
        write_container(&path, &entries);

        let err = validate_archive(&fs::read(&path).unwrap()).unwrap_err();
        assert!(
            err.contains("entry cap"),
            "expected an entry-cap reason, got: {err}"
        );
        assert_eq!(scan(&root), Vec::new());
    }

    #[test]
    fn symlink_entry_is_skipped() {
        let root = temp_root();
        let path = root.join("linked.kdplugin");
        fs::create_dir_all(root.clone()).unwrap();
        let file = fs::File::create(&path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("container.json", options).unwrap();
        zip.write_all(br#"{"format":1}"#).unwrap();
        zip.start_file("manifest.json", options).unwrap();
        zip.write_all(manifest("linked.plugin").as_bytes()).unwrap();
        zip.add_symlink("escape", "../../etc/passwd", options)
            .unwrap();
        zip.finish().unwrap();

        let err = validate_archive(&fs::read(&path).unwrap()).unwrap_err();
        assert!(
            err.contains("symlink"),
            "expected a symlink reason, got: {err}"
        );
        assert_eq!(scan(&root), Vec::new());
    }

    // ---- archive vs dev resolve ----

    #[test]
    fn scan_accepts_integral_api_revisions_in_either_json_number_form() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let sources = PluginSources::default();
        write(&root.join("dev/main.js"), "entry");
        for (number, allowed) in [("98", true), ("98.0", true), ("98.5", false)] {
            let raw = manifest("test.id").replace(":98,", &format!(":{number},"));
            write(&root.join("dev/manifest.json"), &raw);
            // A fraction inside the range must still fail the integer check.
            let records = sources.refresh(Some(root), &[], None, 98..=99).unwrap();
            assert_eq!(records.len(), 1);
            let live = sources.resolve("test.id", &records[0].generation);
            assert_eq!(live.is_some(), allowed, "minApiVersion {number}");
        }
    }

    #[test]
    fn selected_generation_binds_script_and_csp_and_restart_only_updates_one_plugin() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let sources = PluginSources::default();
        let mut archive = valid_container_entries("dup.id");
        archive.push(("main.js".into(), b"archive".to_vec()));
        write_container(&root.join("packed.kdplugin"), &archive);
        let dev = manifest("dup.id").replace(
            r#""capabilities":[]"#,
            r#""capabilities":[{"kind":"net","domains":["dev.example"]}]"#,
        );
        write(&root.join("dev/manifest.json"), &dev);
        write(&root.join("dev/main.js"), "dev");
        write(&root.join("other/manifest.json"), &manifest("other.id"));
        write(&root.join("other/main.js"), "running");
        let records = sources.refresh(Some(root), &[], None, 98..=98).unwrap();
        assert_eq!(records.len(), 2);
        let before = &records[0].generation;
        let other = &records[1].generation;
        let fetch = |id: &str, generation: &str, path: &str| {
            let req = get(&format!("kdplugin://{id}/{generation}/{path}"));
            handle_request(&sources, "tauri://localhost", &req)
        };

        write(&root.join("other/main.js"), "later");
        write(&root.join("dev/main.js"), "changed");
        assert_eq!(fetch("dup.id", before, "main.js").body(), b"dev");
        let doc = fetch("dup.id", before, MAIN_HTML_PATH);
        assert!(doc.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("https://dev.example"));
        assert!(std::str::from_utf8(doc.body())
            .unwrap()
            .contains("./main.js"));
        assert_eq!(
            handle_request(
                &sources,
                "tauri://localhost",
                &get("kdplugin://dup.id/main.js")
            )
            .status(),
            StatusCode::NOT_FOUND
        );

        let next = sources
            .refresh(Some(root), &[], Some("dup.id"), 98..=98)
            .unwrap();
        assert_ne!(before, &next[0].generation);
        assert_eq!(
            fetch("dup.id", before, "main.js").status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            fetch("dup.id", &next[0].generation, "main.js").body(),
            b"changed"
        );
        assert_eq!(fetch("other.id", other, "main.js").body(), b"running");

        // A second dev claimant makes the id ambiguous. The archive must
        // not silently take over.
        write(&root.join("second/manifest.json"), &dev);
        assert!(sources
            .refresh(Some(root), &[], Some("dup.id"), 98..=98)
            .unwrap()
            .is_empty());
        assert_eq!(
            fetch("dup.id", &next[0].generation, "main.js").status(),
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn failed_root_scan_keeps_the_live_generation() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        write(&root.join("demo/manifest.json"), &manifest("demo.plugin"));
        let sources = PluginSources::default();
        let records = sources.refresh(Some(root), &[], None, 98..=98).unwrap();
        let wrong = root.join("demo/manifest.json");
        assert!(sources.refresh(Some(&wrong), &[], None, 98..=98).is_err());
        assert!(sources
            .resolve("demo.plugin", &records[0].generation)
            .is_some());
    }

    #[test]
    fn scan_command_reserves_shipped_ids_even_with_an_empty_list_from_the_page() {
        let root = crate::paths::keepdeck_home().unwrap().join("plugins");
        let app = tauri::test::mock_app();
        app.manage(PluginSources::default());
        let scan = |only| plugins_scan(app.state(), vec![], only, 98, 98).unwrap();
        write(
            &root.join("renamed/manifest.json"),
            &manifest("keepdeck.git"),
        );
        let archive = valid_container_entries("keepdeck.files");
        write_container(&root.join("other.kdplugin"), &archive);
        write(&root.join("git/manifest.json"), &manifest("demo.plugin"));
        let records = scan(None);
        assert_eq!(records.len(), 1);
        let first = &records[0].generation;
        let sources = app.state::<PluginSources>();
        assert!(sources.resolve("demo.plugin", first).is_some());

        let dev = Files::from([(
            "manifest.json".into(),
            manifest("keepdeck.git").into_bytes(),
        )]);
        let archive = archive.into_iter().collect();
        for (id, dir, kind, files) in [
            ("keepdeck.git", "renamed", PluginSourceKind::Dev, &dev),
            (
                "keepdeck.files",
                "other.kdplugin",
                PluginSourceKind::Archive,
                &archive,
            ),
        ] {
            assert!(scan(Some(id.into())).is_empty());
            let version = generation(dir, kind, files);
            let req = get(&format!("kdplugin://{id}/{version}/manifest.json"));
            assert_eq!(
                handle_request(&sources, "tauri://localhost", &req).status(),
                StatusCode::NOT_FOUND
            );
        }
        assert!(sources.resolve("demo.plugin", first).is_some());
        write(&root.join("git/main.js"), "updated");
        let updated = scan(Some("demo.plugin".into()));
        assert_eq!(updated.len(), 1);
        assert_ne!(&updated[0].generation, first);
        assert!(sources.resolve("demo.plugin", first).is_none());
        let req = get(&format!(
            "kdplugin://demo.plugin/{}/main.js",
            updated[0].generation
        ));
        assert_eq!(
            handle_request(&sources, "tauri://localhost", &req).body(),
            b"updated"
        );
    }

    #[test]
    fn archive_replacement_requires_rescan_and_incompatible_and_reserved_ids_never_serve() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let sources = PluginSources::default();
        let path = root.join("plugin.kdplugin");
        let mut entries = valid_container_entries("test.id");
        entries.push(("main.js".into(), b"before".to_vec()));
        write_container(&path, &entries);
        let first = sources.refresh(Some(root), &[], None, 98..=98).unwrap();
        let generation = &first[0].generation;
        entries[2].1 = b"after".to_vec();
        write_container(&path, &entries);
        let req = get(&format!("kdplugin://test.id/{generation}/main.js"));
        assert_eq!(
            handle_request(&sources, "tauri://localhost", &req).body(),
            b"before"
        );
        let next = sources.refresh(Some(root), &[], None, 98..=98).unwrap();
        assert_ne!(next[0].generation, *generation);
        assert_eq!(
            handle_request(&sources, "tauri://localhost", &req).status(),
            StatusCode::NOT_FOUND
        );
        assert!(sources
            .refresh(Some(root), &["test.id".into()], None, 98..=98)
            .unwrap()
            .is_empty());
        assert!(sources.resolve("test.id", &next[0].generation).is_none());
        let incompatible = sources.refresh(Some(root), &[], None, 99..=99).unwrap();
        assert_eq!(incompatible.len(), 1);
        assert!(sources
            .resolve("test.id", &incompatible[0].generation)
            .is_none());
        write_container(&root.join("duplicate.kdplugin"), &entries);
        assert!(sources
            .refresh(Some(root), &[], None, 98..=98)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn resolve_prefers_a_dev_folder_over_an_archive_with_the_same_id() {
        let root = temp_root();
        write_container(
            &root.join("packed.kdplugin"),
            &valid_container_entries("dup.id"),
        );
        write(&root.join("wip/manifest.json"), &manifest("dup.id"));

        let resolved = resolve(&root, "dup.id").expect("dup.id should resolve");
        assert_eq!(resolved.dir_name, "wip");
        assert_eq!(resolved.source, PluginSourceKind::Dev);
    }

    #[test]
    fn resolve_falls_back_to_an_archive_when_no_dev_folder_claims_the_id() {
        let root = temp_root();
        write_container(
            &root.join("packed.kdplugin"),
            &valid_container_entries("archive-only.id"),
        );

        let resolved = resolve(&root, "archive-only.id").expect("archive-only.id should resolve");
        assert_eq!(resolved.dir_name, "packed.kdplugin");
        assert_eq!(resolved.source, PluginSourceKind::Archive);
    }

    #[test]
    fn dev_scan_refuses_links_including_links_inside_the_tree_and_oversize_files() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        write(&root.join("demo/manifest.json"), &manifest("demo.plugin"));
        write(&root.join("demo/assets/ok.js"), "ok");
        // A broken dev package reserves its id even with a valid archive present.
        write_container(
            &root.join("other.kdplugin"),
            &valid_container_entries("demo.plugin"),
        );
        symlink("assets/ok.js", root.join("demo/main.js")).unwrap();
        symlink("demo", root.join("link")).unwrap();
        assert!(scan(root).is_empty());
        fs::remove_file(root.join("demo/main.js")).unwrap();
        assert_eq!(scan(root)[0].source, PluginSourceKind::Dev);
        let dir = fsb::open_dir(root).unwrap();
        let (raw, candidate) = read_package(&dir, "demo", PluginSourceKind::Dev).unwrap();
        write(&root.join("demo/manifest.json"), &manifest("different.id"));
        assert!(candidate.snapshot(&raw).is_none());
        write(&root.join("demo/manifest.json"), &raw);
        fs::File::create(root.join("demo/main.js"))
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        assert!(scan(root).is_empty());
    }

    // ---- the full request handler ----

    fn serve(root: Option<&Path>, origin: &str, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
        let sources = PluginSources::default();
        let records = sources.refresh(root, &[], None, 98..=98).unwrap();
        let host = request.uri().host().unwrap_or_default();
        let Some(record) = records
            .iter()
            .find(|r| sources.resolve(host, &r.generation).is_some())
        else {
            return handle_request(&sources, origin, request);
        };
        let request = get(&format!(
            "kdplugin://{host}/{}{}",
            record.generation,
            request.uri().path()
        ));
        handle_request(&sources, origin, &request)
    }

    fn get(uri: &str) -> Request<Vec<u8>> {
        Request::builder().uri(uri).body(Vec::new()).unwrap()
    }

    #[test]
    fn handle_request_serves_a_legit_file_with_cors_and_content_type() {
        let root = temp_root();
        write(&root.join("demo/manifest.json"), &manifest("demo.plugin"));
        write(&root.join("demo/index.js"), "console.log(1)");

        let resp = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://demo.plugin/index.js"),
        );

        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap(),
            "tauri://localhost"
        );
        assert_eq!(
            resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/javascript"
        );
        assert_eq!(resp.body(), b"console.log(1)");
    }

    /// Every response the webview parses as a DOCUMENT must carry the CSP —
    /// not just the ones whose path ends in `.html`. `.htm` and `.svg` are
    /// served as script-capable documents too, and the app-level CSP is
    /// `null`, so a document served without one gives a plugin holding only
    /// `fs` an unrestricted `connect-src` to exfiltrate through — the exact
    /// bypass of the consented `net` boundary this gate exists to prevent.
    #[test]
    fn handle_request_attaches_csp_to_every_document_response() {
        let root = temp_root();
        write(
            &root.join("demo/manifest.json"),
            r#"{"id":"demo.plugin","name":"n","version":"0.0.1","minApiVersion":98,
                "capabilities":[{"kind":"net","domains":["api.example.com"]}]}"#,
        );
        write(&root.join("demo/index.html"), "<html></html>");
        write(&root.join("demo/legacy.htm"), "<html></html>");
        write(
            &root.join("demo/mark.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        );
        write(&root.join("demo/index.js"), "1");
        // Only the extension drives the Content-Type; the bytes are irrelevant.
        write(&root.join("demo/logo.png"), "not-really-a-png");

        let csp_of = |relative: &str| {
            serve(
                Some(&root),
                "tauri://localhost",
                &get(&format!("kdplugin://demo.plugin/{relative}")),
            )
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .map(|v| v.to_str().unwrap().to_string())
        };

        for document in ["index.html", "legacy.htm", "mark.svg"] {
            let csp = csp_of(document)
                .unwrap_or_else(|| panic!("{document} is served as a document but carries no CSP"));
            assert!(
                csp.contains("connect-src 'self' https://api.example.com http://api.example.com"),
                "{document} CSP does not confine connect-src to the declared domains: {csp}"
            );
        }

        // Non-documents don't execute; a CSP on them would be noise.
        assert!(csp_of("index.js").is_none());
        assert!(csp_of("logo.png").is_none());
    }

    /// The gate keys on what the body is served AS, not on its suffix — and
    /// tolerates a `charset` parameter, whose loss would silently un-CSP a
    /// document.
    #[test]
    fn renders_as_document_covers_html_and_svg_only() {
        assert!(renders_as_document("text/html"));
        assert!(renders_as_document("image/svg+xml"));
        assert!(renders_as_document("text/html; charset=utf-8"));
        assert!(renders_as_document("TEXT/HTML"));

        assert!(!renders_as_document("text/javascript"));
        assert!(!renders_as_document("image/png"));
        assert!(!renders_as_document("application/octet-stream"));
    }

    #[test]
    fn handle_request_400s_on_a_hostless_url() {
        let root = temp_root();
        // `http::Uri` refuses to parse most empty-authority forms
        // (`kdplugin:///path`, `kdplugin:/path`) as invalid outright — those
        // never reach a handler at all. `kdplugin://:1/path` is the form it
        // DOES accept with a genuinely empty host (an empty-string host,
        // port 1), which is the malformed-host case our guard must catch.
        let resp = serve(Some(&root), "tauri://localhost", &get("kdplugin://:1/path"));
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn handle_request_404s_for_an_unknown_plugin() {
        let root = temp_root();
        let resp = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://nobody/index.js"),
        );
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn handle_request_404s_for_a_missing_file() {
        let root = temp_root();
        write(&root.join("demo/manifest.json"), &manifest("demo.plugin"));

        let resp = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://demo.plugin/nope.js"),
        );
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn handle_request_403s_on_traversal_and_still_sets_cors() {
        let root = temp_root();
        write(&root.join("demo/manifest.json"), &manifest("demo.plugin"));
        write(&root.join("secret.txt"), "outside");

        let resp = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://demo.plugin/../secret.txt"),
        );

        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            resp.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap(),
            "tauri://localhost"
        );
    }

    #[test]
    fn handle_request_404s_everything_when_plugins_root_is_absent() {
        let resp = serve(
            None,
            "tauri://localhost",
            &get("kdplugin://demo.plugin/x.js"),
        );
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    // ---- the full request handler: serving from an archive ----

    #[test]
    fn handle_request_serves_bytes_mime_and_csp_from_an_archive() {
        let root = temp_root();
        let manifest_json = r#"{"id":"demo.archive","name":"n","version":"0.0.1","minApiVersion":98,
            "capabilities":[{"kind":"net","domains":["api.example.com"]}]}"#;
        write_container(
            &root.join("demo.kdplugin"),
            &[
                ("container.json".to_string(), br#"{"format":1}"#.to_vec()),
                (
                    "manifest.json".to_string(),
                    manifest_json.as_bytes().to_vec(),
                ),
                ("index.js".to_string(), b"console.log(1)".to_vec()),
                ("index.html".to_string(), b"<html></html>".to_vec()),
            ],
        );

        let js = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://demo.archive/index.js"),
        );
        assert_eq!(js.status(), StatusCode::OK);
        assert_eq!(
            js.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap(),
            "tauri://localhost"
        );
        assert_eq!(
            js.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/javascript"
        );
        assert_eq!(js.body(), b"console.log(1)");

        let html = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://demo.archive/index.html"),
        );
        let csp = html
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(csp.contains("connect-src 'self' https://api.example.com http://api.example.com"));
    }

    #[test]
    fn archive_paths_refuse_traversal_too() {
        let root = temp_root();
        write_container(
            &root.join("demo.kdplugin"),
            &valid_container_entries("demo.archive"),
        );

        let resp = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://demo.archive/../secret.txt"),
        );

        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    // ---- __main__.html synthesis ----

    #[test]
    fn main_html_is_synthesized_when_main_js_exists_dev() {
        let root = temp_root();
        write(&root.join("demo/manifest.json"), &manifest("demo.plugin"));
        write(&root.join("demo/main.js"), "export default 1;");

        let resp = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://demo.plugin/__main__.html"),
        );

        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/html"
        );
        assert_eq!(resp.body(), MAIN_HTML_BODY);
    }

    #[test]
    fn main_html_is_synthesized_when_main_js_exists_archive() {
        let root = temp_root();
        let mut entries = valid_container_entries("demo.archive");
        entries.push(("main.js".to_string(), b"export default 1;".to_vec()));
        write_container(&root.join("demo.kdplugin"), &entries);

        let resp = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://demo.archive/__main__.html"),
        );

        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.body(), MAIN_HTML_BODY);
    }

    #[test]
    fn main_html_shadows_a_shipped_one() {
        let root = temp_root();
        write(&root.join("demo/manifest.json"), &manifest("demo.plugin"));
        write(&root.join("demo/main.js"), "export default 1;");
        // A plugin shipping its own __main__.html gets the synthesized one.
        write(
            &root.join("demo/__main__.html"),
            "<html>REAL, SHIPPED</html>",
        );

        let resp = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://demo.plugin/__main__.html"),
        );

        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.body(), MAIN_HTML_BODY);
    }

    // ---- Cache-Control ----

    #[test]
    fn every_response_carries_no_cache_for_both_dir_and_archive_sources() {
        let root = temp_root();
        write(&root.join("dev/manifest.json"), &manifest("dev.plugin"));
        write(&root.join("dev/index.js"), "1");
        let mut entries = valid_container_entries("packed.plugin");
        entries.push(("index.js".to_string(), b"1".to_vec()));
        write_container(&root.join("packed.kdplugin"), &entries);

        let dev = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://dev.plugin/index.js"),
        );
        let archive = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://packed.plugin/index.js"),
        );
        let not_found = serve(
            Some(&root),
            "tauri://localhost",
            &get("kdplugin://nobody/index.js"),
        );

        assert_eq!(
            dev.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-cache"
        );
        assert_eq!(
            archive.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-cache"
        );
        assert_eq!(
            not_found.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-cache"
        );
    }

    // ---- csp / mime helpers ----

    #[test]
    fn csp_has_only_self_when_no_net_capability() {
        let csp = csp_for(&manifest("demo.plugin"));
        assert!(csp.contains("connect-src 'self';"));
        assert!(!csp.contains("http"));
    }

    #[test]
    fn csp_lists_net_domains_as_both_schemes() {
        let json = r#"{"id":"d","capabilities":[{"kind":"net","domains":["a.com","b.io"]}]}"#;
        let csp = csp_for(json);
        assert!(
            csp.contains("connect-src 'self' https://a.com http://a.com https://b.io http://b.io")
        );
    }

    #[test]
    fn content_type_for_js_and_mjs_is_text_javascript() {
        assert_eq!(content_type_for("index.js"), "text/javascript");
        assert_eq!(content_type_for("bundle.mjs"), "text/javascript");
    }

    #[test]
    fn content_type_for_html_is_text_html() {
        assert_eq!(content_type_for("index.html"), "text/html");
    }

    #[test]
    fn content_type_for_binary_assets_is_never_text_html() {
        assert_eq!(content_type_for("logo.png"), "image/png");
        assert_eq!(content_type_for("mod.wasm"), "application/wasm");
        assert_eq!(content_type_for("font.woff2"), "font/woff2");
        assert_eq!(content_type_for("bundle.js.map"), "application/json");
        // An extension neither the explicit table nor tauri_utils knows must
        // fall back to octet-stream, NOT the misleading text/html.
        assert_eq!(content_type_for("data.bin.xyz"), "application/octet-stream");
    }

    #[test]
    fn csp_drops_a_non_hostname_domain_instead_of_injecting() {
        // A domain smuggling a CSP separator (space/`;`) or CR/LF must not
        // reach the header — is_bare_hostname rejects it and csp_for skips it.
        let json = r#"{"id":"d","capabilities":[{"kind":"net","domains":["a.com; frame-src *","evil\r\nX: 1"]}]}"#;
        let csp = csp_for(json);
        assert!(!csp.contains("frame-src"));
        assert!(!csp.contains('\r') && !csp.contains('\n'));
        assert!(csp.contains("connect-src 'self'"));
    }

    #[test]
    fn respond_never_panics_on_a_hostile_csp() {
        // Even if a bad CSP string reached respond directly, the fallible
        // build must degrade, not panic the webview.
        let resp = respond(
            "tauri://localhost",
            StatusCode::OK,
            Some("connect-src \r\n bad"),
            Some("text/html"),
            b"<p>x</p>".to_vec(),
        );
        assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[test]
    fn a_forged_trailing_eocd_does_not_desync_the_entry_count() {
        // The declared-count finder must return the TRUE central-directory
        // count, ignoring a forged EOCD appended after the real one whose
        // offset doesn't point at a real CD header — the exact desync that
        // would let a duplicate-entry container pass the `declared vs
        // deduplicated` guard. It must also select the same EOCD the `zip`
        // crate does, so a valid container with trailing junk still reads.
        let root = temp_root();
        let entries = valid_container_entries("demo.forged");
        let path = root.join("demo.kdplugin");
        write_container(&path, &entries);
        let real_count = eocd_declared_entries(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(real_count as usize, entries.len());

        let mut bytes = fs::read(&path).unwrap();
        // A forged EOCD claiming a DIFFERENT entry count, its comment sized
        // to reach EOF, but its CD offset pointing past the file (no CDFH).
        let mut fake = vec![0x50, 0x4b, 0x05, 0x06];
        fake.extend_from_slice(&[0u8; 2]); // this disk
        fake.extend_from_slice(&[0u8; 2]); // cd start disk
        fake.extend_from_slice(&999u16.to_le_bytes()); // entries this disk
        fake.extend_from_slice(&999u16.to_le_bytes()); // total entries (the lie)
        fake.extend_from_slice(&[0u8; 4]); // cd size
        fake.extend_from_slice(&0xffff_ff00u32.to_le_bytes()); // bogus offset
        fake.extend_from_slice(&[0u8, 0u8]); // comment length 0
        bytes.extend_from_slice(&fake);
        fs::write(&path, &bytes).unwrap();

        // The finder ignores the forged record and reports the real count.
        assert_eq!(
            eocd_declared_entries(&fs::read(&path).unwrap()).unwrap(),
            real_count
        );
        // And the container still validates and serves (crate agrees).
        assert!(resolve(&root, "demo.forged").is_some());
    }

    // ---- origin_of ----

    #[test]
    fn origin_of_renders_scheme_host_port() {
        let url = Url::parse("http://localhost:1420/index.html").unwrap();
        assert_eq!(origin_of(&url).as_deref(), Some("http://localhost:1420"));
    }

    #[test]
    fn origin_of_omits_port_when_default_or_absent() {
        let url = Url::parse("https://tauri.localhost/a/b").unwrap();
        assert_eq!(origin_of(&url).as_deref(), Some("https://tauri.localhost"));
    }
    #[test]
    fn external_resource_path_pins_a_dev_file() {
        let root = temp_root();
        write(&root.join("myplug/manifest.json"), &manifest("dev.x"));
        write(&root.join("myplug/resources/hook.sh"), "#!/bin/sh\n");
        let out = temp_root();

        let sources = PluginSources::default();
        let records = sources.refresh(Some(&root), &[], None, 98..=98).unwrap();
        let package = sources.resolve("dev.x", &records[0].generation).unwrap();
        write(&root.join("myplug/resources/hook.sh"), "changed");
        let found = external_resource_path_in(&package, &out, "dev.x", "hook.sh").unwrap();
        assert_eq!(fs::read_to_string(&found).unwrap(), "#!/bin/sh\n");
        assert!(found.starts_with(&out));

        // Traversal and hostile ids never resolve.
        assert!(external_resource_path_in(&package, &out, "dev.x", "../manifest.json").is_none());
        assert!(external_resource_path_in(&package, &out, "../dev.x", "hook.sh").is_none());
        assert!(external_resource_path_in(&package, &out, "dev.x", "missing.sh").is_none());
    }

    #[test]
    fn external_resource_path_materializes_an_archive_entry() {
        let root = temp_root();
        write_container(
            &root.join("plug.kdplugin"),
            &[
                ("container.json".into(), br#"{"format":1}"#.to_vec()),
                ("manifest.json".into(), manifest("dev.zip").into_bytes()),
                ("main.js".into(), b"export default {}".to_vec()),
                ("resources/hook.sh".into(), b"#!/bin/sh\nzip\n".to_vec()),
            ],
        );
        let out = temp_root();

        let sources = PluginSources::default();
        let records = sources.refresh(Some(&root), &[], None, 98..=98).unwrap();
        let package = sources.resolve("dev.zip", &records[0].generation).unwrap();
        let found = external_resource_path_in(&package, &out, "dev.zip", "hook.sh").unwrap();
        // A REAL file on disk, under the materialization root — a spawned
        // CLI can open it.
        assert!(found.starts_with(&out));
        assert_eq!(fs::read_to_string(&found).unwrap(), "#!/bin/sh\nzip\n");
        // Absent entries stay absent.
        assert!(external_resource_path_in(&package, &out, "dev.zip", "nope.sh").is_none());
    }
}
