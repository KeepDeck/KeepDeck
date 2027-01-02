//! The artifacts store: project-scoped persistence for fleet artifacts.
//!
//! Layout under the claimed root (`data_dir/artifacts/`):
//! `project/<projectId>/<slug>/manifest.json` + immutable version files named
//! `v<n>.<html|md>` — the filename is DERIVED from the version number and
//! the artifact's PINNED format; there is deliberately no `file` field in
//! the manifest (nothing attacker-shaped is ever resolved — a hand-edited
//! manifest cannot turn the server into an arbitrary-file reader).
//!
//! Concurrency: all data mutations serialize on one mutex spanning the
//! whole read-modify-write (manifest load → mutate → `write_atomic` →
//! release). Broadcast/auto-open fire AFTER release — a blocked SSE writer
//! must never stall store mutations (the §2 contract). The store root's
//! cross-process exclusivity is [`claim`]'s business (flock), which the
//! enable path takes BEFORE anything binds.
//!
//! Untrusted input: agents share our OS user and can write `data_dir`
//! directly, so every manifest read parses as UNTRUSTED — strict shape
//! checks, and a malformed manifest quarantines THAT artifact with a
//! loud log (never a crash, never a fallback guess). The shape is what
//! defends: a hand-edited token interpolates into a CSP header and a URL
//! segment, so it must be 32 hex characters or nothing. Manifest SIZE is
//! not a defence and no longer pretends to be — the version files, whose
//! size is the resource that matters, are stat-checked before they are
//! read. NotFound is
//! ABSENCE, not corruption (the skills library's `sorted_dirs` precedent):
//! manual `rm -rf` is a supported operation and every partial state it can
//! leave behind is normal operation here.
//!
//! Enforcement (§6 of the design) lives in [`enforce_and_read`] —
//! per-call STATELESS, a pure function of the invoke payload; no cwd or
//! boundary is ever cached on the enabled state.
//!
//! A publish or a delete asks the commit gate under the data mutex: a write
//! from a forgotten project, team or pane is refused. The project's drop
//! takes the same mutex, so a write already in lands before it and goes
//! with it.

use crate::forgotten::{Gate, Source};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use keepdeck_fs::{require_safe, write_atomic, UnsafeSegment};

use crate::fs_claim::{claim_within, ClaimedRoot, Refused};
use keepdeck_lifecycle::domain::single::ORDINARY_PATIENCE;
use super::token::{self, mint_token};

/// Caps mirrored from the TS domain (its `model.ts` owns the canonical
/// numbers and their tests; these must not drift).
pub(crate) const CONTENT_CAP_BYTES: usize = 256 * 1024;
pub(crate) const FILE_CAP_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const TITLE_MAX: usize = 200;
pub(crate) const MESSAGE_MAX: usize = 500;

/// What an artifact IS. One member, and the type survives its own
/// singularity on purpose: the format is pinned in every manifest, rides
/// the wire, and names the version files on disk, so an unknown value
/// must still be a parse failure rather than a default. serde is that
/// gate — a manifest saying anything else does not deserialize.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtifactFormat {
    Html,
}

impl ArtifactFormat {
    fn extension(self) -> &'static str {
        match self {
            ArtifactFormat::Html => "html",
        }
    }
}

/// One version's manifest entry. No `file` field — derived on read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionMeta {
    pub n: u64,
    pub at: u64,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub title: String,
    pub format: ArtifactFormat,
    /// Unguessable per-artifact token, minted at first publish, stable for
    /// the artifact's life (open tabs survive iteration).
    pub token: String,
    pub created: u64,
    pub versions: Vec<VersionMeta>,
}

/// What `artifact_list` returns per artifact — camelCase on the wire
/// (the design's §2 table; publish's result carries the same
/// convention, and one feature must not speak two).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactMeta {
    pub id: String,
    pub title: String,
    pub version_count: u64,
    pub updated_at: u64,
    /// Which incarnation of this slug the row describes — see
    /// [`token::generation_of`]. A surface that asks a question about a
    /// row hands this back when it acts on the answer.
    pub generation: String,
}

/// What the store hands the command handler for one publish.
#[derive(Debug)]
pub struct PublishOutcome {
    pub slug: String,
    pub version: u64,
    pub is_new: bool,
    /// The artifact's token — STORE-INTERNAL (the TS-visible result
    /// carries composed URLs, never this). Consumed by the display
    /// server's URL compositor in the publish tail.
    pub token: String,
}

/// A publish request after arg-shape validation.
#[derive(Debug)]
pub struct PublishRequest<'a> {
    pub slug: Option<&'a str>,
    pub title: &'a str,
    pub format: ArtifactFormat,
    /// Publish a file the bridge never carries; Rust reads it.
    pub path: Option<&'a str>,
    /// Inline bytes (capped at CONTENT_CAP_BYTES at the boundary).
    pub content: Option<&'a [u8]>,
    pub message: Option<&'a str>,
    /// The publishing pane's execution cwd — the §6 containment boundary
    /// for the `path` arm. `None` (provisioning/remote pane) refuses
    /// `path`, `content` still allowed.
    pub cwd: Option<&'a str>,
}

/// Only these tags cross the read and publish boundary. Store diagnostics
/// can include file names and operating system errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export, export_to = "artifacts/")]
pub enum ArtifactFailure {
    ArtifactMissing,
    VersionMissing,
    VersionFileMissing,
    SourceMissing,
    SourceOutside,
    SourceNotFile,
    Format,
    Storage,
}

#[derive(Debug)]
pub struct StoreError {
    pub detail: String,
    pub code: ArtifactFailure,
}

impl StoreError {
    fn new(message: impl Into<String>) -> Self {
        Self { detail: message.into(), code: ArtifactFailure::Storage }
    }

    fn refused(code: ArtifactFailure) -> Self {
        Self { detail: format!("{code:?}"), code }
    }

    fn file(error: std::io::Error, missing: ArtifactFailure) -> Self {
        match error.kind() {
            ErrorKind::NotFound => Self::refused(missing),
            _ => Self::new(error.to_string()),
        }
    }
}

/// A path segment the shared wall refused, said as the store says it.
impl From<UnsafeSegment> for StoreError {
    fn from(refused: UnsafeSegment) -> Self {
        StoreError::new(refused.to_string())
    }
}

type StoreResult<T> = Result<T, StoreError>;

/// The store's lifecycle half: claimed-or-not. Data mutations live on the
/// enabled state's OWN mutex, taken per operation.
pub struct ArtifactsStore {
    enabled: Mutex<Option<Enabled>>,
}

struct Enabled {
    _root: ClaimedRoot,
    /// Serializes every read-modify-write of manifest data.
    data: Mutex<()>,
    gate: Gate,
}

impl Default for ArtifactsStore {
    fn default() -> Self {
        Self {
            enabled: Mutex::new(None),
        }
    }
}

impl ArtifactsStore {
    /// Enable: claim the root (idempotent — enabling while enabled IS the
    /// state asked for). A refusal is the claim's code, so the toggle can
    /// say WHY.
    pub fn enable(&self, root: &Path, gate: Gate) -> Result<(), Refused> {
        let mut enabled = self.enabled.lock().expect("artifacts store poisoned");
        if enabled.is_some() {
            return Ok(());
        }
        let claimed = claim_within(root, ORDINARY_PATIENCE).map_err(|refusal| refusal.refused(root))?;
        *enabled = Some(Enabled {
            _root: claimed,
            data: Mutex::new(()),
            gate,
        });
        Ok(())
    }

    /// Disable: release the claim. Off while off is a no-op.
    pub fn disable(&self) {
        let mut enabled = self.enabled.lock().expect("artifacts store poisoned");
        *enabled = None;
    }

    fn with_enabled<T>(
        &self,
        run: impl FnOnce(&Path, &Mutex<()>) -> StoreResult<T>,
    ) -> StoreResult<T> {
        self.with_gate(|root, data, _| run(root, data))
    }

    fn with_gate<T>(
        &self,
        run: impl FnOnce(&Path, &Mutex<()>, &Gate) -> StoreResult<T>,
    ) -> StoreResult<T> {
        let enabled = self.enabled.lock().expect("artifacts store poisoned");
        let Some(state) = enabled.as_ref() else {
            return Err(StoreError::new(
                "artifact store is off — turn Fleet artifacts on first",
            ));
        };
        run(state._root.root(), &state.data, &state.gate)
    }

    /// Publish: plan against the current manifest under the resolved slug
    /// (an explicit slug names the canvas, a minted one retries past every
    /// collision — [`resolve_slug`]), then write.
    pub fn publish(
        &self,
        source: impl Into<Source>,
        request: PublishRequest<'_>,
        now_ms: u64,
    ) -> StoreResult<PublishOutcome> {
        let source = source.into();
        let project_id = source.project.as_str();
        self.with_gate(|root, data, gate| {
            let title = validate_title(request.title)?;
            // The stored state's own bounds, not just the wire's: these
            // strings are read back in a list and a history, where a
            // message the length of a chapter is not a message.
            if let Some(message) = request.message {
                if message.chars().count() > MESSAGE_MAX {
                    return Err(StoreError::new(format!(
                        "message must be ≤{MESSAGE_MAX} chars"
                    )));
                }
            }
            let format = request.format;
            let bytes = read_source(root, &request)?;
            let _guard = data.lock().expect("artifacts data poisoned");
            gate.admit(&source).map_err(|refused| StoreError::new(refused.to_string()))?;

            // The planning contract: `existing` is the artifact under the
            // EXPLICIT slug (absent for minted requests); suffix occupancy
            // is a directory probe.
            let existing = match request.slug {
                Some(slug) => load_manifest(root, project_id, slug)?,
                None => None,
            };
            let slug = resolve_slug(existing.as_ref(), &request, root, project_id)?;
            let slug = slug.as_str();

            let (outcome, mut manifest) = match existing {
                Some(manifest) => {
                    let next = manifest.versions.last().map(|v| v.n + 1).unwrap_or(1);
                    (PublishOutcome {
                        slug: slug.to_string(),
                        version: next,
                        is_new: false,
                        token: manifest.token.clone(),
                    }, manifest)
                }
                None => {
                    let manifest = Manifest {
                        title: title.to_string(),
                        format,
                        token: mint_token(),
                        created: now_ms,
                        versions: Vec::new(),
                    };
                    (PublishOutcome {
                        slug: slug.to_string(),
                        version: 1,
                        is_new: true,
                        token: manifest.token.clone(),
                    }, manifest)
                }
            };

            let dir = artifact_dir(root, project_id, slug);
            fs::create_dir_all(&dir).map_err(|e| StoreError::new(format!("creating artifact directory failed: {e}")))?;
            let file_name = format!("v{}.{ext}", outcome.version, ext = manifest.format.extension());
            write_atomic(&dir.join(&file_name), &bytes)
                .map_err(|e| StoreError::new(format!("writing version file failed: {e}")))?;
            manifest.versions.push(VersionMeta {
                n: outcome.version,
                at: now_ms,
                size: bytes.len() as u64,
                message: request.message.map(str::to_string),
            });
            let manifest_bytes = serde_json::to_vec(&manifest)
                .map_err(|e| StoreError::new(format!("encoding manifest failed: {e}")))?;
            write_atomic(&dir.join(MANIFEST_FILE), &manifest_bytes)
                .map_err(|e| StoreError::new(format!("writing manifest failed: {e}")))?;
            Ok(outcome)
        })
    }

    /// One artifact's versions, oldest first — the order they were
    /// written in, which is the order a history is read in.
    ///
    /// Separate from [`list`] rather than carried by it: a row shows a
    /// COUNT, and paying for every artifact's whole history on every
    /// listing to satisfy the one row a user opens is the wrong trade.
    /// An artifact that is not there has no history, which is an empty
    /// one — absence is normal operation here, never an error.
    pub fn versions(
        &self,
        project_id: &str,
        slug: &str,
    ) -> StoreResult<Vec<VersionMeta>> {
        self.with_enabled(|root, _data| {
            Ok(load_manifest(root, project_id, slug)?
                .map(|manifest| manifest.versions)
                .unwrap_or_default())
        })
    }

    /// List a project's artifacts — newest first by `updated_at`.
    pub fn list(&self, project_id: &str) -> StoreResult<Vec<ArtifactMeta>> {
        self.with_enabled(|root, _data| {
            let mut out = Vec::new();
            for dir in sorted_dirs(&projects_root(root).join(project_id))? {
                let Some(slug) = dir.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                    continue;
                };
                // A name that is not a safe slug is not an artifact: a
                // quarantine aside (`sick.<ms>.quarantined`) or any junk
                // dir an agent mkdir'd into the project — skipped, never
                // propagated. One hostile dir must not brick the listing.
                if require_slug(&slug).is_err() {
                    continue;
                }
                if let Some(manifest) = load_manifest(root, project_id, &slug)? {
                    let last = manifest.versions.last();
                    out.push(ArtifactMeta {
                        id: slug,
                        title: manifest.title,
                        version_count: manifest.versions.len() as u64,
                        updated_at: last.map(|v| v.at).unwrap_or(manifest.created),
                        generation: token::generation_of(&manifest.token),
                    });
                }
            }
            out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
            Ok(out)
        })
    }

    /// Read one version: inline bytes under the cap, else metadata + note
    /// (NO path return — a store path teaches agents where the store
    /// lives; a truncated half-artifact is worse than a pointer).
    pub fn read(
        &self,
        project_id: &str,
        slug: &str,
        version: Option<u64>,
    ) -> StoreResult<ReadResult> {
        self.with_enabled(|root, _data| {
            let manifest = load_manifest(root, project_id, slug)?
                .ok_or_else(|| StoreError::refused(ArtifactFailure::ArtifactMissing))?;
            let n = version.unwrap_or_else(|| {
                manifest.versions.last().map(|v| v.n).unwrap_or(1)
            });
            let entry = manifest
                .versions
                .iter()
                .find(|v| v.n == n)
                .ok_or_else(|| StoreError::refused(ArtifactFailure::VersionMissing))?;
            let path = artifact_dir(root, project_id, slug)
                .join(format!("v{}.{ext}", n, ext = manifest.format.extension()));
            // Size BEFORE read: a planted multi-GB version file would
            // allocate its whole body before the cap check — metadata is
            // one stat, the read only happens for a legal size.
            let size = fs::metadata(&path)
                .map_err(|e| StoreError::file(e, ArtifactFailure::VersionFileMissing))?;
            if !size.is_file() {
                return Err(StoreError::new(format!(
                    "version {n} of {slug} is not a file"
                )));
            }
            if size.len() as usize > CONTENT_CAP_BYTES {
                return Ok(ReadResult::OverCap {
                    slug: slug.to_string(),
                    version: n,
                    size: size.len(),
                    title: manifest.title,
                    note: "this version exceeds the inline cap — open it in the browser or export it".into(),
                });
            }
            let bytes = fs::read(&path)
                .map_err(|e| StoreError::file(e, ArtifactFailure::VersionFileMissing))?;
            Ok(ReadResult::Inline {
                slug: slug.to_string(),
                version: n,
                title: manifest.title,
                format: manifest.format,
                bytes,
                at: entry.at,
            })
        })
    }

    /// Delete: whole-directory removal, idempotent no-op on absence, the
    /// identity-race-informative metadata in the response.
    /// Delete every version of one artifact.
    ///
    /// `expected` makes it CONDITIONAL, and that arm exists for exactly
    /// one caller: a human who was asked a question. Deleting frees the
    /// slug, so the next publish under it is a different artifact
    /// wearing the same name — and a surface that answered "yes, delete
    /// this one" can only name the slug, which by then means something
    /// else. Checking on the client cannot close that: whatever it read
    /// is already the past by the time the delete arrives. The compare
    /// therefore happens HERE, under the same guard as the removal, so
    /// nothing can slip between the two.
    ///
    /// An agent passes none: its delete is an instruction about a name,
    /// not an answer about a thing it was shown.
    pub fn delete(
        &self,
        source: impl Into<Source>,
        slug: &str,
        expected: Option<&str>,
    ) -> StoreResult<DeleteOutcome> {
        let source = source.into();
        let project_id = source.project.as_str();
        self.with_gate(|root, data, gate| {
            let _guard = data.lock().expect("artifacts data poisoned");
            gate.admit(&source).map_err(|refused| StoreError::new(refused.to_string()))?;
            let dir = artifact_dir(root, project_id, slug);
            let manifest = load_manifest(root, project_id, slug)?;
            match manifest {
                None => Ok(DeleteOutcome {
                    id: slug.to_string(),
                    deleted: false,
                    version_count: None,
                    created_at: None,
                }),
                Some(manifest) => {
                    let generation = token::generation_of(&manifest.token);
                    if let Some(expected) = expected {
                        if expected != generation {
                            return Err(StoreError::new(format!(
                                "{slug} changed since you were asked — nothing was deleted"
                            )));
                        }
                    }
                    let version_count = manifest.versions.len() as u64;
                    let created_at = manifest.created;
                    remove_dir_all_best_effort(&dir)?;
                    Ok(DeleteOutcome {
                        id: slug.to_string(),
                        deleted: true,
                        version_count: Some(version_count),
                        created_at: Some(created_at),
                    })
                }
            }
        })
    }

    /// Drop a project's whole store — called from project deletion
    /// (the live project set is deck-model knowledge Rust cannot
    /// derive). Idempotent on absence. Takes the data guard like every
    /// other mutation: an unguarded drop racing a mid-write publish would
    /// let the publish RE-CREATE the directory after the drop removed it —
    /// the exact orphan this exists to prevent.
    ///
    /// The feature off is no reason to keep it: the toggle says whether the
    /// tools answer, the claim guards the data. Off, with nothing of the
    /// project under `root`, there is nothing to drop; with something
    /// there, the store is claimed for the drop and let go after — under
    /// the lifecycle lock, so an enable in this process waits. Only a claim
    /// another copy holds, or a delete that fails, is said, to be asked
    /// again.
    pub fn drop_project(&self, project_id: &str, root: &Path) -> StoreResult<()> {
        // The id arrives as a raw invoke argument: the SAME wall every
        // other project-id consumer applies (load_manifest's first act),
        // or `../../x` would delete outside the store.
        require_safe(project_id, "project id")?;
        let enabled = self.enabled.lock().expect("artifacts store poisoned");
        if let Some(state) = enabled.as_ref() {
            let _guard = state.data.lock().expect("artifacts data poisoned");
            return remove_project(state._root.root(), project_id);
        }
        let dir = projects_root(root).join(project_id);
        match fs::symlink_metadata(&dir) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(StoreError::new(format!("reading the artifact store for {project_id} failed: {e}"))),
            Ok(_) => {}
        }
        // The lifecycle's door answers text, for its log: the claim's code
        // as it is.
        let _claimed =
            claim_within(root, ORDINARY_PATIENCE).map_err(|refusal| StoreError::new(format!("{:?}", refusal.refused(root))))?;
        remove_project(root, project_id)
    }
}

/// A project's folder of the store at `root` goes; absent is gone.
fn remove_project(root: &Path, project_id: &str) -> StoreResult<()> {
    match fs::remove_dir_all(projects_root(root).join(project_id)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(StoreError::new(format!(
            "dropping the artifact store for {project_id} failed: {e}"
        ))),
    }
}

const MANIFEST_FILE: &str = "manifest.json";

// ---- read-only helpers for the display server (slice 5) ----
// These re-read from disk per call (the H1 no-cache rule) and never
// mutate — the server's whole read path is stateless against the store.

/// One artifact's manifest by (project, slug) — the router's and the
/// keepalive tick's lookup. Absent/broken → None.
pub fn manifest_for(root: &Path, project: &str, slug: &str) -> Result<Option<Manifest>, String> {
    manifest_for_inner(root, project, slug).map_err(|e| e.detail)
}

/// Is this artifact still there — one stat, no read, no parse.
///
/// For the caller that asks nothing else: the keepalive tick, which
/// wants to notice a directory somebody removed and holds no interest
/// in what the manifest says. Reading it whole to answer a yes/no cost
/// the size of an artifact's entire history, every tick, for as long as
/// a tab stayed open — an unbounded price paid over and over for one
/// bit.
///
/// A manifest that is present but CORRUPT answers `true` here, where a
/// parse would have called it gone. That is the honest answer to the
/// question asked: the artifact was not removed. Corruption is found by
/// every path that actually reads one, and quarantining is a write —
/// which a keepalive thread has no business performing on a timer.
pub fn artifact_exists(root: &Path, project: &str, slug: &str) -> bool {
    // The store's own door, as every other entry point: these strings
    // arrive from a subscription registry, and a path is built from them.
    if require_safe(project, "project id").is_err() || require_slug(slug).is_err() {
        return false;
    }
    fs::metadata(artifact_dir(root, project, slug).join(MANIFEST_FILE))
        .map(|meta| meta.is_file())
        .unwrap_or(false)
}

/// The project scan (B3): every project's artifact under `slug`, for
/// token-resolving an incoming request. O(projects) — a stated design.
pub fn scan_projects(root: &Path, slug: &str) -> Result<Vec<(String, Manifest)>, String> {
    let mut out = Vec::new();
    for project_dir in sorted_dirs(&projects_root(root)).map_err(|e| e.detail)? {
        let project = project_dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // Per-project tolerance: one broken project skips (logged),
        // the scan continues — a single bad directory must not 404
        // every artifact on the server.
        match manifest_for_inner(root, &project, slug) {
            Ok(Some(manifest)) => out.push((project, manifest)),
            Ok(None) => {}
            Err(e) => log::warn!("artifacts: scanning {project:?} for {slug:?} skipped: {}", e.detail),
        }
    }
    Ok(out)
}

/// One version's bytes — derived filename, NotFound → None (the
/// per-version 404 semantics).
pub fn read_version_bytes(
    root: &Path,
    project: &str,
    slug: &str,
    manifest: &Manifest,
    n: u64,
) -> Option<Vec<u8>> {
    let path = artifact_dir(root, project, slug)
        .join(format!("v{}.{ext}", n, ext = manifest.format.extension()));
    // Cap-check via metadata BEFORE reading: the serve path draws the
    // same planted-huge-file line the inline read does (the FILE cap
    // bounds it here; a manifest claiming such a version is already
    // inconsistent, but the disk is untrusted).
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() as usize > FILE_CAP_BYTES {
        return None;
    }
    fs::read(path).ok()
}

/// The index's listing rows — id/title/count/author plus the
/// artifact token (the index builds per-artifact links with it).
pub struct IndexRow {
    pub id: String,
    pub title: String,
    pub version_count: u64,
    pub token: String,
}

pub fn store_meta(root: &Path, project: &str) -> Vec<IndexRow> {
    let mut out = Vec::new();
    let Ok(dirs) = sorted_dirs(&projects_root(root).join(project)) else {
        return out;
    };
    for dir in dirs {
        let slug = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Ok(Some(manifest)) = manifest_for_inner(root, project, &slug) {
            out.push(IndexRow {
                id: slug,
                title: manifest.title,
                version_count: manifest.versions.len() as u64,
                token: manifest.token,
            });
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn manifest_for_inner(root: &Path, project: &str, slug: &str) -> StoreResult<Option<Manifest>> {
    load_manifest(root, project, slug)
}

#[derive(Debug)]
pub enum ReadResult {
    Inline {
        slug: String,
        version: u64,
        title: String,
        format: ArtifactFormat,
        bytes: Vec<u8>,
        at: u64,
    },
    OverCap {
        slug: String,
        version: u64,
        size: u64,
        title: String,
        note: String,
    },
}

/// The delete result — camelCase + `id` (the design's §2 wire table;
/// the agent-facing vocabulary is `id`, matching list and publish).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteOutcome {
    pub id: String,
    pub deleted: bool,
    pub version_count: Option<u64>,
    pub created_at: Option<u64>,
}

fn projects_root(root: &Path) -> PathBuf {
    root.join("project")
}

fn artifact_dir(root: &Path, project_id: &str, slug: &str) -> PathBuf {
    projects_root(root).join(project_id).join(slug)
}

/// The SLUG wall — the grammar `^[a-z0-9-]{1,64}$`, and its one home.
/// Stricter than [`require_safe`] on purpose: a slug is agent-facing
/// vocabulary (mail names artifacts by it) AND a directory name, safe on
/// every platform.
fn require_slug(segment: &str) -> StoreResult<()> {
    let ok = !segment.is_empty()
        && segment.len() <= 64
        && segment
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(StoreError::new(format!(
            "slug must be lowercase letters, digits, dashes (1..=64): {segment:?}"
        )))
    }
}

fn validate_title(title: &str) -> StoreResult<&str> {
    if title.is_empty() || title.chars().count() > TITLE_MAX {
        return Err(StoreError::new(format!(
            "title must be 1..={TITLE_MAX} chars"
        )));
    }
    Ok(title)
}

/// Subdirectories of `dir`, name-sorted; a missing dir is just empty
/// (NotFound = absence, the shared `keepdeck_fs` listing). The wrapper
/// keeps the store's error TYPE; the traversal of the dir is the one
/// shared home.
fn sorted_dirs(dir: &Path) -> StoreResult<Vec<PathBuf>> {
    keepdeck_fs::sorted_dirs(dir)
        .map_err(|e| StoreError::new(format!("reading {dir:?} failed: {e}")))
}

/// Load one artifact's manifest, parsing as UNTRUSTED input: strict shape
/// checks (serde does the field work), a size cap, versions numbered
/// densely from 1 (a gap or a zero means a hand-edit), and the derived
/// filename must agree with the declared format. Malformed = quarantine
/// the artifact (rename its dir aside) + loud log; the artifact 404s.
/// Absent = None (absence, not corruption).
fn load_manifest(
    root: &Path,
    project_id: &str,
    slug: &str,
) -> StoreResult<Option<Manifest>> {
    require_safe(project_id, "project id")?;
    require_slug(slug)?;
    let dir = artifact_dir(root, project_id, slug);
    let path = dir.join(MANIFEST_FILE);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(StoreError::new(format!("reading {slug}'s manifest failed: {e}"))),
    };
    match serde_json::from_slice::<Manifest>(&bytes) {
        Ok(manifest) => {
            // STRICT SHAPE: version numbers dense from 1, never empty,
            // and the TOKEN must be the mint shape (32 lowercase hex) —
            // the token interpolates into CSP headers and URL segments;
            // a hand-edited `abc\r\nSet-Cookie:…` is a response-splitting
            // injection, not a token.
            let dense = manifest
                .versions
                .iter()
                .enumerate()
                .all(|(index, version)| version.n == index as u64 + 1);
            let token_shaped = manifest.token.len() == 32
                && manifest.token.chars().all(|c| c.is_ascii_hexdigit());
            if !dense || manifest.versions.is_empty() || !token_shaped {
                quarantine(&dir, slug, "strict-shape violation (versions or token)");
                return Ok(None);
            }
            Ok(Some(manifest))
        }
        Err(e) => {
            quarantine(&dir, slug, &format!("malformed manifest: {e}"));
            Ok(None)
        }
    }
}

/// Move a broken artifact directory aside so it 404s loudly instead of
/// serving garbage. Best-effort: a failed rename only logs — the artifact
/// keeps 404ing either way (the manifest stays unloadable), and nothing
/// about a quarantine may crash a caller.
/// Quarantine's own mutex: quarantine is a MUTATION reached from
/// lock-free read paths (list/read/serve-side manifest_for), and an
/// unguarded rename could interleave with a guarded publish's
/// dir-create — publish Ok, artifact instantly 404s. Ordering: taken
/// INSIDE the data guard where one holds it, alone where not — never
/// both, so no cycle exists.
static QUARANTINE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn quarantine(dir: &Path, slug: &str, why: &str) {
    let _guard = QUARANTINE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut aside = dir.as_os_str().to_os_string();
    aside.push(format!(".{}.quarantined", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)));
    let aside = PathBuf::from(aside);
    log::error!("artifacts: quarantining {slug:?} ({why}) → {}", aside.display());
    if let Err(e) = fs::rename(dir, &aside) {
        log::error!("artifacts: quarantine rename failed for {slug:?}: {e}");
    }
}

fn remove_dir_all_best_effort(dir: &Path) -> StoreResult<()> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(StoreError::new(format!(
            "removing {} failed: {e}",
            dir.display()
        ))),
    }
}

/// The mint path's occupancy probe.
fn slug_occupied(root: &Path, project_id: &str, slug: &str) -> bool {
    artifact_dir(root, project_id, slug).join(MANIFEST_FILE).exists()
}

/// Resolve the publish slug: explicit slugs are validated and used as
/// named (their manifest IS the canvas — a format flip is refused naming
/// the original); minted slugs derive from the title and retry `-2`, `-3`,
/// … past EVERY collision (a derived name never joins a stranger's canvas).
/// The golden fixtures in collision-cases.json pin the whole matrix.
fn resolve_slug<'a>(
    existing: Option<&Manifest>,
    request: &PublishRequest<'a>,
    root: &Path,
    project_id: &str,
) -> StoreResult<String> {
    if let Some(explicit) = request.slug {
        require_slug(explicit)?;
        if let Some(manifest) = existing {
            if manifest.format != request.format {
                return Err(StoreError::new(format!(
                    "{explicit} is {}; publish a new artifact for {}",
                    manifest.format.extension(),
                    request.format.extension()
                )));
            }
        }
        return Ok(explicit.to_string());
    }
    let base = mint_slug_from_title(request.title);
    for attempt in 1..=MINT_RETRY_MAX {
        let suffix = if attempt == 1 { String::new() } else { format!("-{attempt}") };
        let head = {
            let keep = 64usize.saturating_sub(suffix.len());
            let cut = &base[..base.len().min(keep)];
            cut.trim_end_matches('-').to_string()
        };
        let candidate = format!("{head}{suffix}");
        if !slug_occupied(root, project_id, &candidate) {
            return Ok(candidate);
        }
    }
    Err(StoreError::new("mint retries exhausted — choose an explicit id"))
}

const MINT_RETRY_MAX: usize = 8;

/// Mint a slug from the title: lowercased, every run of anything but
/// `[a-z0-9]` collapsed to one dash, trimmed, cut to 64 with no dash left
/// at the cut, and `artifact` when nothing survives.
fn mint_slug_from_title(title: &str) -> String {
    // FULL Unicode lowercasing, not ascii: İ lowercases to i plus a
    // combining dot (the dot becomes a dash), the Kelvin sign to k. The
    // golden fixtures pin both.
    let lowered = title.to_lowercase();
    let mut derived = String::new();
    let mut dash = false;
    for c in lowered.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            derived.push(c);
            dash = false;
        } else if !dash && !derived.is_empty() {
            derived.push('-');
            dash = true;
        }
    }
    while derived.ends_with('-') {
        derived.pop();
    }
    let truncated: String = derived.chars().take(64).collect();
    let trimmed = truncated.trim_end_matches('-');
    if trimmed.is_empty() {
        "artifact".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Read the publish source: `path` (preferred — the bridge never carries
/// the bytes) or `content` (inline, capped). §6 enforcement applies to
/// the path arm.
fn read_source(root: &Path, request: &PublishRequest<'_>) -> StoreResult<Vec<u8>> {
    match (request.path, request.content) {
        (Some(path), _) => {
            let bytes = enforce_and_read(
                root,
                request.cwd.map(Path::new),
                path,
                request.format,
            )?;
            if bytes.len() > FILE_CAP_BYTES {
                return Err(StoreError::new(format!(
                    "source file exceeds the {FILE_CAP_BYTES}-byte cap"
                )));
            }
            Ok(bytes)
        }
        (None, Some(content)) => {
            if content.len() > CONTENT_CAP_BYTES {
                return Err(StoreError::new(format!(
                    "inline content exceeds the {CONTENT_CAP_BYTES}-byte cap — publish a file path instead"
                )));
            }
            Ok(content.to_vec())
        }
        (None, None) => Err(StoreError::new(
            "publish needs one of `path` or `content`",
        )),
    }
}

/// An absolute spelling may enter the pane directory through an alias
/// (e.g. /tmp for /private/tmp). Resolve only parent components until
/// the exact cwd is reached. The suffix still needs every normal check.
fn through_cwd_alias<'a>(declared: &'a Path, cwd: &Path) -> Option<&'a Path> {
    use std::path::Component;

    let mut prefix = PathBuf::new();
    for part in declared.parent()?.components() {
        match part {
            Component::RootDir | Component::Normal(_) => prefix.push(part),
            Component::CurDir => continue,
            _ => return None,
        }
        if fs::canonicalize(&prefix).ok()? == cwd {
            return declared.strip_prefix(prefix).ok();
        }
    }
    None
}

/// §6 enforcement, per-call stateless: canonicalize both the requested
/// path AND the pane-cwd boundary (symlink-aware — a `note.html` symlinked
/// to `/etc/passwd` inside the pane's own cwd is the concrete defeat this
/// wall exists for), prefix-check, extension must agree with the declared
/// format, and the store root itself is off-limits (self-reference).
/// `Path::starts_with` compares COMPONENTS, so the separator-aware prefix
/// (`/etc/cwd-evil` must not match boundary `/etc/cwd`) is built in.
/// No boundary (`None`) + the path arm = refusal with the remedy — TS
/// refuses remote/provisioning panes' path arms pre-invoke (the
/// three-rung ladder), and Rust re-checks against the boundary it was
/// handed: trust-but-verify, with the verify being load-bearing.
fn enforce_and_read(
    root: &Path,
    boundary: Option<&Path>,
    path: &str,
    format: ArtifactFormat,
) -> StoreResult<Vec<u8>> {
    let declared = Path::new(path);
    match declared.extension().and_then(|e| e.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case(format.extension()) => {}
        _ => return Err(StoreError::refused(ArtifactFailure::Format)),
    }
    let Some(boundary) = boundary else {
        return Err(StoreError::new(
            "path publish needs a pane cwd — publish `content` instead, or run inside a KeepDeck pane",
        ));
    };
    use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, Kind};
    use std::io::Read;

    let outside = || StoreError::refused(ArtifactFailure::SourceOutside);
    let cwd = fs::canonicalize(boundary).map_err(|_| outside())?;
    let relative = if declared.is_absolute() {
        declared.strip_prefix(boundary)
            .or_else(|_| declared.strip_prefix(&cwd))
            .ok()
            .or_else(|| through_cwd_alias(declared, &cwd))
            .ok_or_else(outside)?
    } else {
        declared
    };
    // Authorize each component before resolving the next one. A missing
    // suffix is meaningful only beneath an authorized directory. A dangling
    // link cannot establish that proof, just like a link pointing outside.
    let dir = open_dir(&cwd).map_err(|_| outside())?;
    let mut canonical = cwd.clone();
    let mut parts = relative.components();
    while let Some(component) = parts.next() {
        match component {
            std::path::Component::CurDir => continue,
            std::path::Component::ParentDir if canonical != cwd && canonical.is_dir() => {
                canonical.pop();
            }
            std::path::Component::Normal(name) => {
                canonical.push(name);
                canonical = fs::canonicalize(&canonical).map_err(|_| {
                    if !parts.clone().any(|c| c == std::path::Component::ParentDir)
                        && canonical.strip_prefix(&cwd).is_ok_and(|rel| {
                            stat_beneath(&dir, rel).is_err_and(|e| e.kind() == ErrorKind::NotFound)
                        })
                    {
                        StoreError::refused(ArtifactFailure::SourceMissing)
                    } else {
                        outside()
                    }
                })?;
                if !canonical.starts_with(&cwd) {
                    return Err(outside());
                }
            }
            _ => return Err(outside()),
        }
    }
    let root_canonical = fs::canonicalize(root)
        .map_err(|e| StoreError::new(format!("resolving the store root failed: {e}")))?;
    if canonical.starts_with(&root_canonical) {
        return Err(StoreError::new(
            "the artifact store's own directory is not a publishable source",
        ));
    }
    let source_error = |e| StoreError::file(e, ArtifactFailure::SourceMissing);
    let name = canonical.strip_prefix(&cwd).map_err(|_| outside())?;
    if name.as_os_str().is_empty()
        || stat_beneath(&dir, name).map_err(source_error)?.kind != Kind::File
    {
        return Err(StoreError::refused(ArtifactFailure::SourceNotFile));
    }
    let file = open_beneath(&dir, name).map_err(source_error)?;
    if !file.metadata().map_err(source_error)?.is_file() {
        return Err(StoreError::refused(ArtifactFailure::SourceNotFile));
    }
    let mut bytes = Vec::new();
    file.take(FILE_CAP_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(source_error)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forgotten::testing::Forget;
    use std::sync::Arc;

    /// The cross-language caps mirror: the TS domain's model.test.ts
    /// asserts its constants against the SAME caps.json this reads
    /// (include_str). A bump on either
    /// side without the shared file fails BOTH suites; production stays
    /// compile-time on both sides.
    #[test]
    fn caps_equal_the_shared_caps_json() {
        let caps: std::collections::HashMap<String, u64> = serde_json::from_str(
            include_str!("../../../src/domain/artifacts/caps.json"),
        )
        .expect("caps.json parses");
        assert_eq!(caps["TITLE_MAX"], TITLE_MAX as u64);
        assert_eq!(caps["MESSAGE_MAX"], MESSAGE_MAX as u64);
        assert_eq!(caps["CONTENT_CAP_BYTES"], CONTENT_CAP_BYTES as u64);
        assert_eq!(caps["FILE_CAP_BYTES"], FILE_CAP_BYTES as u64);
    }

    fn store_with_root(tag: &str) -> (ArtifactsStore, tempfile::TempDir, PathBuf) {
        let (store, dir, root, _) = store_with_gate(tag);
        (store, dir, root)
    }

    fn store_with_gate(tag: &str) -> (ArtifactsStore, tempfile::TempDir, PathBuf, Forget) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(format!("artifacts-{tag}"));
        let store = ArtifactsStore::default();
        let forget = Forget::default();
        store.enable(&root, forget.gate()).expect("enable");
        (store, dir, root, forget)
    }

    #[test]
    fn a_forgotten_source_neither_publishes_nor_deletes_and_its_project_drop_takes_what_came_before() {
        let (store, _dir, root, forget) = store_with_gate("gate");
        let pane = |id: &str| Source { project: PROJECT.into(), team: None, pane: Some(id.into()) };
        store.publish(pane("pane-1"), content_request(Some("kept"), b"<p/>"), 1000).unwrap();
        forget.forget("pane-1");
        let refused = store.publish(pane("pane-1"), content_request(Some("late"), b"<p/>"), 2000).unwrap_err();
        assert!(refused.detail.contains("closed"), "{}", refused.detail);
        assert!(store.delete(pane("pane-1"), "kept", None).is_err());
        assert!(!root.join("project/ws-1/late").exists(), "nothing of the refused write");
        assert!(store.publish(pane("pane-2"), content_request(Some("other"), b"<p/>"), 3000).is_ok(), "a teammate writes on");

        forget.forget(PROJECT);
        assert!(store.publish(PROJECT, content_request(Some("after"), b"<p/>"), 4000).is_err());
        assert!(root.join("project/ws-1/kept").exists());
        store.drop_project(PROJECT, &root).unwrap();
        assert!(!root.join("project/ws-1").exists());
    }

    /// Every publish in these tests belongs to the same project.
    const PROJECT: &str = "ws-1";

    fn content_request<'a>(slug: Option<&'a str>, content: &'a [u8]) -> PublishRequest<'a> {
        PublishRequest {
            slug,
            title: "Auth Flow",
            format: ArtifactFormat::Html,
            path: None,
            content: Some(content),
            message: None,
            cwd: None,
        }
    }

    #[test]
    fn roundtrip_publish_manifest_list_read() {
        let (store, _dir, root) = store_with_root("roundtrip");
        let out = store
            .publish(PROJECT, content_request(Some("auth-flow"), b"<h1>v1</h1>"), 1000)
            .unwrap();
        assert_eq!((out.slug.as_str(), out.version, out.is_new), ("auth-flow", 1, true));

        // Derived-filename invariant: v1.html under project/<id>/<slug>/.
        let file = root.join("project/ws-1/auth-flow/v1.html");
        assert!(file.exists(), "derived filename");
        assert!(root.join("project/ws-1/auth-flow/manifest.json").exists());

        let list = store.list("ws-1").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "auth-flow");
        assert_eq!(list[0].version_count, 1);

        match store.read("ws-1", "auth-flow", None).unwrap() {
            ReadResult::Inline { bytes, version, .. } => {
                assert_eq!(bytes, b"<h1>v1</h1>");
                assert_eq!(version, 1);
            }
            other => panic!("expected inline, got {other:?}"),
        }
    }

    #[test]
    fn republish_appends_rather_than_replacing() {
        let (store, _dir, _root) = store_with_root("append");
        store.publish(PROJECT, content_request(Some("x"), b"one"), 1000).unwrap();
        let out = store.publish(PROJECT, content_request(Some("x"), b"two"), 2000).unwrap();
        assert_eq!((out.version, out.is_new), (2, false));
        let list = store.list("ws-1").unwrap();
        assert_eq!(list[0].version_count, 2);
        assert_eq!(store.versions("ws-1", "x").unwrap().len(), 2);
    }

    #[test]
    fn mint_retries_past_a_stranger_canvas() {
        let (store, _dir, _root) = store_with_root("mint");
        // Someone else holds auth-flow; a minted title derives the same base.
        store.publish(PROJECT, content_request(Some("auth-flow"), b"<p/>"), 1000).unwrap();
        let out = store
            .publish(PROJECT, content_request(None, b"<p/>"), 2000)
            .unwrap();
        assert_eq!(out.slug, "auth-flow-2");
        assert!(out.is_new);
    }

    #[test]
    fn delete_is_idempotent_whole_dir_and_informative() {
        let (store, _dir, root) = store_with_root("delete");
        store.publish(PROJECT, content_request(Some("gone"), b"<p/>"), 1000).unwrap();
        let first = store.delete("ws-1", "gone", None).unwrap();
        assert!(first.deleted);
        assert_eq!(first.version_count, Some(1));
        assert_eq!(first.created_at, Some(1000));
        assert!(!root.join("project/ws-1/gone").exists(), "whole dir removed");

        let retry = store.delete("ws-1", "gone", None).unwrap();
        assert!(!retry.deleted);
        assert_eq!(retry.version_count, None);
        assert_eq!(retry.created_at, None);
    }

    /// What a delete reports is the artifact it removed — its whole chain
    /// and when it was first published, not the latest version: a cleaner
    /// that finds a young artifact where it expected an old one knows a
    /// teammate republished the name in between.
    #[test]
    fn delete_reports_the_whole_chain_it_removed() {
        let (store, _dir, _root) = store_with_root("delete-chain");
        for at in [1000, 2000, 3000] {
            store.publish(PROJECT, content_request(Some("chain"), b"<p/>"), at).unwrap();
        }
        let out = store.delete(PROJECT, "chain", None).unwrap();
        assert_eq!(
            (out.deleted, out.version_count, out.created_at),
            (true, Some(3), Some(1000))
        );
    }

    /// The slug grammar, `^[a-z0-9-]{1,64}$`: what an agent may name an
    /// artifact by, and a directory name on every platform.
    #[test]
    fn require_slug_takes_the_grammar_and_nothing_else() {
        let longest = "a".repeat(64);
        let accepted: [&str; 5] = ["auth-flow", "a", "0-9", "-", &longest];
        for slug in accepted {
            assert!(require_slug(slug).is_ok(), "{slug:?} is a slug");
        }
        let too_long = "a".repeat(65);
        let refused: [&str; 10] = [
            "",
            "Auth-Flow",
            "auth.flow",
            "auth flow",
            "auth_flow",
            "auth/flow",
            "auth\\flow",
            "../escape",
            "ünï",
            &too_long,
        ];
        for slug in refused {
            assert!(require_slug(slug).is_err(), "{slug:?} is not a slug");
        }
    }

    /// The derivation a minted slug starts from, before any collision.
    #[test]
    fn mint_slug_from_title_lowercases_collapses_trims_and_cuts() {
        assert_eq!(
            mint_slug_from_title("Deploy Failures by Service!"),
            "deploy-failures-by-service"
        );
        assert_eq!(mint_slug_from_title("  ---Auth & Flow---  "), "auth-flow");
        assert_eq!(mint_slug_from_title("！！！"), "artifact");
        assert_eq!(mint_slug_from_title(&"A".repeat(100)), "a".repeat(64));
        // The cut lands on a dash: it goes, rather than end the slug.
        assert_eq!(
            mint_slug_from_title(&format!("{} b", "a".repeat(63))),
            "a".repeat(63)
        );
    }

    /// A title must be 1..=TITLE_MAX characters — counted in chars, not
    /// bytes, so a title in any script gets the same verdict — and a title
    /// out of bounds is refused before anything is written.
    #[test]
    fn publish_refuses_a_title_out_of_bounds() {
        let (store, _dir, _root) = store_with_root("title");
        let over = "x".repeat(TITLE_MAX + 1);
        for title in ["", over.as_str()] {
            let request = PublishRequest { title, ..content_request(None, b"<p/>") };
            let err = store.publish(PROJECT, request, 1000).expect_err("refused");
            assert!(err.detail.contains("title"), "{title:?}: {err:?}");
        }
        assert!(store.list(PROJECT).unwrap().is_empty(), "nothing was written");

        let widest = "é".repeat(TITLE_MAX);
        let request = PublishRequest { title: &widest, ..content_request(None, b"<p/>") };
        assert!(store.publish(PROJECT, request, 1000).is_ok(), "{TITLE_MAX} chars fit");
    }

    #[test]
    fn a_conditional_delete_refuses_a_slug_that_became_someone_else() {
        // The whole point: a human is asked about the row they can see,
        // and answers a moment later. In between, an agent can delete and
        // republish the same id — a different artifact wearing the same
        // name. Only a compare INSIDE the guard can tell, because
        // whatever the asker read is already the past.
        let (store, _dir, root) = store_with_root("conditional");
        store.publish(PROJECT, content_request(Some("draft"), b"<p/>"), 1000).unwrap();
        let asked_about = store.list("ws-1").unwrap()[0].generation.clone();

        store.delete("ws-1", "draft", None).unwrap();
        store.publish(PROJECT, content_request(Some("draft"), b"<p/>"), 3000).unwrap();

        let refused = store.delete("ws-1", "draft", Some(&asked_about));
        assert!(refused.is_err(), "the answer was about the artifact that is gone");
        assert!(
            root.join("project/ws-1/draft").exists(),
            "the artifact nobody was asked about survives"
        );

        // The one standing now can still be deleted, by its own generation.
        let current = store.list("ws-1").unwrap()[0].generation.clone();
        assert_ne!(current, asked_about, "a resurrection is a new generation");
        assert!(store.delete("ws-1", "draft", Some(&current)).unwrap().deleted);
    }

    #[test]
    fn a_conditional_delete_of_an_absent_artifact_stays_the_idempotent_no_op() {
        // Absence is not a mismatch: nothing is there to be the wrong
        // thing, and a delete that finds nothing has always answered
        // "nothing was deleted" rather than failing.
        let (store, _dir, _root) = store_with_root("conditional-absent");
        let out = store.delete("ws-1", "never-was", Some("dead-beef")).unwrap();
        assert!(!out.deleted);
    }

    #[test]
    fn versions_read_oldest_first_and_absence_is_an_empty_history() {
        let (store, _dir, _root) = store_with_root("history");
        store.publish(PROJECT, content_request(Some("doc"), b"<p>1</p>"), 1000).unwrap();
        store.publish(PROJECT, content_request(Some("doc"), b"<p>2</p>"), 2000).unwrap();

        let history = store.versions("ws-1", "doc").unwrap();
        assert_eq!(history.iter().map(|v| v.n).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(history[0].at, 1000);

        // Absence is normal operation, not a fault: a slug nobody
        // published simply has no history.
        assert!(store.versions("ws-1", "never-was").unwrap().is_empty());
    }

    #[test]
    fn a_manifest_written_before_authorship_was_dropped_still_reads() {
        // The cost of being wrong here is every existing artifact
        // quarantined at once, so the tolerance is pinned by a manifest
        // in the OLD shape — raw JSON with the fields this store stopped
        // writing — rather than by knowing how serde behaves.
        let (store, _dir, root) = store_with_root("legacy-shape");
        store.publish(PROJECT, content_request(Some("old"), b"<p/>"), 1000).unwrap();
        let path = root.join("project/ws-1/old/manifest.json");
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        manifest["versions"][0]["author_pane_id"] = "pane-1".into();
        manifest["versions"][0]["author_label"] = "◐ Отправка через 45 сек".into();
        std::fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();

        let listed = store.list("ws-1").unwrap();
        assert_eq!(listed.len(), 1, "an old manifest is read, not quarantined");
        assert_eq!(listed[0].version_count, 1);
        assert!(root.join("project/ws-1/old").exists());
    }

    #[test]
    fn delete_then_republish_is_resurrection() {
        let (store, _dir, _root) = store_with_root("resurrect");
        let first = store.publish(PROJECT, content_request(Some("phoenix"), b"<p/>"), 1000).unwrap();
        store.delete("ws-1", "phoenix", None).unwrap();
        let second = store.publish(PROJECT, content_request(Some("phoenix"), b"<p/>"), 3000).unwrap();
        assert!(second.is_new, "resurrection is a first publish");
        assert_eq!(second.version, 1);
        assert_ne!(first.token, second.token, "fresh token, old URLs die");
    }

    #[test]
    fn malformed_manifest_quarantines_never_crashes() {
        let (store, _dir, root) = store_with_root("quarantine");
        store.publish(PROJECT, content_request(Some("sick"), b"<p/>"), 1000).unwrap();
        std::fs::write(root.join("project/ws-1/sick/manifest.json"), b"{ not json").unwrap();
        // The artifact 404s (absence), the store keeps working.
        let list = store.list("ws-1").unwrap();
        assert!(list.iter().all(|a| a.id != "sick"));
        assert!(store.read("ws-1", "sick", None).is_err());
        // And a new publish under the same slug resurrects cleanly.
        let out = store.publish(PROJECT, content_request(Some("sick"), b"<p/>"), 2000).unwrap();
        assert!(out.is_new);
    }

    #[test]
    fn manual_rm_leaves_normal_operation() {
        let (store, _dir, root) = store_with_root("rm-rf");
        store.publish(PROJECT, content_request(Some("a"), b"<p/>"), 1000).unwrap();
        std::fs::remove_file(root.join("project/ws-1/a/manifest.json")).unwrap();
        // Absent manifest = absence: list empty, publish recreates.
        assert!(store.list("ws-1").unwrap().is_empty());
        let out = store.publish(PROJECT, content_request(Some("a"), b"<p/>"), 2000).unwrap();
        assert!(out.is_new);
    }

    #[test]
    fn concurrent_same_slug_first_publishes_serialize_into_v1_v2() {
        let (store, _dir, _root) = store_with_root("race");
        let store = Arc::new(store);
        let mut handles = Vec::new();
        for i in 0..2u64 {
            let store = Arc::clone(&store);
            handles.push(std::thread::spawn(move || {
                store
                    .publish(PROJECT, content_request(Some("race"), b"<p/>"), 1000 + i)
                    .unwrap()
            }));
        }
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let mut versions: Vec<u64> = results.iter().map(|o| o.version).collect();
        versions.sort_unstable();
        assert_eq!(versions, vec![1, 2], "one artifact, two versions");
        let list = store.list("ws-1").unwrap();
        assert_eq!(list[0].version_count, 2);
    }

    #[test]
    fn drop_project_is_total_and_idempotent() {
        let (store, _dir, root) = store_with_root("drop");
        store.publish(PROJECT, content_request(Some("a"), b"<p/>"), 1000).unwrap();
        assert!(root.join("project/ws-1/a").exists());
        store.drop_project("ws-1", &root).unwrap();
        assert!(!root.join("project/ws-1").exists());
        store.drop_project("ws-1", &root).unwrap(); // absent is fine
    }

    /// Off is no reason to keep a closed project's artifacts, nor to owe
    /// their drop: nothing there is nothing to drop, and no store is made
    /// for it; something there goes under the claim, taken for the drop and
    /// let go, so turning the feature on right after works.
    #[test]
    fn a_store_that_is_off_drops_a_project_all_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("artifacts");
        let off = ArtifactsStore::default();
        off.drop_project(PROJECT, &root).unwrap();
        assert!(!root.exists(), "no store is made to drop nothing from");

        let on = ArtifactsStore::default();
        on.enable(&root, Forget::default().gate()).unwrap();
        on.publish(PROJECT, content_request(Some("a"), b"<p/>"), 1000).unwrap();
        on.disable();
        assert!(root.join("project/ws-1/a").exists());
        off.drop_project(PROJECT, &root).unwrap();
        assert!(!root.join("project/ws-1").exists());
        off.enable(&root, Forget::default().gate()).expect("the drop let its claim go");
    }

    /// Another copy holding the store: the drop is not raced but said, and
    /// asked again.
    #[test]
    fn a_store_that_is_off_does_not_drop_under_another_copys_claim() {
        let (other, _dir, root) = store_with_root("held");
        other.publish(PROJECT, content_request(Some("a"), b"<p/>"), 1000).unwrap();
        let off = ArtifactsStore::default();
        assert!(off.drop_project(PROJECT, &root).is_err());
        assert!(root.join("project/ws-1").exists());
    }

    #[test]
    fn missing_artifact_version_and_version_file_have_distinct_public_codes() {
        let (store, _dir, root) = store_with_root("read-codes");
        let read = |version| store.read(PROJECT, "private-slug", version).unwrap_err().code;
        assert_eq!(read(Some(2)), ArtifactFailure::ArtifactMissing);
        store.publish(PROJECT, content_request(Some("private-slug"), b"<p/>"), 1000).unwrap();
        assert_eq!(read(Some(2)), ArtifactFailure::VersionMissing);
        fs::remove_file(artifact_dir(&root, PROJECT, "private-slug").join("v1.html")).unwrap();
        assert_eq!(read(None), ArtifactFailure::VersionFileMissing);
        assert_eq!(
            serde_json::to_value(read(Some(1))).unwrap(),
            serde_json::json!({ "kind": "version-file-missing" })
        );
    }

    #[test]
    fn path_publish_accepts_an_alias_of_the_cwd_without_trusting_the_suffix() {
        let (_store, dir, root) = store_with_root("alias");
        let parent = dir.path().join("private");
        let boundary = parent.join("repo");
        fs::create_dir_all(&boundary).unwrap();
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&parent, &alias).unwrap();
        let read = |file: &str| {
            let path = alias.join(file);
            enforce_and_read(&root, Some(&boundary), path.to_str().unwrap(), ArtifactFormat::Html)
        };
        assert_eq!(read("repo/page.html").unwrap_err().code, ArtifactFailure::SourceMissing);
        fs::write(boundary.join("page.html"), b"page").unwrap();
        assert_eq!(read("repo/page.html").unwrap(), b"page");

        let secret = parent.join("secret.html");
        std::os::unix::fs::symlink(&secret, boundary.join("link.html")).unwrap();
        let check = || {
            for file in ["secret.html", "repo/link.html", "repo/../secret.html"] {
                assert_eq!(read(file).unwrap_err().code, ArtifactFailure::SourceOutside);
            }
        };
        check();
        fs::write(secret, b"private").unwrap();
        check();
    }

    #[test]
    fn path_publish_enforced_containment_extension_and_caps() {
        let (store, dir, root) = store_with_root("enforce");
        let boundary = dir.path();
        let path_error = |path: &str| enforce_and_read(
            &root, Some(boundary), path, ArtifactFormat::Html,
        ).unwrap_err().code;
        assert_eq!(path_error("missing.html"), ArtifactFailure::SourceMissing);
        fs::create_dir(boundary.join("directory.html")).unwrap();
        assert_eq!(path_error("directory.html"), ArtifactFailure::SourceNotFile);
        // Inside cwd, right extension: OK.
        let good = dir.path().join("page.html");
        std::fs::write(&good, b"<p>ok</p>").unwrap();
        let ok_request = PublishRequest {
            slug: Some("via-path"),
            title: "T",
            format: ArtifactFormat::Html,
            path: Some(good.to_str().unwrap()),
            content: None,
            message: None,
            cwd: Some(boundary.to_str().unwrap()),
        };
        store.publish(PROJECT, ok_request, 1000).unwrap();

        let other = tempfile::tempdir().unwrap();
        let secret = other.path().join("secret.html");
        let link = dir.path().join("note.html");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        std::os::unix::fs::symlink(other.path(), boundary.join("other")).unwrap();
        let check_outside = || {
            for path in [secret.to_str().unwrap(), "note.html", "other/secret.html", "../secret.html"] {
                assert_eq!(path_error(path), ArtifactFailure::SourceOutside);
            }
        };
        check_outside();
        std::fs::write(&secret, b"<p>outside</p>").unwrap();
        check_outside();
        assert_eq!(path_error("missing/note.html"), ArtifactFailure::SourceMissing);
        std::os::unix::fs::symlink("page.html", boundary.join("inside.html")).unwrap();
        assert_eq!(
            enforce_and_read(&root, Some(boundary), "./inside.html", ArtifactFormat::Html).unwrap(),
            b"<p>ok</p>"
        );
        let escape_request = PublishRequest {
            slug: Some("escape"),
            title: "T",
            format: ArtifactFormat::Html,
            path: Some(link.to_str().unwrap()),
            content: None,
            message: None,
            cwd: Some(boundary.to_str().unwrap()),
        };
        let err = store.publish(PROJECT, escape_request, 2000).unwrap_err();
        assert_eq!(err.code, ArtifactFailure::SourceOutside);

        // No boundary + the path arm = refusal with the remedy (the
        // provisioning/remote pane case — content stays allowed).
        let no_cwd_request = PublishRequest {
            slug: Some("no-cwd"),
            title: "T",
            format: ArtifactFormat::Html,
            path: Some(good.to_str().unwrap()),
            content: None,
            message: None,
            cwd: None,
        };
        let err = store.publish(PROJECT, no_cwd_request, 3000).unwrap_err();
        assert!(err.detail.contains("needs a pane cwd"), "no-boundary refusal: {}", err.detail);

        // Wrong extension vs declared format: refused.
        let wrong = dir.path().join("page.md");
        std::fs::write(&wrong, b"# md").unwrap();
        let wrong_request = PublishRequest {
            slug: Some("via-path"),
            title: "T",
            format: ArtifactFormat::Html,
            path: Some(wrong.to_str().unwrap()),
            content: None,
            message: None,
            cwd: Some(boundary.to_str().unwrap()),
        };
        let err = store.publish(PROJECT, wrong_request, 4000).unwrap_err();
        assert_eq!(err.code, ArtifactFailure::Format);

        // The store's own root is not a publishable source.
        std::fs::create_dir_all(root.join("project/ws-1")).unwrap();
        let planted = root.join("project/ws-1/planted.html");
        std::fs::write(&planted, b"<p>inside store</p>").unwrap();
        let self_request = PublishRequest {
            slug: Some("self"),
            title: "T",
            format: ArtifactFormat::Html,
            path: Some(planted.to_str().unwrap()),
            content: None,
            message: None,
            cwd: Some(root.to_str().unwrap()),
        };
        let err = store.publish(PROJECT, self_request, 5000).unwrap_err();
        assert!(err.detail.contains("not a publishable source"), "store wall: {}", err.detail);

        // Oversized file: refused.
        let big = dir.path().join("big.html");
        std::fs::write(&big, vec![b'x'; FILE_CAP_BYTES + 1]).unwrap();
        let big_request = PublishRequest {
            slug: Some("big"),
            title: "T",
            format: ArtifactFormat::Html,
            path: Some(big.to_str().unwrap()),
            content: None,
            message: None,
            cwd: Some(boundary.to_str().unwrap()),
        };
        let err = store.publish(PROJECT, big_request, 6000).unwrap_err();
        assert!(err.detail.contains("cap"), "file cap: {}", err.detail);
    }

    #[test]
    fn a_crash_orphan_version_file_is_overwritten_by_the_next_publish() {
        let (store, _dir, root) = store_with_root("orphan");
        store.publish(PROJECT, content_request(Some("o"), b"one"), 1000).unwrap();
        // A crash between the version write and the manifest write leaves
        // v2.html orphaned; the next publish computes v2 again and its
        // bytes replace the orphan's.
        std::fs::write(root.join("project/ws-1/o/v2.html"), b"orphan bytes").unwrap();
        let out = store
            .publish(PROJECT, content_request(Some("o"), b"real two"), 2000)
            .unwrap();
        assert_eq!(out.version, 2);
        let body = std::fs::read(root.join("project/ws-1/o/v2.html")).unwrap();
        assert_eq!(body, b"real two");
    }

    #[test]
    fn an_empty_versions_manifest_quarantines_strictly() {
        let (store, _dir, root) = store_with_root("empty-versions");
        store.publish(PROJECT, content_request(Some("phantom"), b"<p/>"), 1000).unwrap();
        let manifest_path = root.join("project/ws-1/phantom/manifest.json");
        let raw = std::fs::read_to_string(&manifest_path).unwrap();
        let mut doc: serde_json::Value = serde_json::from_str(&raw).unwrap();
        doc["versions"] = serde_json::json!([]);
        std::fs::write(&manifest_path, doc.to_string()).unwrap();
        // A phantom count-0 listing is a hand-edit, not a state: the
        // artifact is quarantined and the listing stays clean.
        let list = store.list("ws-1").unwrap();
        assert!(list.iter().all(|a| a.id != "phantom"));
    }

    #[test]
    fn listing_survives_quarantine_siblings_and_junk_dirs() {
        let (store, _dir, root) = store_with_root("junk");
        store.publish(PROJECT, content_request(Some("live"), b"<p/>"), 1000).unwrap();
        // A quarantined aside (dotted name) and a junk dir an agent
        // mkdir'd — neither bricks the listing.
        std::fs::create_dir_all(root.join("project/ws-1/sick.123.quarantined")).unwrap();
        std::fs::create_dir_all(root.join("project/ws-1/random junk")).unwrap();
        let list = store.list("ws-1").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "live");
        // And the malformed-manifest flow specifically: quarantine, then
        // list AGAIN (the bricked-list regression), then recover.
        store.publish(PROJECT, content_request(Some("sick"), b"<p/>"), 2000).unwrap();
        std::fs::write(root.join("project/ws-1/sick/manifest.json"), b"{ not json").unwrap();
        let _ = store.read("ws-1", "sick", None);
        store.list("ws-1").unwrap(); // <-- used to brick forever
        let out = store.publish(PROJECT, content_request(Some("sick"), b"<p/>"), 3000).unwrap();
        assert!(out.is_new);
        let list = store.list("ws-1").unwrap();
        assert!(list.iter().any(|a| a.id == "sick"));
    }

    #[derive(serde::Deserialize, Debug)]
    struct GoldenCase {
        name: String,
        existing: Option<GoldenExisting>,
        taken: Vec<String>,
        request: GoldenRequest,
        expect: GoldenExpect,
    }

    #[derive(serde::Deserialize, Debug)]
    #[serde(rename_all = "camelCase")]
    struct GoldenExisting {
        // `slug` is CONSUMED by the runner: each `taken` dir and the
        // existing manifest must agree with it (a fixture edit that
        // changes the slug fails loudly here, not silently downstream).
        slug: String,
        /// CONSUMED: the fixtures are html-only now — a fixture edit
        /// reintroducing another format fails loudly here (the
        /// same fail-loud-not-silently shape as `slug` above).
        format: String,
        version_count: u64,
    }

    #[derive(serde::Deserialize, Debug)]
    struct GoldenRequest {
        slug: Option<String>,
        title: String,
        /// CONSUMED: html-only truth of the fixtures, asserted in the
        /// runner alongside the existing-manifest's format.
        format: String,
    }

    #[derive(serde::Deserialize, Debug)]
    #[serde(rename_all = "camelCase")]
    struct GoldenExpect {
        kind: String,
        // Both CONSUMED by the runner: append asserts slug AND
        // next_version (versions.len() + 1 of the manifest it built) —
        // the fixture's every field is a live assertion.
        slug: Option<String>,
        next_version: Option<u64>,
        error_contains: Option<String>,
    }

    /// The collision matrix as golden fixtures (collision-cases.json,
    /// beside this file): each case is a request, the artifact the store
    /// already holds under its slug and the names already taken, and the
    /// slug — or the refusal — [`resolve_slug`] must answer.
    #[test]
    fn collision_golden_fixtures() {
        let cases: Vec<GoldenCase> = serde_json::from_str(include_str!("collision-cases.json"))
        .unwrap();
        assert!(cases.len() >= 12);
        for case in &cases {
            // The fixtures' own html-only truth: every format field
            // (request and existing) is html — anything else is a
            // fixture edit the html-only door would mis-handle.
            assert_eq!(
                case.request.format, "html",
                "case {}: fixture request format must be html",
                case.name
            );
            if let Some(e) = &case.existing {
                assert_eq!(
                    e.format, "html",
                    "case {}: fixture existing format must be html",
                    case.name
                );
            }
        }
        for case in &cases {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("artifacts");
            std::fs::create_dir_all(root.join("project/ws-1")).unwrap();
            for taken in &case.taken {
                let dir = root.join("project/ws-1").join(taken);
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("manifest.json"), b"{}").unwrap();
            }
            let existing = case.existing.as_ref().map(|e| Manifest {
                title: "T".into(),
                format: ArtifactFormat::Html,
                token: "x".into(),
                created: 0,
                versions: (1..=e.version_count)
                    .map(|n| VersionMeta {
                        n,
                        at: 0,
                        size: 1,
                        message: None,
                    })
                    .collect(),
            });
            let format = ArtifactFormat::Html;
            // The existing manifest's slug is part of the contract: the
            // taken dirs were just built FROM it, so disagreeing fixture
            // fields fail here instead of minting nonsense downstream.
            if let Some(e) = case.existing.as_ref() {
                assert!(
                    case.taken.iter().any(|t| t == &e.slug),
                    "case {}: existing slug {} not among taken",
                    case.name,
                    e.slug
                );
            }
            let request = PublishRequest {
                slug: case.request.slug.as_deref(),
                title: &case.request.title,
                format,
                path: None,
                content: Some(b"x"),
                message: None,
                cwd: None,
            };
            let result = resolve_slug(existing.as_ref(), &request, &root, "ws-1");
            match case.expect.kind.as_str() {
                "error" => {
                    let err = result.expect_err("golden case");
                    if let Some(needle) = &case.expect.error_contains {
                        assert!(err.detail.contains(needle), "{case:?}: {err:?}");
                    }
                }
                _ => {
                    let slug = result.expect("golden case");
                    assert_eq!(
                        slug,
                        case.expect.slug.clone().unwrap(),
                        "case: {}",
                        "golden case"
                    );
                    // append's next_version: the manifest this runner
                    // built has version_count versions, so the next one
                    // is that + 1 — asserted, not just parsed.
                    if let Some(expected_next) = case.expect.next_version {
                        let manifest_versions = existing.as_ref()
                            .map(|m| m.versions.len() as u64)
                            .unwrap_or(0);
                        assert_eq!(
                            expected_next,
                            manifest_versions + 1,
                            "case {}: fixture nextVersion disagrees with the built manifest",
                            case.name
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn content_cap_at_the_boundary() {
        let (store, _dir, _root) = store_with_root("cap");
        let at_cap = vec![b'x'; CONTENT_CAP_BYTES];
        let ok = content_request(Some("cap"), &at_cap);
        store.publish(PROJECT, ok, 1000).unwrap();
        let over_cap = vec![b'x'; CONTENT_CAP_BYTES + 1];
        let over = content_request(Some("cap2"), &over_cap);
        let err = store.publish(PROJECT, over, 2000).unwrap_err();
        assert!(err.detail.contains("cap"), "content cap: {}", err.detail);
    }

    #[test]
    fn read_over_cap_returns_metadata_not_path() {
        let (store, dir, _root) = store_with_root("overcap");
        // A file source above the CONTENT cap but under the FILE cap.
        let big = dir.path().join("big.html");
        std::fs::write(&big, vec![b'x'; CONTENT_CAP_BYTES + 1024]).unwrap();
        let request = PublishRequest {
            slug: Some("big-artifact"),
            title: "T",
            format: ArtifactFormat::Html,
            path: Some(big.to_str().unwrap()),
            content: None,
            message: None,
            cwd: Some(dir.path().to_str().unwrap()),
        };
        store.publish(PROJECT, request, 1000).unwrap();
        match store.read("ws-1", "big-artifact", None).unwrap() {
            ReadResult::OverCap { note, size, .. } => {
                assert!(note.contains("browser"), "note points at the durable forms: {note}");
                assert!(size > CONTENT_CAP_BYTES as u64);
            }
            other => panic!("expected over-cap, got {other:?}"),
        }
    }

    #[test]
    fn disabled_store_refuses_every_operation() {
        let store = ArtifactsStore::default();
        let err = store.list("ws-1").unwrap_err();
        assert!(err.detail.contains("off"), "off is off: {}", err.detail);
    }
}
